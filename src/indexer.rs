use crate::{extract::Parsers, languages, repository::git};
use anyhow::{Context, Result};
use rayon::prelude::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{collections::HashMap, fs, path::Path};

pub fn stats(db: &Connection, root: &str) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT language,count(*),
        sum((SELECT count(*) FROM symbols WHERE symbols.object=files.object)+(component IS NOT NULL))
        FROM files WHERE root=? GROUP BY language",
    )?;
    let mut result = json!({});
    let mut rows = stmt.query([root])?;
    while let Some(row) = rows.next()? {
        result[row.get::<_, String>(0)?] =
            json!({"files":row.get::<_,u64>(1)?,"symbols":row.get::<_,u64>(2)?});
    }
    Ok(result)
}

struct IndexedFile {
    path: String,
    lang: &'static languages::Language,
    key: String,
    component: Option<String>,
    lines: Option<usize>,
    size: i64,
    mtime: i64,
    stamp: String,
    source: Option<String>,
    symbols: Option<Vec<crate::extract::Symbol>>,
    facts: Option<Vec<crate::extract::Fact>>,
}

/// Row state loaded from the files table before scanning.
struct FileRow {
    key: String,
    stamp: Option<String>,
    size: Option<i64>,
    mtime: Option<i64>,
    language: String,
}

enum ScanOutcome {
    /// Vanished, symlinked or not a regular file: drop any row.
    Missing,
    /// Size and mtime match the row and the parse is current: no read, no write.
    Unchanged,
    /// Never indexable: leave any row untouched.
    Ignored,
    /// Existing source whose detected language is outside this refresh. A row
    /// for the old in-scope language is stale and must be reconciled.
    OutOfSelection,
    /// Read but not usable source: drop any row, count as skipped.
    Invalid,
    File(Box<IndexedFile>),
}

fn mtime_nanos(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos() as i64)
        .unwrap_or_default()
}

// Unix ctime changes even when an editor restores the original mtime.
// Windows creation time also detects replacements. --verify bypasses both.
#[cfg(unix)]
fn stamp(meta: &fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    format!(
        "{}:{}:{}:{}",
        meta.dev(),
        meta.ino(),
        meta.ctime(),
        meta.ctime_nsec()
    )
}
#[cfg(windows)]
fn stamp(meta: &fs::Metadata) -> String {
    use std::os::windows::fs::MetadataExt;
    meta.creation_time().to_string()
}

struct ScanContext<'a> {
    base: &'a Path,
    wanted: &'a (dyn Fn(&str) -> bool + Sync),
    namespaces: &'a HashMap<&'static str, String>,
    verify: bool,
}

fn cplusplus_header_hint(source: &str) -> bool {
    // Header contents determine the better grammar. Comments and string literals
    // are blanked so documentation or macro text cannot create false positives.
    let mut cleaned = String::with_capacity(source.len().min(256 * 1024));
    let mut chars = source.chars().peekable();
    let mut quote = None;
    let mut escaped = false;
    let mut line_comment = false;
    let mut block_comment = false;
    while let Some(ch) = chars.next() {
        if cleaned.len() >= 256 * 1024 {
            break;
        }
        if line_comment {
            if ch == '\n' {
                line_comment = false;
                cleaned.push('\n');
            } else {
                cleaned.push(' ');
            }
            continue;
        }
        if block_comment {
            if ch == '*' && chars.peek() == Some(&'/') {
                chars.next();
                block_comment = false;
            }
            cleaned.push(if ch == '\n' { '\n' } else { ' ' });
            continue;
        }
        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == active {
                quote = None;
            }
            cleaned.push(if ch == '\n' { '\n' } else { ' ' });
            continue;
        }
        match ch {
            '/' if chars.peek() == Some(&'/') => {
                chars.next();
                line_comment = true;
                cleaned.push(' ');
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                block_comment = true;
                cleaned.push(' ');
            }
            '"' | '\'' => {
                quote = Some(ch);
                cleaned.push(' ');
            }
            _ => cleaned.push(ch),
        }
    }
    cleaned
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .any(|token| {
            matches!(
                token,
                "namespace"
                    | "template"
                    | "typename"
                    | "class"
                    | "concept"
                    | "requires"
                    | "constexpr"
                    | "consteval"
                    | "constinit"
                    | "noexcept"
                    | "operator"
                    | "using"
            )
        })
}

fn header_file(file: &Path) -> bool {
    file.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension, "h" | "H"))
}

fn scan_file(
    ctx: &ScanContext,
    path: &str,
    row: Option<&FileRow>,
    retry: bool,
) -> Result<ScanOutcome> {
    let ScanContext {
        base,
        wanted,
        namespaces,
        verify,
    } = ctx;
    let file = base.join(path);
    let known = if row.is_none() {
        languages::detect(&file)
    } else {
        None
    };
    if row.is_none() && file.extension().is_some() && known.is_none() {
        return Ok(ScanOutcome::Ignored);
    }
    let meta = match fs::symlink_metadata(&file) {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => return Ok(ScanOutcome::Missing),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(ScanOutcome::Missing),
        Err(e) => return Err(e.into()),
    };
    if file.canonicalize()? != file {
        return Ok(ScanOutcome::Missing);
    }
    let (size, mtime, tag) = (meta.len() as i64, mtime_nanos(&meta), stamp(&meta));
    if !verify
        && let Some(row) = row
        && row.size == Some(size)
        && row.mtime == Some(mtime)
        && row.stamp.as_ref() == Some(&tag)
        && let Some(ns) = namespaces.get(row.language.as_str())
        && row.key.split_once(':').is_some_and(|(old, _)| old == ns)
    {
        return Ok(ScanOutcome::Unchanged);
    }
    let known = if row.is_some() {
        languages::detect(&file)
    } else {
        known
    };
    if known.is_none() && file.extension().is_some() {
        return Ok(ScanOutcome::Ignored);
    }
    if known.is_some_and(|language| {
        !wanted(language.id)
            && !(language.id == "c" && header_file(&file) && (wanted("c") || wanted("cpp")))
    }) {
        return Ok(ScanOutcome::OutOfSelection);
    }
    let bytes = fs::read(&file).with_context(|| file.display().to_string())?;
    let after = fs::symlink_metadata(&file)?;
    if !after.is_file()
        || bytes.len() as i64 != size
        || after.len() != meta.len()
        || mtime_nanos(&after) != mtime
        || stamp(&after) != tag
    {
        if retry {
            return scan_file(ctx, path, row, false);
        }
        anyhow::bail!("file changed during indexing. Retry codebot index")
    }
    let lang = if let Some(language) = known {
        language
    } else {
        let Some(language) = languages::shebang(&bytes[..bytes.len().min(512)]) else {
            // Extensionless and no shebang left: not usable source anymore.
            return Ok(ScanOutcome::Invalid);
        };
        language
    };
    let Ok(src) = String::from_utf8(bytes) else {
        return Ok(ScanOutcome::Invalid);
    };
    let lang = if lang.id == "c" && header_file(&file) && cplusplus_header_hint(&src) {
        languages::get("cpp").unwrap()
    } else {
        lang
    };
    if !wanted(lang.id) {
        return Ok(ScanOutcome::OutOfSelection);
    }
    if src.contains('\0') {
        return Ok(ScanOutcome::Invalid);
    }
    let key = format!("{}:{}", namespaces[lang.id], blake3::hash(src.as_bytes()));
    // Component identity belongs to the path, never to shared content.
    let component = matches!(lang.id, "vue" | "svelte" | "astro")
        .then(|| file.file_stem().unwrap().to_str().unwrap().to_owned());
    let lines = component.as_ref().map(|_| src.lines().count().max(1));
    Ok(ScanOutcome::File(Box::new(IndexedFile {
        path: path.to_owned(),
        lang,
        key,
        component,
        lines,
        size,
        mtime,
        stamp: tag,
        source: Some(src),
        symbols: None,
        facts: None,
    })))
}

#[derive(PartialEq, Eq)]
pub enum Refresh {
    Automatic,
    Inspect,
    Explicit { verify: bool },
}

pub fn index(db: &mut Connection, root: &str, selected: &[String], mode: Refresh) -> Result<Value> {
    languages::validate(selected)?;
    let verify = matches!(mode, Refresh::Explicit { verify: true });
    // Resolve the root once so the symlink check below compares like with like.
    let base = Path::new(root).canonicalize()?;
    let listing = git(
        Path::new(root),
        &[
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "--deduplicate",
            "-z",
        ],
    )?;
    let wanted = |id: &str| selected.is_empty() || selected.iter().any(|s| s == id);
    static NAMESPACES: std::sync::LazyLock<HashMap<&'static str, String>> =
        std::sync::LazyLock::new(|| {
            languages::ALL
                .iter()
                .map(|language| (language.id, language.cache_namespace()))
                .collect()
        });
    // Rows already stored for this root, keyed by path. They drive unchanged
    // detection during the scan and stale-row cleanup afterwards.
    let mut rows: HashMap<String, FileRow> = HashMap::new();
    {
        let mut stmt =
            db.prepare("SELECT path,o.key,size,mtime,language,stamp FROM files f JOIN objects o ON f.object=o.id WHERE root=?")?;
        let existing = stmt.query_map([root], |row| {
            Ok((
                row.get::<_, String>(0)?,
                FileRow {
                    key: row.get(1)?,
                    stamp: row.get(5)?,
                    size: row.get(2)?,
                    mtime: row.get(3)?,
                    language: row.get(4)?,
                },
            ))
        })?;
        for row in existing {
            let (path, file) = row?;
            rows.insert(path, file);
        }
    }
    let scan = ScanContext {
        base: &base,
        wanted: &wanted,
        namespaces: &NAMESPACES,
        verify,
    };
    let paths: Vec<_> = listing.split_terminator('\0').collect();
    let mut outcomes = Vec::with_capacity(paths.len());
    let mut object_ids = HashMap::new();
    let mut changed = false;
    // Bound the number of full source buffers held during a cold scan.
    let mut seen = std::collections::HashSet::new();
    // Keep object lookups in one SQLite snapshot instead of opening one
    // implicit read transaction per candidate.
    let tx = db.transaction()?;
    let mut lookup = tx.prepare_cached("SELECT id FROM objects WHERE key=?")?;
    for batch in paths.chunks(2048) {
        let mut batch = batch
            .par_iter()
            .map(|&path| {
                scan_file(&scan, path, rows.get(path), true)
                    .with_context(|| format!("Cannot index {root}/{path}"))
                    .map(|outcome| (path, outcome))
            })
            .collect::<Result<Vec<_>>>()?;
        if mode == Refresh::Inspect {
            for (path, outcome) in batch {
                let existing = rows.remove(path);
                let stale = match outcome {
                    ScanOutcome::Unchanged => false,
                    ScanOutcome::File(item) => existing.is_none_or(|row| row.key != item.key),
                    _ => existing.is_some(),
                };
                if stale {
                    return Ok(json!("stale"));
                }
            }
            continue;
        }
        // Query the shared cache only for changed paths. Parse each new key once.
        let mut pending = Vec::new();
        {
            for (path, outcome) in &mut batch {
                let ScanOutcome::File(item) = outcome else {
                    continue;
                };
                changed |= rows.get(*path).is_none_or(|row| row.key != item.key);
                if seen.insert(item.key.clone()) {
                    if let Some(id) = lookup
                        .query_row([&item.key], |r| r.get::<_, i64>(0))
                        .optional()?
                    {
                        object_ids.insert(item.key.clone(), id);
                        item.source = None;
                    } else {
                        pending.push(item);
                    }
                } else {
                    item.source = None;
                }
            }
        }
        pending
            .into_par_iter()
            .map_init(Parsers::default, |parsers, item| {
                let source = item.source.take().unwrap();
                item.symbols = Some(
                    parsers
                        .extract(item.lang, &source)
                        .with_context(|| item.path.clone())?,
                );
                item.facts = Some(std::mem::take(&mut parsers.facts));
                Ok(())
            })
            .collect::<Result<Vec<_>>>()?;
        outcomes.append(&mut batch);
    }
    drop(lookup);
    if mode == Refresh::Inspect {
        return Ok(json!(if rows.is_empty() { "current" } else { "stale" }));
    }
    // Reconcile only what changed instead of rewriting every row: drop rows for
    // paths that vanished or stopped being usable source, limited to the
    // languages this refresh is responsible for.
    let mut removed = 0;
    {
        let scan_by_path: HashMap<&str, &ScanOutcome> = outcomes
            .iter()
            .map(|(path, outcome)| (*path, outcome))
            .collect();
        let mut delete = tx.prepare_cached("DELETE FROM files WHERE root=? AND path=?")?;
        for (path, row) in &rows {
            if !(selected.is_empty() || selected.contains(&row.language)) {
                continue;
            }
            let stale = matches!(
                scan_by_path.get(path.as_str()),
                None | Some(
                    ScanOutcome::Missing | ScanOutcome::Invalid | ScanOutcome::OutOfSelection
                )
            );
            if stale {
                delete.execute(params![root, path])?;
                removed += 1;
            }
        }
    }
    let mut counts = HashMap::new();
    let (mut parsed, mut hits, mut unchanged, mut skipped) = (0, 0, 0, 0);

    let mut new_objects = Vec::new();
    let in_selection =
        |language: &str| selected.is_empty() || selected.iter().any(|s| s == language);
    for (path, outcome) in outcomes {
        let ScanOutcome::File(mut item) = outcome else {
            match outcome {
                // Unchanged rows in other languages are not this refresh's business.
                ScanOutcome::Unchanged
                    if rows
                        .get(path)
                        .is_some_and(|row| in_selection(&row.language)) =>
                {
                    unchanged += 1
                }
                ScanOutcome::Invalid => skipped += 1,
                _ => (),
            }
            continue;
        };
        let count = counts.entry(item.lang.id).or_insert((0, 0));
        if item.symbols.is_some() && !object_ids.contains_key(&item.key) {
            tx.execute("INSERT INTO objects(key) VALUES(?)", [&item.key])?;
            let object_id = tx.last_insert_rowid();
            object_ids.insert(item.key.clone(), object_id);
            new_objects.push(object_id);
            let mut insert = tx.prepare_cached(
                "INSERT INTO symbols(object,name,kind,start,end,parent,qualified,terms) VALUES(?,?,?,?,?,?,?,?)",
            )?;
            for symbol in item.symbols.take().unwrap() {
                let qualified = symbol.parent.as_ref().map_or_else(
                    || symbol.name.clone(),
                    |parent| format!("{parent}.{}", symbol.name),
                );
                insert.execute(params![
                    object_id,
                    symbol.name,
                    symbol.kind,
                    symbol.start,
                    symbol.end,
                    symbol.parent,
                    qualified,
                    symbol.terms
                ])?;
            }
            let mut fact =
                tx.prepare_cached("INSERT OR IGNORE INTO facts VALUES(?,?,?,?,?,?,?,?)")?;
            for item_fact in item.facts.take().unwrap_or_default() {
                fact.execute(params![
                    object_id,
                    item_fact.kind,
                    item_fact.specifier,
                    item_fact.leaf,
                    item_fact.alias,
                    item_fact.qualifier,
                    item_fact.flags,
                    item_fact.line,
                ])?;
            }
            parsed += 1;
            count.0 += 1;
        } else {
            hits += 1;
            count.1 += 1;
        }
        if rows.get(path).is_some_and(|row| {
            row.key == item.key
                && row.stamp.as_ref() == Some(&item.stamp)
                && row.mtime == Some(item.mtime)
                && row.size == Some(item.size)
        }) {
            continue;
        }
        tx.prepare_cached("INSERT OR REPLACE INTO files(root,path,object,language,component,lines,size,mtime,stamp) VALUES(?,?,?,?,?,?,?,?,?)")?
            .execute(params![root,item.path,object_ids[&item.key],item.lang.id,item.component,item.lines,item.size,item.mtime,item.stamp])?;
    }
    if !new_objects.is_empty() {
        let keys = serde_json::to_string(&new_objects)?;
        tx.execute(
            "INSERT INTO symbol_search(rowid,qualified)
            SELECT rowid,qualified FROM symbols
            WHERE object IN (SELECT value FROM json_each(?))",
            [keys],
        )?;
    }
    // Object entries are only a parse cache. Once every worktree has moved to a
    // newer object, the old serialized symbols and facts have no reuse value.
    changed |= removed > 0;
    let cache_evicted = if changed {
        tx.execute(
        "DELETE FROM objects WHERE NOT EXISTS (SELECT 1 FROM files WHERE files.object=objects.id)",
        [],
    )?
    } else {
        0
    };
    // Only a changed map invalidates the in-memory retrieval index.
    let (missing, partial) = tx.query_row(
        "SELECT indexed IS NULL,partial FROM trees WHERE root=?",
        [root],
        |r| Ok((r.get::<_, bool>(0)?, r.get::<_, bool>(1)?)),
    )?;
    if changed || missing {
        tx.execute("UPDATE trees SET indexed=max(unixepoch(),coalesce(indexed,0)+1),partial=? WHERE root=?",params![!selected.is_empty(),root])?;
    } else if selected.is_empty() && partial {
        tx.execute(
            "UPDATE trees SET partial=0 WHERE root=? AND partial<>0",
            [root],
        )?;
    }
    if mode == Refresh::Automatic {
        tx.commit()?;
        return Ok(Value::Null);
    }
    let mut summary = stats(&tx, root)?;
    summary.as_object_mut().unwrap().retain(|id, _| wanted(id));
    for (id, (parsed, hits)) in counts {
        summary[id]["parsed"] = json!(parsed);
        summary[id]["cache_hits"] = json!(hits);
    }
    tx.commit()?;
    Ok(
        json!({"verified":verify,"files":parsed+hits+unchanged,"parsed":parsed,"cache_hits":hits,"unchanged":unchanged,"skipped":skipped,"removed":removed,"cache_evicted":cache_evicted,"languages":summary}),
    )
}
