use super::*;
use crate::indexer;
use anyhow::{Context, bail};
use rusqlite::{Connection, OptionalExtension, params};
use std::{collections::HashMap, fs, path::Path, process::Command as Git};

pub fn open(path: PathBuf) -> Result<Connection> {
    let mut db = Connection::open(path)?;
    db.execute_batch("PRAGMA foreign_keys=ON")?;
    let version = db.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))?;
    ensure!(version <= 4, "Database requires newer codebot");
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
    let display = |path: PathBuf| {
        path.to_str()
            .map(str::to_owned)
            .context("GIT_ERROR: non-UTF-8 Git path")
    };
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
        } => {
            languages::validate(&lang)?;
            let indexed = indexed.context("INDEX_MISSING: run codebot index")?;
            ensure!((1..=50).contains(&limit), "Invalid limit");
            ask_results(db, root, &question, &lang, &kind, limit, indexed)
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
                    lower(path) LIKE '%_test.%' OR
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
            if hits.is_empty() {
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

fn stem(token: &str) -> String {
    let mut token = token.to_string();
    if token.len() > 5 && token.ends_with("ies") {
        token.truncate(token.len() - 3);
        token.push('y');
    } else if token.len() > 5 && token.ends_with("ing") {
        token.truncate(token.len() - 3);
        let mut chars = token.chars().rev();
        if chars.next() == chars.next() {
            token.pop();
        }
    } else if token.len() > 4 && token.ends_with("ed") {
        token.truncate(token.len() - 2);
    } else if token.len() > 3 && token.ends_with('s') && !token.ends_with("ss") {
        token.truncate(token.len() - 1);
    }
    match token.as_str() {
        "sent" => "send".into(),
        "built" => "build".into(),
        "made" => "make".into(),
        _ => token,
    }
}

fn split_lexical(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut piece = String::new();
    let mut whole = String::new();
    let flush_piece = |piece: &mut String, tokens: &mut Vec<String>| {
        if !piece.is_empty() {
            tokens.push(std::mem::take(piece));
        }
    };
    for (i, ch) in chars.iter().enumerate() {
        if ch.is_alphanumeric() {
            let boundary = ch.is_uppercase()
                && !piece.is_empty()
                && (chars[i - 1].is_lowercase()
                    || chars[i - 1].is_numeric()
                    || (chars[i - 1].is_uppercase()
                        && chars.get(i + 1).is_some_and(|next| next.is_lowercase())));
            if boundary {
                flush_piece(&mut piece, &mut tokens);
            }
            piece.extend(ch.to_lowercase());
            whole.extend(ch.to_lowercase());
        } else {
            flush_piece(&mut piece, &mut tokens);
            if !whole.is_empty() {
                tokens.push(std::mem::take(&mut whole));
            }
        }
    }
    flush_piece(&mut piece, &mut tokens);
    if !whole.is_empty() {
        tokens.push(whole);
    }
    tokens.dedup();
    tokens
}

fn lexical_tokens(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = split_lexical(text)
        .iter()
        .map(|token| stem(token))
        .collect();
    tokens.retain(|token| token.chars().any(|c| c.is_alphabetic()) && token.len() > 1);
    tokens.dedup();
    tokens
}

fn token_match(query: &str, candidate: &str) -> f64 {
    if query == candidate {
        1.0
    } else if query.len().min(candidate.len()) >= 4
        && query.len().abs_diff(candidate.len()) <= 2
        && (query.starts_with(candidate) || candidate.starts_with(query))
    {
        0.85
    } else {
        0.0
    }
}

fn ask_path_penalty(path: &str) -> f64 {
    let flat = path.to_lowercase().replace('\\', "/");
    let name = flat.rsplit('/').next().unwrap_or_default();
    let lower = format!("/{flat}/");
    let directory_test = [
        "/test/",
        "/tests/",
        "/testing/",
        "/__tests__/",
        "/testdata/",
        "/fixture/",
        "/fixtures/",
        "/example/",
        "/examples/",
        "/sample/",
        "/samples/",
        "/bench/",
        "/benches/",
        "/benchmark/",
        "/benchmarks/",
        "/__benchmarks__/",
        "/docs/",
    ]
    .iter()
    .any(|part| lower.contains(part));
    // Non-component file name conventions such as x_test.go, x.test.ts and test_x.py.
    let file_test = name.starts_with("test_")
        || name.contains("_test.")
        || name.contains(".test.")
        || name.contains(".spec.")
        || name.contains("testutil");
    if directory_test || file_test {
        0.12
    } else {
        1.0
    }
}

struct AskCandidate {
    name: String,
    kind: String,
    path: String,
    language: String,
    start_line: i64,
    end_line: i64,
    // Lowercase alphanumeric name, for exact whole-identifier matches.
    whole: String,
    depth: usize,
    penalty: f64,
    tokens: Vec<(String, f64)>,
}

struct AskIndex {
    indexed: i64,
    candidates: Vec<AskCandidate>,
}

// Tokenizing every definition costs seconds of CPU work in large checkouts,
// while the result only changes when the checkout is re-indexed. The server is
// single-threaded between requests, so keep one parsed copy per root in a
// thread local and rebuild it whenever the index timestamp moves.
struct AskCache {
    entries: HashMap<String, AskIndex>,
    total: usize,
}

thread_local! {
    static ASK_CACHE: std::cell::RefCell<AskCache> = std::cell::RefCell::new(AskCache {
        entries: HashMap::new(),
        total: 0,
    });
}

fn build_ask_index(db: &Connection, root: &str, indexed: i64) -> Result<AskIndex> {
    let mut stmt = db.prepare(
        "SELECT name,kind,path,start,end,qualified,parent,language FROM definitions WHERE root=?",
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
        ))
    })?;
    let mut rows_vec = Vec::new();
    for row in rows {
        rows_vec.push(row?);
    }
    use rayon::prelude::*;
    let candidates = rows_vec
        .into_par_iter()
        .map_init(
            HashMap::<String, Vec<String>>::new,
            |path_tokens, (name, kind, path, start_line, end_line, qualified, parent, language)| {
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
                let whole: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
                AskCandidate {
                    depth: path.matches('/').count(),
                    penalty: ask_path_penalty(&path),
                    whole: stem(&whole.to_lowercase()),
                    tokens: weighted.into_iter().collect(),
                    name,
                    kind,
                    path,
                    language,
                    start_line,
                    end_line,
                }
            },
        )
        .collect();
    Ok(AskIndex {
        indexed,
        candidates,
    })
}

fn ask_results(
    db: &Connection,
    root: &str,
    question: &str,
    lang: &[String],
    kind: &[String],
    limit: u32,
    indexed: i64,
) -> Result<Value> {
    const STOPWORDS: &[&str] = &[
        "a", "across", "an", "and", "are", "as", "at", "base", "based", "by", "can", "class",
        "code", "codebase", "do", "does", "file", "files", "find", "for", "from", "function",
        "how", "in", "into", "is", "it", "method", "of", "on", "or", "re", "show", "the", "their",
        "there", "to", "what", "when", "where", "which", "who", "why", "with", "without", "during",
    ];
    let filter_terms = |tokens: Vec<String>| {
        tokens.into_iter().fold(Vec::new(), |mut terms, token| {
            let stemmed = stem(&token);
            if !terms.contains(&stemmed) {
                terms.push(stemmed);
            }
            terms
        })
    };
    let raw_tokens = split_lexical(question);
    let unstopped = filter_terms(
        raw_tokens
            .iter()
            .filter(|token| !STOPWORDS.contains(&token.as_str()))
            .cloned()
            .collect(),
    );
    let mut terms = if unstopped.is_empty() {
        filter_terms(raw_tokens)
    } else {
        unstopped
    };
    // One- and two-letter fragments are acronym-splitting noise (URLs -> ur, ls)
    // whose rarity gives them outsized weight; keep them only when the question
    // has nothing else to say.
    if terms.iter().any(|term| term.len() >= 3) {
        terms.retain(|term| term.len() >= 3);
    }
    terms.truncate(12);
    ensure!(!terms.is_empty(), "Question has no searchable words");

    let stale = ASK_CACHE.with(|cache| {
        cache
            .borrow()
            .entries
            .get(root)
            .is_none_or(|index| index.indexed != indexed)
    });
    if stale {
        let index = build_ask_index(db, root, indexed)?;
        ASK_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            // Bound memory by dropping every parsed copy well past the scale of
            // a few large monorepos; they are rebuilt on demand.
            if cache.total + index.candidates.len() > 250_000 {
                cache.entries.clear();
                cache.total = 0;
            }
            cache.total += index.candidates.len();
            cache.entries.insert(root.to_owned(), index);
        });
    }

    let debug = std::env::var_os("CODEBOT_ASK_DEBUG").is_some();
    use rayon::prelude::*;
    ASK_CACHE.with(|cache| {
        let cache = cache.borrow();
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
        let maximum_coverage: f64 = inverse_frequency.iter().sum();

        let mut ranked: Vec<(f64, &AskCandidate, Value)> = Vec::new();
        for (candidate, best) in matches {
            let mut score = 0.0;
            let mut coverage = 0.0;
            let mut matched = json!({});
            for (index, best) in best.iter().enumerate() {
                let idf = inverse_frequency[index];
                score += best * idf;
                if *best > 0.0 {
                    // Breadth credit scales with match strength: a weak path-token
                    // hit is not evidence the question is about this definition.
                    coverage += idf * (best / 8.0).min(1.0);
                    matched[terms[index].clone()] = json!((best * 100.0).round() / 100.0);
                }
            }
            let coverage = coverage / maximum_coverage;
            let precision = match candidate.kind.as_str() {
                "class" | "function" | "method" | "interface" | "struct" | "enum" | "trait" => 1.1,
                // Documentation headings and markup are weak evidence for code questions.
                "heading" | "selector" | "keyframes" => 0.4,
                _ => 0.8,
            };
            score *= (0.35 + coverage) * precision * candidate.penalty;
            ranked.push((score, candidate, matched));
        }
        ranked.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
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
                entry.1.name.as_str(),
                entry.1.kind.as_str(),
                entry.1.path.as_str(),
            )) {
                deduped.push(entry);
            }
        }
        let truncated = deduped.len() > limit as usize;
        deduped.truncate(limit as usize);
        let results: Vec<Value> = deduped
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
        let mut reply = json!({"results":results,"truncated":truncated,"terms":terms});
        if debug {
            let idf: serde_json::Map<String, Value> = terms
                .iter()
                .cloned()
                .zip(inverse_frequency.iter().copied())
                .map(|(term, value)| (term, json!(value)))
                .collect();
            reply["idf"] = json!(idf);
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
