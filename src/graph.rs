use super::*;
use crate::evidence::{EvidenceLookup, SourceEvidence, definition_evidence, evidence_allowances};
use crate::indexer;
use crate::lexical::{
    identifier_compounds, lexical_tokens, natural_stopword, split_lexical, stem, token_match,
};
use anyhow::{Context, bail};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    process::Command as Git,
    sync::Arc,
};

pub fn open(path: PathBuf) -> Result<Connection> {
    let mut db = Connection::open(path)?;
    db.execute_batch("PRAGMA foreign_keys=ON")?;
    let version = db.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))?;
    ensure!(version <= 5, "Database requires newer codebot");
    let migrated = matches!(version, 1 | 2);
    if migrated {
        db.execute_batch("PRAGMA foreign_keys=OFF")?;
    }
    let tx = db.transaction()?;
    if version == 1 {
        tx.execute_batch(
            "ALTER TABLE files ADD COLUMN language TEXT NOT NULL DEFAULT 'rust';
            ALTER TABLE files ADD COLUMN component TEXT;
            ALTER TABLE files ADD COLUMN lines INTEGER;
            ALTER TABLE symbols ADD COLUMN parent TEXT;",
        )?;
    }
    if migrated {
        tx.execute_batch(
            "DROP VIEW IF EXISTS definitions;
            CREATE TABLE IF NOT EXISTS imports(
              hash TEXT,
              specifier TEXT NOT NULL,
              PRIMARY KEY(hash,specifier)
            );
            CREATE TABLE objects_new(
              id INTEGER PRIMARY KEY,
              key TEXT NOT NULL UNIQUE
            );
            INSERT INTO objects_new(key)
              SELECT hash FROM files UNION SELECT hash FROM symbols UNION SELECT hash FROM imports;
            CREATE TABLE files_new(
              root TEXT REFERENCES trees ON DELETE CASCADE,
              path TEXT,
              object INTEGER NOT NULL REFERENCES objects(id),
              language TEXT NOT NULL,
              component TEXT,
              lines INTEGER,
              PRIMARY KEY(root,path)
            );
            INSERT INTO files_new(root,path,object,language,component,lines)
              SELECT f.root,f.path,o.id,f.language,f.component,f.lines
              FROM files f JOIN objects_new o ON o.key=f.hash;
            CREATE TABLE symbols_new(
              object INTEGER REFERENCES objects(id) ON DELETE CASCADE,
              name TEXT NOT NULL, kind TEXT NOT NULL, start INTEGER, end INTEGER, parent TEXT,
              qualified TEXT NOT NULL
            );
            INSERT INTO symbols_new(object,name,kind,start,end,parent,qualified)
              SELECT o.id,s.name,s.kind,s.start,s.end,s.parent,
              coalesce(s.parent||'.','')||s.name
              FROM symbols s JOIN objects_new o ON o.key=s.hash;
            CREATE TABLE imports_new(
              object INTEGER REFERENCES objects(id) ON DELETE CASCADE,
              specifier TEXT NOT NULL,
              PRIMARY KEY(object,specifier)
            );
            INSERT OR IGNORE INTO imports_new(object,specifier)
              SELECT o.id,i.specifier
              FROM imports i JOIN objects_new o ON o.key=i.hash;
            DROP TABLE imports;
            DROP TABLE symbols;
            DROP TABLE files;
            DROP TABLE IF EXISTS objects;
            ALTER TABLE objects_new RENAME TO objects;
            ALTER TABLE files_new RENAME TO files;
            ALTER TABLE symbols_new RENAME TO symbols;
            ALTER TABLE imports_new RENAME TO imports;",
        )?;
    }
    tx.execute_batch(include_str!("schema.sql"))?;
    if migrated {
        tx.execute_batch("INSERT INTO symbol_search(symbol_search) VALUES('rebuild');")?;
    }
    // Schema 4: file metadata for incremental indexing. Existing rows keep NULL
    // size/mtime and are re-read once, then skipped while unchanged.
    let columns: Vec<String> = tx
        .prepare("PRAGMA table_info(files)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<_>>()?;
    if !columns.iter().any(|column| column == "mtime") {
        tx.execute_batch(
            "ALTER TABLE files ADD COLUMN size INTEGER;
            ALTER TABLE files ADD COLUMN mtime INTEGER;",
        )?;
    }
    let symbol_columns: Vec<String> = tx
        .prepare("PRAGMA table_info(symbols)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<_>>()?;
    if !symbol_columns.iter().any(|column| column == "terms") {
        tx.execute_batch("ALTER TABLE symbols ADD COLUMN terms TEXT;")?;
    }
    tx.commit()?;
    if migrated {
        db.execute_batch("PRAGMA foreign_keys=ON")?;
    }
    Ok(db)
}

fn identity(dir: &Path) -> Result<(String, String)> {
    let mut current = dir.to_path_buf();
    if current.is_file() {
        current.pop();
    }
    let (root, gitdir) = loop {
        let marker = current.join(".git");
        match fs::metadata(&marker) {
            Ok(meta) if meta.is_dir() => break (current.canonicalize()?, marker.canonicalize()?),
            Ok(meta) if meta.is_file() => {
                let contents = fs::read_to_string(&marker)?;
                let target = contents
                    .trim()
                    .strip_prefix("gitdir:")
                    .context("GIT_ERROR: invalid .git file")?
                    .trim();
                let target = Path::new(target);
                let gitdir = if target.is_absolute() {
                    target.to_path_buf()
                } else {
                    current.join(target)
                }
                .canonicalize()?;
                break (current.canonicalize()?, gitdir);
            }
            Ok(_) => bail!("GIT_ERROR: invalid .git object"),
            Err(_) if !current.pop() => bail!("GIT_ERROR: not inside a Git worktree"),
            Err(_) => (),
        }
    };
    let common = match fs::read_to_string(gitdir.join("commondir")) {
        Ok(path) => gitdir.join(path.trim()).canonicalize()?,
        Err(_) => gitdir,
    };
    fn display(path: PathBuf) -> Result<String> {
        let spelling = path
            .to_str()
            .map(str::to_owned)
            .context("GIT_ERROR: non-UTF-8 Git path")?;
        #[cfg(windows)]
        {
            // Path::canonicalize returns extended-length paths (\\?\C:\repo),
            // while Git worktree commands and existing registrations use the
            // ordinary shell spelling with forward slashes (C:/repo).
            let spelling = if let Some(rest) = spelling.strip_prefix(r"\\?\UNC\") {
                format!(r"\\{rest}").replace('\\', "/")
            } else if let Some(rest) = spelling.strip_prefix(r"\\?\") {
                rest.replace('\\', "/")
            } else {
                spelling.replace('\\', "/")
            };
            Ok(spelling)
        }
        #[cfg(not(windows))]
        Ok(spelling)
    }
    Ok((display(common)?, display(root)?))
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let output = Git::new("git")
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false", "-C"])
        .arg(dir)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .output()
        .context("GIT_ERROR: install Git")?;
    ensure!(
        output.status.success(),
        "GIT_ERROR: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?)
}

fn paths(db: &Connection, project: Option<&str>) -> Result<Value> {
    let mut stmt=db.prepare("SELECT project,root,indexed FROM trees WHERE ?1 IS NULL OR project=?1 ORDER BY project,root")?;
    let rows=stmt.query_map([project],|r|Ok(json!({"project":r.get::<_,String>(0)?,"root":r.get::<_,String>(1)?,"indexed_at":r.get::<_,Option<i64>>(2)?})))?;
    Ok(Value::Array(rows.collect::<rusqlite::Result<_>>()?))
}

fn sync(db: &mut Connection, project: &str, root: &str) -> Result<Value> {
    let listing = git(Path::new(root), &["worktree", "list", "--porcelain", "-z"])?;
    let roots: Vec<_> = listing
        .split("\0\0")
        .filter(|entry| !entry.split('\0').any(|f| f == "bare"))
        .filter_map(|entry| entry.split('\0').next()?.strip_prefix("worktree "))
        .collect();
    ensure!(
        roots.contains(&root),
        "Current checkout missing from Git worktree list"
    );
    let tx = db.transaction()?;
    tx.execute("INSERT OR IGNORE INTO projects VALUES(?)", [project])?;
    for old in paths(&tx, Some(project))?.as_array().unwrap() {
        let path = old["root"].as_str().unwrap();
        if !roots.contains(&path) {
            tx.execute("DELETE FROM trees WHERE root=?", [path])?;
        }
    }
    for path in roots {
        tx.execute(
            "DELETE FROM trees WHERE root=? AND project<>?",
            [path, project],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO trees(root,project) VALUES(?,?)",
            [path, project],
        )?;
    }
    tx.commit()?;
    paths(db, Some(project))
}

pub fn run(db: &mut Connection, cwd: PathBuf, cmd: Command) -> Result<Value> {
    match &cmd{
        Command::Status=>return Ok(db.query_row("SELECT (SELECT count(*) FROM projects),(SELECT count(*) FROM trees)",[],|r|
            Ok(json!({"version":env!("CARGO_PKG_VERSION"),"pid":std::process::id(),"projects":r.get::<_,i64>(0)?,"worktrees":r.get::<_,i64>(1)?})))?),
        Command::List=>return paths(db,None),
        _=>()
    }
    let dir = if let Command::Add { path } = &cmd {
        cwd.join(path)
    } else {
        cwd
    };
    let (project, root) = identity(&dir)?;
    let (project, root) = (project.as_str(), root.as_str());
    if matches!(cmd, Command::Add { .. }) {
        return sync(db, project, root);
    }
    ensure!(
        db.prepare("SELECT 1 FROM projects WHERE id=?")?
            .exists([project])?,
        "PROJECT_NOT_REGISTERED: run codebot add ."
    );
    match cmd {
        Command::Remove => {
            let tx = db.transaction()?;
            tx.execute("DELETE FROM projects WHERE id=?", [project])?;
            tx.execute("DELETE FROM objects WHERE NOT EXISTS (SELECT 1 FROM files WHERE files.object=objects.id)",[])?;
            tx.commit()?;
            return Ok(json!({"removed":project}));
        }
        Command::Worktree(Worktree::List) => return paths(db, Some(project)),
        Command::Worktree(Worktree::Sync) => return sync(db, project, root),
        _ => (),
    }
    let indexed: Option<i64> = db
        .query_row(
            "SELECT indexed FROM trees WHERE root=? AND project=?",
            [root, project],
            |r| r.get(0),
        )
        .optional()?
        .context("WORKTREE_UNKNOWN: run codebot worktree sync")?;
    match cmd {
        Command::Visualize { .. } => crate::visualize::snapshot(
            db,
            root,
            indexed.context("INDEX_MISSING: run codebot index")?,
        ),
        Command::Info => Ok(
            json!({"project":project,"root":root,"indexed_at":indexed,"languages":indexer::stats(db,root)?}),
        ),
        Command::Index { lang } => indexer::index(db, root, &lang),
        Command::Ask {
            question,
            lang,
            kind,
            limit,
            source,
            full,
            budget,
        } => {
            languages::validate(&lang)?;
            let indexed = indexed.context("INDEX_MISSING: run codebot index")?;
            ensure!((1..=50).contains(&limit), "Invalid limit");
            ensure!((256..=50000).contains(&budget), "Invalid budget");
            ask_results(
                db,
                root,
                &question,
                &lang,
                &kind,
                indexed,
                AskOptions {
                    limit,
                    source,
                    full,
                    budget,
                },
            )
        }
        Command::Search {
            symbol,
            limit,
            lang,
            kind,
            format,
        } => {
            languages::validate(&lang)?;
            ensure!(indexed.is_some(), "INDEX_MISSING: run codebot index");
            ensure!((1..=200).contains(&limit), "Invalid limit");
            let token = query_path_token(&symbol);
            let ordering = "ORDER BY CASE WHEN name=?2 OR qualified=?2 THEN 0 ELSE 1 END,
                CASE WHEN
                    instr('/'||lower(path)||'/','/test/')>0 OR
                    instr('/'||lower(path)||'/','/tests/')>0 OR
                    instr('/'||lower(path)||'/','/testing/')>0 OR
                    instr('/'||lower(path)||'/','/__tests__/')>0 OR
                    instr('/'||lower(path)||'/','/testdata/')>0 OR
                    instr('/'||lower(path)||'/','/fixture/')>0 OR
                    instr('/'||lower(path)||'/','/fixtures/')>0 OR
                    instr('/'||lower(path)||'/','/example/')>0 OR
                    instr('/'||lower(path)||'/','/examples/')>0 OR
                    instr('/'||lower(path)||'/','/sample/')>0 OR
                    instr('/'||lower(path)||'/','/samples/')>0 OR
                    instr('/'||lower(path)||'/','/bench/')>0 OR
                    instr('/'||lower(path)||'/','/benches/')>0 OR
                    instr('/'||lower(path)||'/','/benchmark/')>0 OR
                    instr('/'||lower(path)||'/','/benchmarks/')>0 OR
                    instr('/'||lower(path)||'/','/__benchmarks__/')>0 OR
                    instr('/'||lower(path)||'/','/docs/')>0 OR
                    lower(path) LIKE '%testutil%' OR
                    lower(path) LIKE '%.test.%' OR
                    lower(path) LIKE '%.spec.%' OR
                    lower(path) LIKE '%!_test.%' ESCAPE '!' OR
                    instr('/'||lower(path),'/test_')>0
                THEN 1 ELSE 0 END,
                CASE WHEN ?6<>'' AND instr(lower(path),?6)>0 THEN 0 ELSE 1 END,
                length(path)-length(replace(path,'/','')),
                CASE WHEN parent IS NULL THEN 0 ELSE 1 END,
                CASE WHEN parent IS NOT NULL AND instr(lower(path),lower(parent))>0 THEN 0 ELSE 1 END,
                name,path,start LIMIT ?3";
            let exact_sql = format!(
                "SELECT name,kind,path,start,end,language,parent,qualified FROM (
                SELECT s.name,s.kind,f.path,s.start,s.end,f.language,s.parent,s.qualified
                FROM symbols s JOIN files f ON f.object=s.object
                WHERE s.name=?2 AND f.root=?1
                AND (?4='[]' OR f.language IN (SELECT value FROM json_each(?4)))
                AND (?5='[]' OR s.kind IN (SELECT value FROM json_each(?5)))
                UNION
                SELECT s.name,s.kind,f.path,s.start,s.end,f.language,s.parent,s.qualified
                FROM symbols s JOIN files f ON f.object=s.object
                WHERE s.qualified=?2 AND f.root=?1
                AND (?4='[]' OR f.language IN (SELECT value FROM json_each(?4)))
                AND (?5='[]' OR s.kind IN (SELECT value FROM json_each(?5)))
                UNION
                SELECT f.component,'component',f.path,1,f.lines,f.language,NULL,f.component
                FROM files f
                WHERE f.component=?2 AND f.root=?1
                AND (?4='[]' OR f.language IN (SELECT value FROM json_each(?4)))
                AND (?5='[]' OR 'component' IN (SELECT value FROM json_each(?5)))
                )
                {ordering}"
            );
            let short_symbols = if symbol.chars().count() < 3 {
                "UNION ALL
                SELECT s.name,s.kind,f.path,s.start,s.end,f.language,s.parent,s.qualified
                FROM symbols s JOIN files f ON f.object=s.object
                WHERE instr(s.qualified,?2)>0 AND f.root=?1
                AND (?4='[]' OR f.language IN (SELECT value FROM json_each(?4)))
                AND (?5='[]' OR s.kind IN (SELECT value FROM json_each(?5)))"
            } else {
                ""
            };
            let fuzzy_sql = format!(
                "SELECT name,kind,path,start,end,language,parent,qualified FROM (
                SELECT s.name,s.kind,f.path,s.start,s.end,f.language,s.parent,s.qualified
                FROM symbol_search(?7) AS search
                JOIN symbols s ON s.rowid=search.rowid
                JOIN files f ON f.object=s.object
                WHERE instr(s.qualified,?2)>0 AND f.root=?1
                AND (?4='[]' OR f.language IN (SELECT value FROM json_each(?4)))
                AND (?5='[]' OR s.kind IN (SELECT value FROM json_each(?5)))
                {short_symbols}
                UNION ALL
                SELECT f.component,'component',f.path,1,f.lines,f.language,NULL,f.component
                FROM files f
                WHERE f.root=?1 AND f.component IS NOT NULL AND instr(f.component,?2)>0
                AND (?4='[]' OR f.language IN (SELECT value FROM json_each(?4)))
                AND (?5='[]' OR 'component' IN (SELECT value FROM json_each(?5)))
                )
                {ordering}"
            );
            let detailed = matches!(format, SearchFormat::Detailed);
            let lang_filter = serde_json::to_string(&lang)?;
            let kind_filter = serde_json::to_string(&kind)?;
            let fts = fts_query(&symbol);
            let read_hits = |stmt: &mut rusqlite::Statement| -> Result<Vec<Value>> {
                let mapper = |r: &rusqlite::Row| {
                    if detailed {
                        Ok(json!({
                            "name":r.get::<_,String>(0)?,"kind":r.get::<_,String>(1)?,"path":r.get::<_,String>(2)?,
                            "start_line":r.get::<_,u32>(3)?,"end_line":r.get::<_,u32>(4)?,
                            "language":r.get::<_,String>(5)?,"parent":r.get::<_,Option<String>>(6)?,"qualified_name":r.get::<_,String>(7)?
                        }))
                    } else {
                        Ok(json!({
                            "path":r.get::<_,String>(2)?,
                            "start_line":r.get::<_,u32>(3)?,"end_line":r.get::<_,u32>(4)?
                        }))
                    }
                };
                let rows = if stmt.parameter_count() == 7 {
                    stmt.query_map(
                        params![
                            root,
                            &symbol,
                            limit + 1,
                            &lang_filter,
                            &kind_filter,
                            &token,
                            &fts
                        ],
                        mapper,
                    )?
                } else {
                    stmt.query_map(
                        params![root, &symbol, limit + 1, &lang_filter, &kind_filter, &token],
                        mapper,
                    )?
                };
                Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
            };
            let mut hits = {
                let mut stmt = db.prepare_cached(&exact_sql)?;
                read_hits(&mut stmt)?
            };
            if hits.len() <= limit as usize {
                // Exact matches are the fast path, not a reason to hide ordinary
                // substring matches. When they do not fill the requested page,
                // rerun the broader query; its ordering keeps exact hits first.
                let mut stmt = db.prepare_cached(&fuzzy_sql)?;
                hits = read_hits(&mut stmt)?;
            }
            let truncated = hits.len() > limit as usize;
            hits.truncate(limit as usize);
            Ok(json!({"results":hits,"truncated":truncated,"indexed_at":indexed}))
        }
        _ => bail!("Invalid server command"),
    }
}

const PATH_TEST: u8 = 1;
const PATH_EXAMPLE: u8 = 2;
const PATH_DOC: u8 = 4;

fn ask_path_class(path: &str) -> u8 {
    let flat = path.to_lowercase().replace('\\', "/");
    let name = flat.rsplit('/').next().unwrap_or_default();
    let lower = format!("/{flat}/");
    let has = |parts: &[&str]| parts.iter().any(|part| lower.contains(part));
    let mut class = 0;
    if has(&[
        "/test/",
        "/tests/",
        "/testing/",
        "/__tests__/",
        "/testdata/",
        "/fixture/",
        "/fixtures/",
        "/bench/",
        "/benches/",
        "/benchmark/",
        "/benchmarks/",
        "/__benchmarks__/",
    ]) || name.starts_with("test_")
        || name.contains("_test.")
        || name.contains(".test.")
        || name.contains(".spec.")
        || name.contains("testutil")
    {
        class |= PATH_TEST;
    }
    if has(&["/example/", "/examples/", "/sample/", "/samples/"]) {
        class |= PATH_EXAMPLE;
    }
    if has(&["/docs/", "/documentation/"]) {
        class |= PATH_DOC;
    }
    class
}

fn query_path_class(terms: &[String]) -> u8 {
    let mut class = 0;
    for term in terms {
        match term.as_str() {
            "test" | "spec" | "fixture" | "benchmark" => class |= PATH_TEST,
            "example" | "sample" => class |= PATH_EXAMPLE,
            "doc" | "document" | "documentation" | "guide" => class |= PATH_DOC,
            _ => (),
        }
    }
    class
}

fn ask_path_penalty(path_class: u8, query_class: u8) -> f64 {
    if path_class == 0 {
        1.0
    } else if path_class & query_class != 0 {
        0.9
    } else {
        0.12
    }
}

fn importable_leaf_candidate(candidate: &AskCandidate) -> bool {
    // Module import syntax can name module-level functions, types and
    // constants, but not methods nested inside those types. Treating methods
    // as competitors for a module-leaf import would give an unfair advantage
    // to same-named public helper functions merely because methods are not
    // importable through that syntax.
    candidate.parent.is_none()
        && matches!(
            candidate.kind.as_str(),
            "function"
                | "class"
                | "struct"
                | "trait"
                | "interface"
                | "enum"
                | "constant"
                | "variable"
                | "type_alias"
                | "module"
        )
}

fn barrel_module_file(path: &str) -> bool {
    let Some(name) = path.rsplit('/').next() else {
        return false;
    };
    matches!(
        name,
        "__init__.py"
            | "__init__.pyi"
            | "index.ts"
            | "index.tsx"
            | "index.js"
            | "index.jsx"
            | "index.mts"
            | "index.cts"
            | "index.mjs"
            | "index.cjs"
            | "mod.rs"
            | "lib.rs"
    )
}

fn compact_whole_identifier(text: &str) -> String {
    let compact: String = text.chars().filter(|ch| ch.is_alphanumeric()).collect();
    stem(&compact.to_lowercase())
}

fn python_module_map<'a>(paths: impl Iterator<Item = &'a str>) -> HashMap<String, Vec<String>> {
    let mut modules: HashMap<String, Vec<String>> = HashMap::new();
    for path in paths {
        let without_extension = ["py", "pyi", "pyw"]
            .iter()
            .find_map(|extension| path.strip_suffix(&format!(".{extension}")));
        let Some(without_extension) = without_extension else {
            continue;
        };
        let module_path = without_extension
            .strip_suffix("/__init__")
            .unwrap_or(without_extension);
        if module_path.is_empty() {
            continue;
        }
        let parts: Vec<&str> = module_path.split('/').collect();
        // Python imports are rooted at a source-layout directory rather than
        // necessarily at the checkout root (src/pkg/module.py -> pkg.module).
        // Index every suffix, but resolution still requires the whole dotted
        // module prefix to match, so this stays deterministic.
        for start in 0..parts.len() {
            modules
                .entry(parts[start..].join("/"))
                .or_default()
                .push(path.to_owned());
        }
    }
    for paths in modules.values_mut() {
        paths.sort();
        paths.dedup();
    }
    modules
}

fn normalize_relative_module(importer: &str, specifier: &str) -> String {
    let mut parts: Vec<&str> = importer.split('/').collect();
    parts.pop();
    for segment in specifier.split('/') {
        match segment {
            "" | "." => (),
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

fn rust_src_prefix_len(path: &str) -> Option<usize> {
    if path.starts_with("src/") {
        Some(4)
    } else {
        path.find("/src/").map(|index| index + 5)
    }
}

fn rust_module_map<'a>(paths: impl Iterator<Item = &'a str>) -> HashMap<String, Vec<String>> {
    let mut modules: HashMap<String, Vec<String>> = HashMap::new();
    for path in paths.filter(|path| path.ends_with(".rs")) {
        let Some(prefix_len) = rust_src_prefix_len(path) else {
            continue;
        };
        let module_path = path[prefix_len..].strip_suffix(".rs").unwrap();
        let key = if matches!(module_path, "lib" | "main") {
            "crate".to_owned()
        } else {
            let module_path = module_path.strip_suffix("/mod").unwrap_or(module_path);
            if module_path.is_empty() {
                continue;
            }
            format!("crate::{}", module_path.replace('/', "::"))
        };
        modules.entry(key).or_default().push(path.to_owned());
    }
    for paths in modules.values_mut() {
        paths.sort();
        paths.dedup();
    }
    modules
}

fn module_file_candidates(importer: &str, base: &str, paths: &HashSet<&str>) -> Vec<String> {
    if base.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut push = |candidate: String| {
        if paths.contains(candidate.as_str()) && !out.contains(&candidate) {
            out.push(candidate);
        }
    };
    push(base.to_owned());
    let extensions: &[&str] = match importer.rsplit('.').next() {
        Some("rs") => &[".rs"],
        Some("py" | "pyi" | "pyw") => &[".py", ".pyi", ".pyw"],
        _ => &[
            ".ts", ".tsx", ".js", ".jsx", ".mts", ".cts", ".mjs", ".cjs", ".vue", ".svelte",
            ".astro",
        ],
    };
    for extension in extensions {
        push(format!("{base}{extension}"));
        push(format!("{base}/index{extension}"));
    }
    out
}

// TypeScript/JavaScript named imports and Rust use imports are stored as
// `module#leaf`. Resolve that small language-neutral encoding here rather
// than teaching scoring about every import syntax. Rust `crate::` paths are
// mapped within the importer's own source crate; relative TypeScript paths are
// normalized lexically against the indexed repository paths.
fn resolve_explicit_import(
    importer: &str,
    specifier: &str,
    paths: &HashSet<&str>,
    rust_modules: &HashMap<String, Vec<String>>,
) -> Vec<(String, String)> {
    let Some((module, leaf)) = specifier.split_once('#') else {
        return Vec::new();
    };
    if leaf.is_empty() {
        return Vec::new();
    }
    let mut targets = Vec::new();
    if module.starts_with("./") || module.starts_with("../") {
        let base = normalize_relative_module(importer, module);
        targets.extend(module_file_candidates(importer, &base, paths));
    } else if (module == "crate" || module.starts_with("crate::"))
        && let Some(paths) = rust_modules.get(module)
    {
        let importer_prefix = rust_src_prefix_len(importer);
        let same_crate: Vec<String> = paths
            .iter()
            .filter(|path| rust_src_prefix_len(path) == importer_prefix)
            .cloned()
            .collect();
        if same_crate.is_empty() {
            targets.extend(paths.iter().cloned());
        } else {
            targets.extend(same_crate);
        }
    }
    targets
        .into_iter()
        .map(|path| (path, leaf.to_owned()))
        .collect()
}

fn resolve_python_import(
    importer: &str,
    specifier: &str,
    modules: &HashMap<String, Vec<String>>,
) -> Vec<(String, String)> {
    let leading_dots = specifier.chars().take_while(|ch| *ch == '.').count();
    let body = &specifier[leading_dots..];
    let segments: Vec<&str> = body.split('.').filter(|part| !part.is_empty()).collect();
    if segments.is_empty() {
        return Vec::new();
    }
    let mut prefix = String::new();
    if leading_dots > 0 {
        let mut base: Vec<&str> = importer.split('/').collect();
        base.pop();
        // One leading dot is the current package; every additional dot ascends
        // one more package level.
        for _ in 1..leading_dots {
            base.pop();
        }
        prefix = base.join("/");
    }
    for module_len in (1..=segments.len()).rev() {
        let module = segments[..module_len].join("/");
        let module = if prefix.is_empty() {
            module
        } else if module.is_empty() {
            prefix.clone()
        } else {
            format!("{prefix}/{module}")
        };
        if let Some(paths) = modules.get(&module) {
            if module_len == segments.len() {
                // A plain module import is real dependency evidence, but it
                // does not identify a particular symbol inside that module.
                return Vec::new();
            }
            let leaf = segments[module_len].to_owned();
            return paths
                .iter()
                .map(|path| (path.clone(), leaf.clone()))
                .collect();
        }
    }
    Vec::new()
}

struct AskCandidate {
    name: String,
    qualified: String,
    kind: String,
    path: String,
    language: String,
    parent: Option<String>,
    content_hash: Arc<str>,
    reference_centrality: f64,
    import_centrality: f64,
    delegation_centrality: f64,
    start_line: i64,
    end_line: i64,
    // Lowercase alphanumeric name, for exact whole-identifier matches.
    whole: String,
    qualified_whole: String,
    depth: usize,
    path_class: u8,
    tokens: Vec<(Arc<str>, f64)>,
}

struct AskIndex {
    indexed: i64,
    candidates: Vec<AskCandidate>,
    reference_edges: Vec<Vec<usize>>,
    token_count: usize,
}

// Tokenizing every definition costs seconds of CPU work in large checkouts,
// while the result only changes when the checkout is re-indexed. The server is
// single-threaded between requests, so keep one parsed copy per root in a
// thread local and rebuild it whenever the index timestamp moves.
struct AskCache {
    entries: HashMap<String, AskIndex>,
    total: usize,
}

// Django's benchmark index is a little above one million weighted postings and
// costs roughly 30 MB once interned. Keep that size useful while still giving
// very large checkouts a deterministic memory boundary.
const ASK_CACHE_TOKEN_BUDGET: usize = 1_500_000;

thread_local! {
    static ASK_CACHE: std::cell::RefCell<AskCache> = std::cell::RefCell::new(AskCache {
        entries: HashMap::new(),
        total: 0,
    });
}

fn build_ask_index(db: &Connection, root: &str, indexed: i64) -> Result<AskIndex> {
    let mut stmt = db.prepare(
        "SELECT d.name,d.kind,d.path,d.start,d.end,d.qualified,d.parent,d.language,coalesce(d.terms,''),o.key FROM definitions d JOIN files f ON f.root=d.root AND f.path=d.path JOIN objects o ON o.id=f.object WHERE d.root=?",
    )?;
    let rows = stmt.query_map([root], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, i64>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, Option<String>>(6)?,
            row.get::<_, String>(7)?,
            row.get::<_, String>(8)?,
            row.get::<_, String>(9)?,
        ))
    })?;
    let mut rows_vec = Vec::new();
    for row in rows {
        rows_vec.push(row?);
    }
    let mut import_stmt = db.prepare(
        "SELECT files.path,imports.specifier FROM imports JOIN files USING(object) WHERE files.root=?",
    )?;
    let import_rows = import_stmt
        .query_map([root], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    use rayon::prelude::*;
    let mut candidates: Vec<AskCandidate> = rows_vec
        .into_par_iter()
        .map_init(
            || {
                (
                    HashMap::<String, Vec<String>>::new(),
                    HashSet::<Arc<str>>::new(),
                )
            },
            |(path_tokens, interned),
             (
                name,
                kind,
                path,
                start_line,
                end_line,
                qualified,
                parent,
                language,
                evidence,
                object_key,
            )| {
                // Paths repeat across every symbol in one file, so tokenize
                // each distinct path once per worker thread.
                if !path_tokens.contains_key(&path) {
                    path_tokens.insert(path.clone(), lexical_tokens(&path));
                }
                let mut weighted: HashMap<String, f64> = HashMap::new();
                for (text, weight) in [
                    (name.as_str(), 8.0),
                    (qualified.as_str(), 3.0),
                    (parent.as_deref().unwrap_or_default(), 3.0),
                    (kind.as_str(), 0.4),
                    (language.as_str(), 0.2),
                ] {
                    for token in lexical_tokens(text) {
                        weighted
                            .entry(token)
                            .and_modify(|old| *old = old.max(weight))
                            .or_insert(weight);
                    }
                }
                for token in &path_tokens[&path] {
                    weighted
                        .entry(token.clone())
                        .and_modify(|old| *old = old.max(1.0))
                        .or_insert(1.0);
                }
                let file_stem = path
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .split('.')
                    .next()
                    .unwrap_or_default();
                for token in lexical_tokens(file_stem) {
                    weighted
                        .entry(token)
                        .and_modify(|old| *old = old.max(2.0))
                        .or_insert(2.0);
                }
                for evidence in evidence.split_whitespace() {
                    if let Some((token, weight)) = evidence.rsplit_once(':')
                            // Older indexes may carry a removed ranking marker;
                            // it is metadata, never lexical evidence.
                            && token != "@stub"
                            && let Ok(weight) = weight.parse::<f64>()
                    {
                        weighted
                            .entry(token.to_owned())
                            .and_modify(|old| *old = old.max(weight))
                            .or_insert(weight);
                    }
                }
                let hash = object_key
                    .rsplit_once(':')
                    .map(|(_, hash)| hash)
                    .unwrap_or(object_key.as_str());
                let content_hash = if let Some(hash) = interned.get(hash) {
                    hash.clone()
                } else {
                    let hash: Arc<str> = Arc::from(hash);
                    interned.insert(hash.clone());
                    hash
                };
                AskCandidate {
                    content_hash,
                    depth: path.matches('/').count(),
                    path_class: ask_path_class(&path),
                    whole: compact_whole_identifier(&name),
                    qualified_whole: compact_whole_identifier(&qualified),
                    tokens: weighted
                        .into_iter()
                        .map(|(token, weight)| {
                            let token = if let Some(token) = interned.get(token.as_str()) {
                                token.clone()
                            } else {
                                let token: Arc<str> = Arc::from(token.as_str());
                                interned.insert(token.clone());
                                token
                            };
                            (token, weight)
                        })
                        .collect(),
                    name,
                    qualified,
                    kind,
                    path,
                    language,
                    parent,
                    reference_centrality: 0.0,
                    import_centrality: 0.0,
                    delegation_centrality: 0.0,
                    start_line,
                    end_line,
                }
            },
        )
        .collect();
    // Lexical reference centrality: compound identifier mentions in other
    // definitions are a cheap, language-agnostic approximation of usage. It is
    // intentionally computed from bounded evidence rather than a full compiler
    // resolution graph; the signal only breaks ties toward implementations the
    // codebase actually composes. Test and documentation references count less
    // than production composition.
    let mut by_whole: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if candidate.whole.len() >= 6 {
            by_whole
                .entry(candidate.whole.as_str())
                .or_default()
                .push(index);
        }
    }
    let mut references = vec![0.0f64; candidates.len()];
    let mut reference_edges: Vec<HashSet<usize>> = vec![HashSet::new(); candidates.len()];
    let mut delegations = vec![0.0f64; candidates.len()];
    for (source_index, source) in candidates.iter().enumerate() {
        let source_weight = if source.path_class & (PATH_TEST | PATH_EXAMPLE | PATH_DOC) != 0 {
            0.25
        } else {
            1.0
        };
        let mut mentioned = HashSet::new();
        for (token, _) in &source.tokens {
            // A candidate's own identifier is indexed as lexical evidence for
            // retrieval, so it is guaranteed to appear in its token set. That
            // is not a reference to another definition and must not count as
            // usage or delegation evidence.
            if token.as_ref() == source.whole {
                continue;
            }
            let Some(targets) = by_whole.get(token.as_ref()) else {
                continue;
            };
            for target in targets {
                if *target != source_index && mentioned.insert(*target) {
                    references[*target] += source_weight;
                    reference_edges[source_index].insert(*target);
                }
            }
        }
    }
    // Explicit Python imports are stronger evidence than a lexical mention:
    // they identify which same-named implementation a module actually depends
    // on. Resolve dotted module imports against the indexed source layout and
    // count each importing file once per target. This is deliberately generic
    // module resolution, not Django- or framework-specific routing.
    let unique_paths: HashSet<&str> = candidates
        .iter()
        .map(|candidate| candidate.path.as_str())
        .collect();
    let modules = python_module_map(unique_paths.iter().copied());
    let rust_modules = rust_module_map(unique_paths.iter().copied());
    let path_set = &unique_paths;
    let mut by_path_whole: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    for (index, candidate) in candidates.iter().enumerate() {
        by_path_whole
            .entry((candidate.path.as_str(), candidate.whole.as_str()))
            .or_default()
            .push(index);
    }
    let mut import_references = vec![0.0f64; candidates.len()];
    let mut counted_imports = HashSet::new();
    for (importer, specifier) in &import_rows {
        let mut importer_weight =
            if ask_path_class(importer) & (PATH_TEST | PATH_EXAMPLE | PATH_DOC) != 0 {
                0.25
            } else {
                1.0
            };
        // Package barrels mostly re-export public API names. They are useful
        // dependency metadata, but much weaker evidence that the re-exported
        // function is the behavioral implementation than an ordinary module
        // that imports the leaf for its own operation.
        if barrel_module_file(importer) {
            importer_weight *= 0.25;
        }
        let resolved = if matches!(importer.rsplit('.').next(), Some("py" | "pyi" | "pyw")) {
            resolve_python_import(importer, specifier, &modules)
        } else {
            resolve_explicit_import(importer, specifier, path_set, &rust_modules)
        };
        for (target_path, leaf) in resolved {
            let leaf = compact_whole_identifier(&leaf);
            let Some(targets) = by_path_whole.get(&(target_path.as_str(), leaf.as_str())) else {
                continue;
            };
            for target in targets {
                if candidates[*target].path == *importer
                    || !counted_imports.insert((importer.clone(), *target))
                {
                    continue;
                }
                import_references[*target] += 3.0 * importer_weight;
                // When the importing file itself defines the same leaf, that
                // local definition is very often a wrapper, re-export, method
                // or adaptation layer around the imported implementation. The
                // directed edge is much stronger than generic import popularity:
                // it identifies which backing implementation the same-named
                // local API depends on.
                if importable_leaf_candidate(&candidates[*target])
                    && by_path_whole
                        .get(&(importer.as_str(), leaf.as_str()))
                        .is_some_and(|local| local.iter().any(|local| *local != *target))
                {
                    delegations[*target] += importer_weight;
                }
            }
        }
    }

    // Keep lexical usage and explicit import evidence in separate normalized
    // channels. Popular utility names can otherwise dominate the denominator
    // and dilute the much higher-precision fact that a production module
    // imports one particular implementation of a same-named symbol.
    let maximum_references = references.iter().copied().fold(0.0, f64::max);
    if maximum_references > 0.0 {
        let denominator = (1.0 + maximum_references).ln();
        for (candidate, count) in candidates.iter_mut().zip(references) {
            candidate.reference_centrality = (1.0 + count).ln() / denominator;
        }
    }
    // Explicit imports are competitive evidence, not a popularity contest.
    // They matter most when several files define the same leaf and an import
    // tells us which of those implementations a module actually depends on.
    // Normalize support within that leaf's candidates; a unique central type
    // imported throughout a repository receives no artificial advantage over
    // the more specific implementation the question asked about.
    let mut leaf_path_count: HashMap<String, HashSet<&str>> = HashMap::new();
    for candidate in &candidates {
        if importable_leaf_candidate(candidate) {
            leaf_path_count
                .entry(candidate.whole.clone())
                .or_default()
                .insert(candidate.path.as_str());
        }
    }
    let mut leaf_max_imports: HashMap<String, f64> = HashMap::new();
    for (index, count) in import_references.iter().copied().enumerate() {
        if count <= 0.0 {
            continue;
        }
        let whole = &candidates[index].whole;
        if importable_leaf_candidate(&candidates[index])
            && leaf_path_count
                .get(whole)
                .is_some_and(|paths| paths.len() > 1)
        {
            leaf_max_imports
                .entry(whole.clone())
                .and_modify(|old| *old = old.max(count))
                .or_insert(count);
        }
    }
    for (candidate, count) in candidates.iter_mut().zip(import_references) {
        candidate.import_centrality = if importable_leaf_candidate(candidate) {
            let competitive = leaf_max_imports
                .get(&candidate.whole)
                .filter(|maximum| **maximum > 0.0)
                .map(|maximum| count / *maximum)
                .unwrap_or(0.0);
            // `import_references` uses three points for one full-strength
            // production import. Preserve that absolute quality after the
            // competitive normalization so one weak barrel re-export is not
            // treated as strongly as an operational module dependency.
            let quality = (count / 3.0).min(1.0);
            (competitive * quality).clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    for (candidate, count) in candidates.iter_mut().zip(delegations) {
        // One confirmed wrapper edge is enough; additional re-exports should
        // not keep amplifying the backing implementation.
        candidate.delegation_centrality = count.min(1.0);
    }

    let reference_edges = reference_edges
        .into_iter()
        .map(|edges| {
            let mut edges: Vec<_> = edges.into_iter().collect();
            edges.sort_unstable();
            edges
        })
        .collect();
    let token_count = candidates
        .iter()
        .map(|candidate| candidate.tokens.len())
        .sum();
    Ok(AskIndex {
        indexed,
        candidates,
        reference_edges,
        token_count,
    })
}

struct AskOptions {
    limit: u32,
    source: bool,
    full: bool,
    budget: u32,
}

fn candidate_evidence(
    root: &str,
    candidate: &AskCandidate,
    terms: &[String],
    allowance: usize,
    full: bool,
) -> Result<Option<SourceEvidence>> {
    match definition_evidence(
        root,
        &candidate.path,
        candidate.content_hash.as_ref(),
        (candidate.start_line, candidate.end_line),
        terms,
        allowance,
        full,
    ) {
        EvidenceLookup::Evidence(evidence) => Ok(Some(evidence)),
        EvidenceLookup::Missing => Ok(None),
        EvidenceLookup::Stale => bail!(
            "INDEX_STALE: {} changed since indexing; run codebot index",
            candidate.path
        ),
    }
}

fn ask_results(
    db: &Connection,
    root: &str,
    question: &str,
    lang: &[String],
    kind: &[String],
    indexed: i64,
    options: AskOptions,
) -> Result<Value> {
    let AskOptions {
        limit,
        source,
        full,
        budget,
    } = options;
    let filter_terms = |tokens: Vec<(String, f64)>| {
        tokens.into_iter().fold(
            Vec::new(),
            |mut terms: Vec<(String, f64)>, (token, importance)| {
                let stemmed = stem(&token);
                if let Some((_, old)) = terms.iter_mut().find(|(old, _)| *old == stemmed) {
                    *old = old.max(importance);
                } else {
                    terms.push((stemmed, importance));
                }
                terms
            },
        )
    };
    let compounds = identifier_compounds(question);
    let compound_terms: HashSet<String> = compounds.iter().map(|token| stem(token)).collect();
    let mut raw_tokens = split_lexical(question);
    let aliases: Vec<&str> = raw_tokens
        .windows(2)
        .filter_map(|pair| match (pair[0].as_str(), pair[1].as_str()) {
            ("regular", "expression") => Some("regex"),
            ("command", "line") => Some("cli"),
            ("environment", "variable") => Some("env"),
            _ => None,
        })
        .collect();
    raw_tokens.extend(aliases.into_iter().map(str::to_owned));
    raw_tokens.extend(compounds);
    // Without a parser, a nearby non-filler noun before an inflected verb is
    // a useful approximation of the verb's object: "nodes created", "state is
    // read". Give that head noun a small boost without removing the modifier.
    let mut object_heads = HashSet::new();
    for (index, token) in raw_tokens.iter().enumerate() {
        if token.ends_with("ed") || token.ends_with("ing") {
            for before in (0..index).rev().take(3) {
                let candidate = &raw_tokens[before];
                if !natural_stopword(candidate)
                    && !matches!(
                        candidate.as_str(),
                        "after" | "before" | "during" | "once" | "when" | "while"
                    )
                {
                    object_heads.insert(before);
                    break;
                }
            }
        }
    }
    let mut contextual = false;
    let positioned_tokens: Vec<(String, f64)> = raw_tokens
        .iter()
        .enumerate()
        .filter_map(|(index, token)| {
            if matches!(
                token.as_str(),
                "after" | "before" | "during" | "once" | "when" | "while"
            ) {
                contextual = true;
                return None;
            }
            // Subordinate time/ordering clauses provide context, but the main
            // clause usually names the behavior being asked about. Inflected
            // verbs in that main clause identify the operation itself, so give
            // them slightly more weight than nearby nouns and modifiers.
            let mut importance = if contextual { 0.55 } else { 1.0 };
            if token.ends_with("ed") || token.ends_with("ing") {
                importance *= 1.2;
            }
            if object_heads.contains(&index) {
                importance *= 1.2;
            }
            if compound_terms.contains(&stem(token)) {
                importance *= 1.8;
            }
            Some((token.clone(), importance))
        })
        .collect();
    let unstopped = filter_terms(
        positioned_tokens
            .iter()
            .filter(|(token, _)| !natural_stopword(token))
            .cloned()
            .collect(),
    );
    let mut positioned = if unstopped.is_empty() {
        filter_terms(positioned_tokens)
    } else {
        unstopped
    };
    // One- and two-letter fragments are acronym-splitting noise (URLs -> ur, ls)
    // whose rarity gives them outsized weight; keep them only when the question
    // has nothing else to say.
    if positioned.iter().any(|(term, _)| term.len() >= 3) {
        positioned.retain(|(term, _)| term.len() >= 3);
    }
    positioned.truncate(12);
    ensure!(!positioned.is_empty(), "Question has no searchable words");
    let term_importance: Vec<f64> = positioned
        .iter()
        .map(|(_, importance)| *importance)
        .collect();
    let terms: Vec<String> = positioned.into_iter().map(|(term, _)| term).collect();
    let query_class = query_path_class(&terms);

    let stale = ASK_CACHE.with(|cache| {
        cache
            .borrow()
            .entries
            .get(root)
            .is_none_or(|index| index.indexed != indexed)
    });
    let built = if stale {
        Some(build_ask_index(db, root, indexed)?)
    } else {
        None
    };

    let debug = std::env::var_os("CODEBOT_ASK_DEBUG").is_some();
    use rayon::prelude::*;
    ASK_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let mut local_index = None;
        if let Some(index) = built {
            if let Some(old) = cache.entries.remove(root) {
                cache.total = cache.total.saturating_sub(old.token_count);
            }
            // Bound memory using postings rather than files: evidence-rich
            // definitions can carry very different numbers of lexical tokens.
            // An oversize checkout is queried once from this local value and
            // dropped even when evidence rendering fails; smaller checkouts
            // replace the whole cache when the bounded budget fills.
            if index.token_count > ASK_CACHE_TOKEN_BUDGET {
                local_index = Some(index);
            } else {
                if cache.total + index.token_count > ASK_CACHE_TOKEN_BUDGET {
                    cache.entries.clear();
                    cache.total = 0;
                }
                cache.total += index.token_count;
                cache.entries.insert(root.to_owned(), index);
            }
        }
        let index = if let Some(index) = local_index.as_ref() {
            index
        } else {
            cache.entries.get(root).unwrap()
        };
        let candidates: Vec<&AskCandidate> = index
            .candidates
            .iter()
            .filter(|candidate| {
                (lang.is_empty() || lang.contains(&candidate.language))
                    && (kind.is_empty() || kind.contains(&candidate.kind))
            })
            .collect();

        let total = candidates.len() as f64;
        // One parallel pass computes each candidate's best weight per term;
        // document frequencies and final scores derive from it without re-matching.
        let matches: Vec<(&AskCandidate, Vec<f64>)> = candidates
            .into_par_iter()
            .map(|candidate| {
                let best: Vec<f64> = terms
                    .iter()
                    .map(|term| {
                        let mut best: f64 = 0.0;
                        for (token, weight) in &candidate.tokens {
                            best = best.max(token_match(term, token) * weight);
                        }
                        // A term equal to the whole identifier (QuerySet, not
                        // _get_queryset) is the strongest evidence of relevance.
                        if !candidate.whole.is_empty() && *term == candidate.whole {
                            best = best.max(16.0);
                        } else if !candidate.qualified_whole.is_empty()
                            && *term == candidate.qualified_whole
                        {
                            best = best.max(10.0);
                        }
                        best
                    })
                    .collect();
                (candidate, best)
            })
            .filter(|(_, best)| best.iter().any(|b| *b > 0.0))
            .collect();

        // A container or outer callable is often the right entry point even
        // though the decisive implementation evidence lives in a child method
        // or nested closure. Propagate a capped fraction of each child's term
        // evidence to its immediate parent. The cap is deliberate: a child
        // named exactly like a query term should corroborate the parent, not
        // transfer its whole name score and make the container a lexical mirror
        // of every implementation detail inside it.
        let mut inherited = vec![vec![0.0f64; terms.len()]; matches.len()];
        let mut identity = HashMap::new();
        for (index, (candidate, _)) in matches.iter().enumerate() {
            identity.insert((candidate.path.as_str(), candidate.qualified.as_str()), index);
        }
        for (child_index, (candidate, child_best)) in matches.iter().enumerate() {
            let Some(parent) = candidate.parent.as_deref() else {
                continue;
            };
            let Some(parent_index) = identity
                .get(&(candidate.path.as_str(), parent))
                .copied()
                .filter(|parent_index| *parent_index != child_index)
            else {
                continue;
            };
            let parent_is_type = matches!(
                matches[parent_index].0.kind.as_str(),
                "class" | "struct" | "trait" | "impl" | "module" | "component"
            );
            for (term_index, best) in child_best.iter().enumerate() {
                // Type containers are cohesive API entry points, so a method's
                // exact name is meaningful evidence for the container. Nested
                // helper functions are implementation details instead: their
                // behavioral evidence should corroborate the outer callable,
                // but their exact names must not turn every orchestrating
                // function into a mirror of the small helpers it happens to use.
                let cap = if parent_is_type { 4.0 } else { 1.2 };
                let corroboration = best.min(cap) * 0.8;
                inherited[parent_index][term_index] =
                    inherited[parent_index][term_index].max(corroboration);
            }
        }

        let mut frequency = vec![0.0; terms.len()];
        for (_, best) in &matches {
            for (index, best) in best.iter().enumerate() {
                if *best > 0.0 {
                    frequency[index] += 1.0;
                }
            }
        }
        let inverse_frequency: Vec<f64> = frequency
            .iter()
            .map(|found| ((total + 1.0) / (found + 1.0)).ln() + 1.0)
            .collect();
        let weighted_frequency: Vec<f64> = inverse_frequency
            .iter()
            .zip(term_importance.iter())
            .map(|(idf, importance)| idf * importance)
            .collect();
        let maximum_coverage: f64 = weighted_frequency.iter().sum();

        let mut ranked: Vec<(f64, &AskCandidate, Value)> = Vec::new();
        for (match_index, (candidate, best)) in matches.into_iter().enumerate() {
            let mut score = 0.0;
            let mut coverage = 0.0;
            let mut matched = json!({});
            for (index, direct_best) in best.iter().enumerate() {
                let best = direct_best.max(inherited[match_index][index]);
                let idf = weighted_frequency[index];
                score += best * idf;
                if best > 0.0 {
                    // Breadth credit is binary: score already rewards match
                    // strength, while coverage exists to reward breadth.
                    coverage += idf;
                    matched[terms[index].clone()] = json!((best * 100.0).round() / 100.0);
                }
            }
            let coverage = coverage / maximum_coverage;
            let precision = match candidate.kind.as_str() {
                "class" | "struct" | "trait" => 0.8,
                "function" | "method" => 1.05,
                // Documentation headings and markup are weak evidence for code questions.
                "heading" | "selector" | "keyframes" => 0.4,
                "key" => 0.25,
                _ => 0.6,
            };
            let visibility = if candidate.name.starts_with("__") && candidate.name.ends_with("__") {
                0.4
            } else if candidate.name.starts_with('_') {
                0.85
            } else {
                1.0
            };
            score *= (0.35 + coverage) * precision * ask_path_penalty(candidate.path_class, query_class) * visibility;
            ranked.push((score, candidate, matched));
        }
        // Independent matches clustered in one file corroborate each other, but
        // raw score mass can amplify a single lexical collision. Measure the
        // breadth of query concepts covered anywhere in the file instead: a
        // subsystem whose definitions collectively cover both sides of an
        // "registered and invoked" question is stronger than one exact-looking
        // helper that covers only one side.
        let term_positions: HashMap<&str, usize> = terms
            .iter()
            .enumerate()
            .map(|(index, term)| (term.as_str(), index))
            .collect();
        let mut file_terms: HashMap<&str, Vec<f64>> = HashMap::new();
        for (_, candidate, matched) in &ranked {
            let widths = file_terms
                .entry(candidate.path.as_str())
                .or_insert_with(|| vec![0.0; terms.len()]);
            if let Some(matches) = matched.as_object() {
                for (term, best) in matches {
                    if let Some(index) = term_positions.get(term.as_str())
                        && let Some(best) = best.as_f64()
                    {
                        widths[*index] = widths[*index].max(best);
                    }
                }
            }
        }
        let mut file_coverage: HashMap<&str, f64> = HashMap::new();
        for (path, best) in file_terms {
            let coverage: f64 = best
                .iter()
                .enumerate()
                .filter(|(_, best)| **best > 0.0)
                .map(|(index, _)| weighted_frequency[index])
                .sum();
            file_coverage.insert(path, coverage / maximum_coverage);
        }
        let maximum_coverage_in_file = file_coverage.values().copied().fold(0.0, f64::max);
        if maximum_coverage_in_file > 0.0 {
            for (score, candidate, _) in &mut ranked {
                let coherence = file_coverage
                    .get(candidate.path.as_str())
                    .copied()
                    .unwrap_or(0.0)
                    / maximum_coverage_in_file;
                *score *= 1.0 + 0.2 * coherence;
            }
        }
        for (score, candidate, _) in &mut ranked {
            *score *= 1.0 + 0.2 * candidate.reference_centrality;
            // Ambiguity-resolving imports and directed delegation often come
            // from the same dependency edge. Treat them as one structural
            // support signal rather than multiplying the same fact twice.
            let structural_support = candidate
                .import_centrality
                .max(candidate.delegation_centrality);
            *score *= 1.0 + 0.3 * structural_support;
        }
        ranked.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                // Equal lexical scores often include a thin forwarding helper
                // beside the implementation it calls. Prefer the candidate with
                // richer independent evidence before falling back to location.
                .then(b.1.tokens.len().cmp(&a.1.tokens.len()))
                .then(a.1.depth.cmp(&b.1.depth))
                .then(a.1.path.cmp(&b.1.path))
                .then(a.1.start_line.cmp(&b.1.start_line))
        });
        let scored: Vec<(f64, &AskCandidate)> = ranked
            .iter()
            .map(|(score, candidate, _)| (*score, *candidate))
            .collect();
        let mut candidate_indices = HashMap::new();
        for (candidate_index, candidate) in index.candidates.iter().enumerate() {
            candidate_indices.insert(
                (
                    candidate.path.as_str(),
                    candidate.qualified.as_str(),
                    candidate.kind.as_str(),
                ),
                candidate_index,
            );
        }
        let score_by_key: HashMap<(&str, &str, &str), f64> = ranked
            .iter()
            .map(|(score, candidate, _)| {
                (
                    (
                        candidate.path.as_str(),
                        candidate.qualified.as_str(),
                        candidate.kind.as_str(),
                    ),
                    *score,
                )
            })
            .collect();
        let matched_by_key: HashMap<(&str, &str, &str), Value> = ranked
            .iter()
            .map(|(_, candidate, matched)| {
                (
                    (
                        candidate.path.as_str(),
                        candidate.qualified.as_str(),
                        candidate.kind.as_str(),
                    ),
                    matched.clone(),
                )
            })
            .collect();
        let implementation_lead = |start_index: usize| {
            let mut visited = HashSet::from([start_index]);
            let mut current = start_index;
            for depth in 0..2 {
                let current_name_tokens: HashSet<String> = lexical_tokens(&index.candidates[current].name)
                    .into_iter()
                    .filter(|token| token.len() >= 3)
                    .collect();
                let mut best: Option<(f64, usize)> = None;
                for target in &index.reference_edges[current] {
                    if visited.contains(target) {
                        continue;
                    }
                    let target_candidate = &index.candidates[*target];
                    let target_name_tokens: HashSet<String> = lexical_tokens(&target_candidate.name)
                        .into_iter()
                        .filter(|token| {
                            token.len() >= 3
                                && !matches!(token.as_str(), "creat" | "impl" | "object" | "new")
                        })
                        .collect();
                    if !current_name_tokens
                        .iter()
                        .any(|token| target_name_tokens.contains(token))
                    {
                        continue;
                    }
                    let container = matches!(
                        target_candidate.kind.as_str(),
                        "class" | "struct" | "trait" | "interface" | "impl"
                    );
                    if !container
                        && !matches!(
                            target_candidate.kind.as_str(),
                            "function" | "method" | "macro"
                        )
                    {
                        continue;
                    }
                    let key = (
                        target_candidate.path.as_str(),
                        target_candidate.qualified.as_str(),
                        target_candidate.kind.as_str(),
                    );
                    let Some(score) = score_by_key.get(&key).copied() else {
                        continue;
                    };
                    if score <= 0.0 {
                        continue;
                    }
                    let lines = target_candidate
                        .end_line
                        .saturating_sub(target_candidate.start_line)
                        + 1;
                    let mut weight = score * if container { 2.0 } else { 1.0 };
                    if lines >= 8 {
                        weight *= 1.15;
                    }
                    if target_candidate.path_class & (PATH_TEST | PATH_EXAMPLE | PATH_DOC) != 0 {
                        weight *= 0.25;
                    }
                    if best.is_none_or(|(best_weight, _)| weight > best_weight) {
                        best = Some((weight, *target));
                    }
                }
                let (_, target) = best?;
                visited.insert(target);
                let target_candidate = &index.candidates[target];
                let container = matches!(
                    target_candidate.kind.as_str(),
                    "class" | "struct" | "trait" | "interface" | "impl"
                );
                let lines = target_candidate
                    .end_line
                    .saturating_sub(target_candidate.start_line)
                    + 1;
                if container || lines >= 8 || depth == 1 {
                    return Some(target);
                }
                current = target;
            }
            None
        };
        // Overloads and copies of one logical definition in a single file waste
        // the small retrieval budget: report only the best-scored copy per file.
        let mut deduped: Vec<(f64, &AskCandidate, Value)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for entry in ranked {
            if seen.insert((
                entry.1.qualified.as_str(),
                entry.1.kind.as_str(),
                entry.1.path.as_str(),
            )) {
                deduped.push(entry);
            }
        }
        let truncated = deduped.len() > limit as usize;
        deduped.truncate(limit as usize);
        let top_keys: HashSet<(&str, &str, &str)> = deduped
            .iter()
            .take(2)
            .map(|(_, candidate, _)| {
                (
                    candidate.path.as_str(),
                    candidate.qualified.as_str(),
                    candidate.kind.as_str(),
                )
            })
            .collect();
        let mut related: Vec<Vec<&AskCandidate>> = deduped
            .iter()
            .enumerate()
            .map(|(result_index, (parent_score, candidate, _))| {
                if result_index >= 5
                    || !matches!(
                        candidate.kind.as_str(),
                        "class" | "struct" | "trait" | "interface" | "impl" | "module" | "component"
                    )
                {
                    return Vec::new();
                }
                let mut children: Vec<(f64, &AskCandidate)> = scored
                    .iter()
                    .filter_map(|(score, child)| {
                        if child.path != candidate.path
                            || child.qualified == candidate.qualified
                            || !matches!(child.kind.as_str(), "function" | "method" | "macro")
                            || !child.parent.as_deref().is_some_and(|parent| {
                                parent == candidate.name || parent == candidate.qualified
                            })
                            || top_keys.contains(&(
                                child.path.as_str(),
                                child.qualified.as_str(),
                                child.kind.as_str(),
                            ))
                            || *score < parent_score * 0.12
                        {
                            return None;
                        }
                        Some((*score, *child))
                    })
                    .collect();
                let usefulness = |child: &AskCandidate, score: f64| {
                    let lines = child.end_line.saturating_sub(child.start_line) + 1;
                    let factor = if lines <= 3 {
                        0.45
                    } else if lines <= 5 {
                        0.7
                    } else {
                        1.0
                    };
                    score * factor
                };
                children.sort_by(|a, b| {
                    usefulness(b.1, b.0)
                        .total_cmp(&usefulness(a.1, a.0))
                        .then(b.1.tokens.len().cmp(&a.1.tokens.len()))
                        .then(a.1.start_line.cmp(&b.1.start_line))
                });
                children
                    .into_iter()
                    .take(if source { 3 } else { 2 })
                    .map(|(_, child)| child)
                    .collect()
            })
            .collect();
        for (result_index, (_, candidate, _)) in deduped.iter().enumerate() {
            let lines = candidate.end_line.saturating_sub(candidate.start_line) + 1;
            if result_index >= 5
                || !related[result_index].is_empty()
                || !matches!(candidate.kind.as_str(), "function" | "method" | "macro")
                || lines > 4
            {
                continue;
            }
            let key = (
                candidate.path.as_str(),
                candidate.qualified.as_str(),
                candidate.kind.as_str(),
            );
            let Some(start_index) = candidate_indices.get(&key).copied() else {
                continue;
            };
            if let Some(target) = implementation_lead(start_index) {
                let target_candidate = &index.candidates[target];
                let target_key = (
                    target_candidate.path.as_str(),
                    target_candidate.qualified.as_str(),
                    target_candidate.kind.as_str(),
                );
                if target_key != key {
                    related[result_index].push(target_candidate);
                }
            }
        }
        let mut results: Vec<Value> = deduped
            .iter()
            .map(|(score, candidate, matched)| {
                let mut hit =
                    json!({"name":candidate.name,"kind":candidate.kind,"path":candidate.path,"start_line":candidate.start_line,"end_line":candidate.end_line});
                if debug {
                    hit["score"] = json!((score * 1000.0).round() / 1000.0);
                    hit["matched"] = matched.clone();
                    hit["centrality"] = json!((candidate.reference_centrality * 1000.0).round() / 1000.0);
                    hit["import_centrality"] =
                        json!((candidate.import_centrality * 1000.0).round() / 1000.0);
                    hit["delegation_centrality"] =
                        json!((candidate.delegation_centrality * 1000.0).round() / 1000.0);
                }
                hit
            })
            .collect();
        for (index, hit) in results.iter_mut().enumerate() {
            if !related[index].is_empty() {
                hit["related"] = json!(related[index]
                    .iter()
                    .map(|child| {
                        json!({"name":child.name,"kind":child.kind,"path":child.path,"start_line":child.start_line,"end_line":child.end_line})
                    })
                    .collect::<Vec<_>>());
            }
        }
        let mut source_summary = None;
        if source {
            let budget_bytes = (budget as usize).saturating_mul(4);
            let top_score = deduped
                .first()
                .map(|(score, _, _)| score.max(0.0))
                .unwrap_or(1.0)
                .max(1.0);
            // Context allocation should follow the retrieval cascade rather
            // than spread the budget almost evenly across ten near-tied
            // locations. Relative score preserves confidence gaps while rank
            // decay keeps lower alternatives available as pointers instead of
            // giving them implementation-sized shares.
            let weights: Vec<f64> = deduped
                .iter()
                .enumerate()
                .map(|(index, (score, _, _))| {
                    let relative = (score.max(0.0) / top_score).clamp(0.0, 1.0);
                    relative.powi(2) / (index + 1) as f64 + 0.02
                })
                .collect();
            let allowances = evidence_allowances(&weights, budget_bytes);
            let mut evidence_bytes = 0usize;
            let mut with_evidence = 0usize;
            let mut truncated_evidence = false;
            let mut substantive_top_evidence = false;
            let mut evidence_keys = HashSet::new();
            for (index, hit) in results.iter_mut().enumerate() {
                let (_, candidate, _) = deduped[index];
                let allowance = if matches!(
                    candidate.kind.as_str(),
                    "class" | "struct" | "trait" | "interface" | "impl" | "module" | "component"
                ) {
                    allowances[index].min(512)
                } else {
                    allowances[index]
                };
                if let Some(evidence) =
                    candidate_evidence(root, candidate, &terms, allowance, full)?
                {
                    let span_lines = candidate.end_line.saturating_sub(candidate.start_line) + 1;
                    substantive_top_evidence |= index < 2
                        && matches!(candidate.kind.as_str(), "function" | "method" | "macro")
                        && evidence.complete
                        && span_lines >= 8;
                    evidence_bytes += evidence.bytes;
                    with_evidence += 1;
                    truncated_evidence |= evidence.truncated;
                    evidence_keys.insert((
                        candidate.path.as_str(),
                        candidate.qualified.as_str(),
                        candidate.kind.as_str(),
                    ));
                    hit["evidence"] = evidence.json();
                }
            }
            let mut remaining_bytes = budget_bytes.saturating_sub(evidence_bytes);
            let mut used_related_container = false;
            let decisive_related = |child: &AskCandidate| {
                let key = (
                    child.path.as_str(),
                    child.qualified.as_str(),
                    child.kind.as_str(),
                );
                matched_by_key.get(&key).and_then(|matched| matched.as_object()).is_some_and(|matched| {
                    matched.values().any(|weight| {
                        weight.as_f64().is_some_and(|weight| weight >= 6.0)
                    })
                })
            };
            for (index, hit) in results.iter_mut().enumerate().take(5) {
                let (_, candidate, _) = deduped[index];
                let container_candidate = matches!(
                    candidate.kind.as_str(),
                    "class" | "struct" | "trait" | "interface" | "impl"
                );
                let wrapper_candidate = matches!(candidate.kind.as_str(), "function" | "method" | "macro")
                    && candidate.end_line.saturating_sub(candidate.start_line) < 4;
                let lead_already_top = related[index].iter().any(|lead| {
                    deduped.iter().take(2).any(|(_, child, _)| {
                        child.path == lead.path
                            && child.qualified == lead.qualified
                            && child.kind == lead.kind
                    })
                });
                if used_related_container
                    || (!container_candidate && !wrapper_candidate)
                    || (container_candidate && index >= 2)
                    || (wrapper_candidate && index >= 2)
                    || remaining_bytes < 320
                    || lead_already_top
                {
                    continue;
                }
                let Some(children) = hit
                    .get_mut("related")
                    .and_then(Value::as_array_mut)
                    .filter(|children| !children.is_empty())
                else {
                    continue;
                };
                let child_limit = if substantive_top_evidence { 1 } else { 3 };
                let mut candidate_related_substantive = false;
                for child_index in 0..children.len().min(child_limit) {
                    if remaining_bytes < 320 {
                        break;
                    }
                    let child = related[index][child_index];
                    if !wrapper_candidate && !decisive_related(child) {
                        continue;
                    }
                    let evidence_key = (
                        child.path.as_str(),
                        child.qualified.as_str(),
                        child.kind.as_str(),
                    );
                    if evidence_keys.contains(&evidence_key) {
                        continue;
                    }
                    let allowance = remaining_bytes.min(if wrapper_candidate {
                        4096
                    } else if substantive_top_evidence {
                        768
                    } else {
                        1536
                    });
                    if let Some(evidence) =
                        candidate_evidence(root, child, &terms, allowance, full)?
                    {
                        let substantive_child = evidence.complete
                            && child.end_line.saturating_sub(child.start_line) + 1 >= 6;
                        candidate_related_substantive |= substantive_child;
                        evidence_bytes += evidence.bytes;
                        evidence_keys.insert(evidence_key);
                        remaining_bytes = remaining_bytes.saturating_sub(evidence.bytes);
                        truncated_evidence |= evidence.truncated;
                        children[child_index]["evidence"] = evidence.json();
                    }
                }
                used_related_container |= container_candidate && candidate_related_substantive;
            }
            let mut covered_terms = vec![false; terms.len()];
            for (result_index, hit) in results.iter().enumerate() {
                if hit.get("evidence").is_none() {
                    continue;
                }
                let Some(matched) = deduped[result_index].2.as_object() else {
                    continue;
                };
                for (term_index, term) in terms.iter().enumerate() {
                    if matched
                        .get(term)
                        .and_then(Value::as_f64)
                        .is_some_and(|weight| weight >= 1.0)
                    {
                        covered_terms[term_index] = true;
                    }
                }
            }
            let mut missing_terms: Vec<usize> = terms
                .iter()
                .enumerate()
                .filter_map(|(term_index, _)| {
                    (!covered_terms[term_index] && weighted_frequency[term_index] >= 5.0)
                        .then_some(term_index)
                })
                .collect();
            missing_terms.sort_by(|a, b| {
                weighted_frequency[*b]
                    .total_cmp(&weighted_frequency[*a])
                    .then(a.cmp(b))
            });
            let mut complementary_added = false;
            for term_index in missing_terms {
                if complementary_added || remaining_bytes < 480 {
                    break;
                }
                for result_index in 2..results.len().min(8) {
                    if results[result_index].get("evidence").is_some() {
                        continue;
                    }
                    let (score, candidate, matched) = &deduped[result_index];
                    if *score < top_score * 0.45 {
                        continue;
                    }
                    let covers_term = matched
                        .get(&terms[term_index])
                        .and_then(Value::as_f64)
                        .is_some_and(|weight| weight >= 1.0);
                    if !covers_term {
                        continue;
                    }
                    let allowance = remaining_bytes.min(2048);
                    if let Some(evidence) =
                        candidate_evidence(root, candidate, &terms, allowance, full)?
                    {
                        evidence_bytes += evidence.bytes;
                        with_evidence += 1;
                        remaining_bytes = remaining_bytes.saturating_sub(evidence.bytes);
                        truncated_evidence |= evidence.truncated;
                        results[result_index]["evidence"] = evidence.json();
                        complementary_added = true;
                        break;
                    }
                }
            }
            source_summary = Some(json!({
                "mode": if full { "full" } else { "focused" },
                "budget_tokens": budget,
                "budget_bytes": budget_bytes,
                "evidence_bytes": evidence_bytes,
                "estimated_evidence_tokens": evidence_bytes.div_ceil(4),
                "results_with_evidence": with_evidence,
                "truncated": truncated_evidence || with_evidence < results.len(),
            }));
        }
        let mut reply = json!({"results":results,"truncated":truncated,"terms":terms});
        if let Some(summary) = source_summary {
            reply["source"] = summary;
        }
        if debug {
            let idf: serde_json::Map<String, Value> = terms
                .iter()
                .cloned()
                .zip(inverse_frequency.iter().copied())
                .map(|(term, value)| (term, json!(value)))
                .collect();
            reply["idf"] = json!(idf);
            reply["index_tokens"] = json!(index.token_count);
        }
        Ok(reply)
    })
}

fn fts_query(symbol: &str) -> String {
    let chars: Vec<_> = symbol.chars().collect();
    if chars.len() < 3 {
        return "\"\"".to_owned();
    }
    let score = |trigram: &[char]| {
        trigram.iter().fold(0, |score, ch| {
            score
                + if ch.is_uppercase() || ch.is_numeric() {
                    3
                } else if !ch.is_alphanumeric() {
                    2
                } else {
                    0
                }
        }) + usize::from(
            trigram[0].is_lowercase() && trigram[1].is_uppercase()
                || trigram[1].is_lowercase() && trigram[2].is_uppercase(),
        ) * 2
    };
    let mut trigram = &chars[..3];
    let mut best = score(trigram);
    for candidate in chars.windows(3).skip(1) {
        let candidate_score = score(candidate);
        if candidate_score > best {
            trigram = candidate;
            best = candidate_score;
        }
    }
    format!(
        "\"{}\"",
        trigram.iter().collect::<String>().replace('"', "\"\"")
    )
}

fn query_path_token(symbol: &str) -> String {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut previous_lower = false;
    for ch in symbol.chars() {
        if ch.is_alphanumeric() {
            if previous_lower && ch.is_uppercase() && !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            previous_lower = ch.is_lowercase();
            current.extend(ch.to_lowercase());
        } else {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            previous_lower = false;
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
        .into_iter()
        .find(|token| token.len() >= 3)
        .unwrap_or_default()
}
