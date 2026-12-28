use crate::{extract::Parsers, graph::git, languages};
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{collections::HashMap, fs::File, io::Read, path::Path};

pub fn stats(db: &Connection, root: &str) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT language,count(*),
        sum((SELECT count(*) FROM symbols WHERE symbols.hash=files.hash)+(component IS NOT NULL))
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
    let tx = db.transaction()?;
    tx.execute("DELETE FROM files WHERE root=?1 AND (?2='[]' OR language IN (SELECT value FROM json_each(?2)))",params![root,serde_json::to_string(selected)?])?;
    let mut parsers = Parsers::default();
    let mut namespaces = HashMap::new();
    let mut counts = HashMap::new();
    let (mut parsed, mut hits, mut skipped) = (0, 0, 0);
    let wanted = |id: &str| selected.is_empty() || selected.iter().any(|s| s == id);
    for path in listing.split_terminator('\0') {
        let file = base.join(path);
        let known = languages::detect(&file);
        if known.is_none() && file.extension().is_some() || known.is_some_and(|l| !wanted(l.id)) {
            continue;
        }
        if !file.try_exists()? || !file.is_file() || file.canonicalize()? != file {
            continue;
        }
        let mut reader = File::open(&file).with_context(|| file.display().to_string())?;
        let mut bytes = Vec::new();
        let lang = if let Some(l) = known {
            l
        } else {
            reader.by_ref().take(512).read_to_end(&mut bytes)?;
            let Some(l) = languages::shebang(&bytes).filter(|l| wanted(l.id)) else {
                continue;
            };
            l
        };
        reader.read_to_end(&mut bytes)?;
        let Ok(src) = std::str::from_utf8(&bytes) else {
            skipped += 1;
            continue;
        };
        if src.contains('\0') {
            skipped += 1;
            continue;
        }
        let namespace = namespaces
            .entry(lang.id)
            .or_insert_with(|| lang.cache_namespace());
        let key = format!("{namespace}:{}", blake3::hash(&bytes));
        let count = counts.entry(lang.id).or_insert((0, 0));
        if tx.execute("INSERT OR IGNORE INTO objects VALUES(?)", [&key])? == 1 {
            let mut insert = tx.prepare_cached(
                "INSERT INTO symbols(hash,name,kind,start,end,parent) VALUES(?,?,?,?,?,?)",
            )?;
            for s in parsers
                .extract(lang, src)
                .with_context(|| path.to_string())?
            {
                insert.execute(params![key, s.name, s.kind, s.start, s.end, s.parent])?;
            }
            let mut import = tx.prepare_cached("INSERT OR IGNORE INTO imports VALUES(?,?)")?;
            for spec in &parsers.imports {
                import.execute(params![key, spec])?;
            }
            parsed += 1;
            count.0 += 1;
        } else {
            hits += 1;
            count.1 += 1;
        }
        // Component identity belongs to the path, never to shared content.
        let component = matches!(lang.id, "vue" | "svelte" | "astro")
            .then(|| file.file_stem().unwrap().to_str().unwrap());
        let lines = component.map(|_| src.lines().count().max(1));
        tx.prepare_cached("INSERT OR REPLACE INTO files(root,path,hash,language,component,lines) VALUES(?,?,?,?,?,?)")?
            .execute(params![root,path,key,lang.id,component,lines])?;
    }
    tx.execute("UPDATE trees SET indexed=unixepoch() WHERE root=?", [root])?;
    let mut summary = stats(&tx, root)?;
    summary.as_object_mut().unwrap().retain(|id, _| wanted(id));
    for (id, (parsed, hits)) in counts {
        summary[id]["parsed"] = json!(parsed);
        summary[id]["cache_hits"] = json!(hits);
    }
    tx.commit()?;
    Ok(
        json!({"files":parsed+hits,"parsed":parsed,"cache_hits":hits,"skipped":skipped,"languages":summary}),
    )
}
