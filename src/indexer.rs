use crate::{extract::Parsers, graph::git, languages};
use anyhow::{Context, Result};
use rayon::prelude::*;
use rusqlite::{Connection, params};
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
    symbols: Option<Vec<crate::extract::Symbol>>,
    imports: Option<Vec<String>>,
}

/// Row state loaded from the files table before scanning.
struct FileRow {
    object: i64,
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
    File(IndexedFile),
}

fn mtime_nanos(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos() as i64)
        .unwrap_or_default()
}

/// Inputs shared by every file in one scan: the checkout, the language
/// selection and the object cache grammar revisions for unchanged detection.
struct ScanContext<'a> {
    base: &'a Path,
    wanted: &'a (dyn Fn(&str) -> bool + Sync),
    namespaces: &'a HashMap<&'static str, String>,
    object_namespaces: &'a HashMap<i64, String>,
    cached_objects: &'a HashMap<String, i64>,
}

fn scan_file(
    ctx: &ScanContext,
    path: &str,
    row: Option<&FileRow>,
    parsers: &mut Parsers,
) -> Result<ScanOutcome> {
    let ScanContext {
        base,
        wanted,
        namespaces,
        object_namespaces,
        cached_objects,
    } = ctx;
    let file = base.join(path);
    if !file.try_exists()? || !file.is_file() || file.canonicalize()? != file {
        return Ok(ScanOutcome::Missing);
    }
    let meta = fs::metadata(&file).with_context(|| file.display().to_string())?;
    let (size, mtime) = (meta.len() as i64, mtime_nanos(&meta));
    if let Some(row) = row {
        // Identical size and timestamps mean identical content, hence the same
        // language and hash. The stored object is reused only when it was parsed
        // with the current grammar revision for that language.
        let current = object_namespaces.get(&row.object).is_some_and(|ns| {
            namespaces
                .get(row.language.as_str())
                .is_some_and(|want| ns == want)
        });
        if row.size == Some(size) && row.mtime == Some(mtime) && current {
            return Ok(ScanOutcome::Unchanged);
        }
    }
    let known = languages::detect(&file);
    if known.is_none() && file.extension().is_some() {
        return Ok(ScanOutcome::Ignored);
    }
    if known.is_some_and(|language| !wanted(language.id)) {
        return Ok(ScanOutcome::OutOfSelection);
    }
    let bytes = fs::read(&file).with_context(|| file.display().to_string())?;
    let lang = if let Some(language) = known {
        language
    } else {
        let Some(language) = languages::shebang(&bytes[..bytes.len().min(512)]) else {
            // Extensionless and no shebang left: not usable source anymore.
            return Ok(ScanOutcome::Invalid);
        };
        if !wanted(language.id) {
            return Ok(ScanOutcome::OutOfSelection);
        }
        language
    };
    let Ok(src) = std::str::from_utf8(&bytes) else {
        return Ok(ScanOutcome::Invalid);
    };
    if src.contains('\0') {
        return Ok(ScanOutcome::Invalid);
    }
    let key = format!("{}:{}", namespaces[lang.id], blake3::hash(&bytes));
    let (symbols, imports) = if cached_objects.contains_key(&key) {
        (None, None)
    } else {
        let symbols = parsers
            .extract(lang, src)
            .with_context(|| path.to_string())?;
        (Some(symbols), Some(parsers.imports.clone()))
    };
    // Component identity belongs to the path, never to shared content.
    let component = matches!(lang.id, "vue" | "svelte" | "astro")
        .then(|| file.file_stem().unwrap().to_str().unwrap().to_owned());
    let lines = component.as_ref().map(|_| src.lines().count().max(1));
    Ok(ScanOutcome::File(IndexedFile {
        path: path.to_owned(),
        lang,
        key,
        component,
        lines,
        size,
        mtime,
        symbols,
        imports,
    }))
}

pub fn index(db: &mut Connection, root: &str, selected: &[String]) -> Result<Value> {
    languages::validate(selected)?;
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
    let namespaces: HashMap<_, _> = languages::ALL
        .iter()
        .map(|language| (language.id, language.cache_namespace()))
        .collect();
    let mut cached_objects = HashMap::new();
    {
        let mut stmt = db.prepare("SELECT key,id FROM objects")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        for row in rows {
            let (key, id) = row?;
            cached_objects.insert(key, id);
        }
    }
    // Rows already stored for this root, keyed by path. They drive unchanged
    // detection during the scan and stale-row cleanup afterwards.
    let mut rows: HashMap<String, FileRow> = HashMap::new();
    {
        let mut stmt =
            db.prepare("SELECT path,object,size,mtime,language FROM files WHERE root=?")?;
        let existing = stmt.query_map([root], |row| {
            Ok((
                row.get::<_, String>(0)?,
                FileRow {
                    object: row.get(1)?,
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
    // Which grammar revision produced each cached object, for unchanged checks.
    let object_namespaces: HashMap<i64, String> = cached_objects
        .iter()
        .map(|(key, id)| (*id, key.split(':').next().unwrap_or_default().to_owned()))
        .collect();
    let scan = ScanContext {
        base: &base,
        wanted: &wanted,
        namespaces: &namespaces,
        object_namespaces: &object_namespaces,
        cached_objects: &cached_objects,
    };
    let paths: Vec<_> = listing.split_terminator('\0').collect();
    let outcomes = paths
        .par_iter()
        .map_init(Parsers::default, |parsers, path| {
            scan_file(&scan, path, rows.get(*path), parsers).map(|outcome| (*path, outcome))
        })
        .collect::<Result<Vec<_>>>()?;

    let tx = db.transaction()?;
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
    let mut object_ids = cached_objects;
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
            let mut import = tx.prepare_cached("INSERT OR IGNORE INTO imports VALUES(?,?)")?;
            for spec in item.imports.take().unwrap_or_default() {
                import.execute(params![object_id, spec])?;
            }
            parsed += 1;
            count.0 += 1;
        } else {
            hits += 1;
            count.1 += 1;
        }
        tx.prepare_cached("INSERT OR REPLACE INTO files(root,path,object,language,component,lines,size,mtime) VALUES(?,?,?,?,?,?,?,?)")?
            .execute(params![root,item.path,object_ids[&item.key],item.lang.id,item.component,item.lines,item.size,item.mtime])?;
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
    // newer object, the old serialized symbols/imports have no reuse value.
    let cache_evicted = tx.execute(
        "DELETE FROM objects WHERE NOT EXISTS (SELECT 1 FROM files WHERE files.object=objects.id)",
        [],
    )?;
    // Strictly increasing even for consecutive refreshes within one second, so
    // caches keyed on this timestamp never serve stale parse results.
    tx.execute(
        "UPDATE trees SET indexed=max(unixepoch(),coalesce(indexed,0)+1) WHERE root=?",
        [root],
    )?;
    let mut summary = stats(&tx, root)?;
    summary.as_object_mut().unwrap().retain(|id, _| wanted(id));
    for (id, (parsed, hits)) in counts {
        summary[id]["parsed"] = json!(parsed);
        summary[id]["cache_hits"] = json!(hits);
    }
    tx.commit()?;
    Ok(
        json!({"files":parsed+hits+unchanged,"parsed":parsed,"cache_hits":hits,"unchanged":unchanged,"skipped":skipped,"removed":removed,"cache_evicted":cache_evicted,"languages":summary}),
    )
}
