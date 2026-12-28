use super::*;
use crate::evidence::{definition_evidence, evidence_allowances};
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

struct AskCandidate {
    name: String,
    qualified: String,
    kind: String,
    path: String,
    language: String,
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
        "SELECT name,kind,path,start,end,qualified,parent,language,coalesce(terms,'') FROM definitions WHERE root=?",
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
        ))
    })?;
    let mut rows_vec = Vec::new();
    for row in rows {
        rows_vec.push(row?);
    }
    use rayon::prelude::*;
    let candidates: Vec<AskCandidate> =
        rows_vec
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
                    let whole: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
                    let qualified_whole: String =
                        qualified.chars().filter(|c| c.is_alphanumeric()).collect();
                    AskCandidate {
                        depth: path.matches('/').count(),
                        path_class: ask_path_class(&path),
                        whole: stem(&whole.to_lowercase()),
                        qualified_whole: stem(&qualified_whole.to_lowercase()),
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
                        start_line,
                        end_line,
                    }
                },
            )
            .collect();
    let token_count = candidates
        .iter()
        .map(|candidate| candidate.tokens.len())
        .sum();
    Ok(AskIndex {
        indexed,
        candidates,
        token_count,
    })
}

struct AskOptions {
    limit: u32,
    source: bool,
    full: bool,
    budget: u32,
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
        let mut temporary = false;
        if let Some(index) = built {
            if let Some(old) = cache.entries.remove(root) {
                cache.total = cache.total.saturating_sub(old.token_count);
            }
            // Bound memory using postings rather than files: evidence-rich
            // definitions can carry very different numbers of lexical tokens.
            // An oversize checkout is queried once without caching it; smaller
            // checkouts replace the whole cache when the bounded budget fills.
            if index.token_count > ASK_CACHE_TOKEN_BUDGET {
                temporary = true;
            } else {
                if cache.total + index.token_count > ASK_CACHE_TOKEN_BUDGET {
                    cache.entries.clear();
                    cache.total = 0;
                }
                cache.total += index.token_count;
            }
            cache.entries.insert(root.to_owned(), index);
        }
        let index = cache.entries.get(root).unwrap();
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
        for (candidate, best) in matches {
            let mut score = 0.0;
            let mut coverage = 0.0;
            let mut matched = json!({});
            for (index, best) in best.iter().enumerate() {
                let idf = weighted_frequency[index];
                score += best * idf;
                if *best > 0.0 {
                    // Breadth credit scales sublinearly with match strength: score
                    // already rewards strong hits, while coverage exists to reward breadth.
                    coverage += idf * (best / 8.0).powf(0.75).min(1.0);
                    matched[terms[index].clone()] = json!((best * 100.0).round() / 100.0);
                }
            }
            let coverage = coverage / maximum_coverage;
            let precision = match candidate.kind.as_str() {
                "class" | "interface" | "struct" | "enum" | "trait" => 1.2,
                "function" | "method" => 1.05,
                // Documentation headings and markup are weak evidence for code questions.
                "heading" | "selector" | "keyframes" => 0.4,
                "key" => 0.25,
                _ => 0.8,
            };
            let visibility = if candidate.name.starts_with('_') && !candidate.name.starts_with("__") {
                0.85
            } else {
                1.0
            };
            score *= (0.35 + coverage) * precision * ask_path_penalty(candidate.path_class, query_class) * visibility;
            ranked.push((score, candidate, matched));
        }
        // Independent matches clustered in one file corroborate each other: a
        // file with several relevant definitions is more likely to be the
        // subsystem asked about than an isolated lexical collision elsewhere.
        let mut file_scores: HashMap<&str, HashMap<(&str, &str), f64>> = HashMap::new();
        for (score, candidate, _) in &ranked {
            // Coherence is about independent corroboration. Overrides or hook
            // implementations sharing one bare operation name are grouped here,
            // even though final results retain their distinct qualified names.
            let logical = file_scores.entry(candidate.path.as_str()).or_default();
            let best = logical
                .entry((candidate.name.as_str(), candidate.kind.as_str()))
                .or_insert(0.0);
            *best = best.max(*score);
        }
        let mut file_mass: HashMap<&str, f64> = HashMap::new();
        for (path, logical) in file_scores {
            let mut scores: Vec<f64> = logical.into_values().collect();
            scores.sort_by(|a, b| b.total_cmp(a));
            file_mass.insert(path, scores.into_iter().take(3).sum());
        }
        let maximum_mass = file_mass.values().copied().fold(0.0, f64::max);
        if maximum_mass > 0.0 {
            for (score, candidate, _) in &mut ranked {
                let coherence = file_mass.get(candidate.path.as_str()).copied().unwrap_or(0.0)
                    / maximum_mass;
                *score *= 1.0 + 0.2 * coherence;
            }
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
        let head = deduped.len().min(100);
        let tail = deduped.split_off(head);
        let mut remaining = deduped;
        let mut deduped = Vec::with_capacity(head + tail.len());
        let mut file_counts: HashMap<&str, usize> = HashMap::new();
        while !remaining.is_empty() {
            let mut best_index = 0;
            let mut best_adjusted = f64::NEG_INFINITY;
            for (index, (score, candidate, _)) in remaining.iter().enumerate() {
                let repeats = file_counts.get(candidate.path.as_str()).copied().unwrap_or(0);
                let adjusted = score * 0.65f64.powi(repeats as i32);
                if adjusted > best_adjusted {
                    best_adjusted = adjusted;
                    best_index = index;
                }
            }
            let entry = remaining.remove(best_index);
            *file_counts.entry(entry.1.path.as_str()).or_insert(0) += 1;
            deduped.push(entry);
        }
        deduped.extend(tail);
        let truncated = deduped.len() > limit as usize;
        deduped.truncate(limit as usize);
        let mut results: Vec<Value> = deduped
            .iter()
            .map(|(score, candidate, matched)| {
                let mut hit =
                    json!({"name":candidate.name,"kind":candidate.kind,"path":candidate.path,"start_line":candidate.start_line,"end_line":candidate.end_line});
                if debug {
                    hit["score"] = json!((score * 1000.0).round() / 1000.0);
                    hit["matched"] = matched.clone();
                }
                hit
            })
            .collect();
        let mut source_summary = None;
        if source {
            let budget_bytes = (budget as usize).saturating_mul(4);
            let weights: Vec<f64> = deduped
                .iter()
                .map(|(score, _, _)| score.max(0.0).sqrt() + 0.05)
                .collect();
            let allowances = evidence_allowances(&weights, budget_bytes);
            let mut evidence_bytes = 0usize;
            let mut with_evidence = 0usize;
            let mut truncated_evidence = false;
            for (index, hit) in results.iter_mut().enumerate() {
                let (_, candidate, _) = deduped[index];
                if let Some(evidence) = definition_evidence(
                    root,
                    &candidate.path,
                    candidate.start_line,
                    candidate.end_line,
                    &terms,
                    allowances[index],
                    full,
                ) {
                    evidence_bytes += evidence.bytes;
                    with_evidence += 1;
                    truncated_evidence |= evidence.truncated;
                    hit["evidence"] = evidence.json();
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
        if temporary {
            cache.entries.remove(root);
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
