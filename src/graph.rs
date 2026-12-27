use super::*;
use anyhow::{Context, bail};
use rusqlite::{Connection, OptionalExtension, params};
use std::{fs, path::Path, process::Command as Git};

pub fn open(path: PathBuf) -> Result<Connection> {
    let db = Connection::open(path)?;
    ensure!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))? <= 1,
        "Database requires newer codebot"
    );
    db.execute_batch(include_str!("schema.sql"))?;
    Ok(db)
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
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
    let project = git(
        &dir,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    let project = project.trim_end_matches('\n');
    let root = git(&dir, &["rev-parse", "--show-toplevel"])?;
    let root = root.trim_end_matches('\n');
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
            tx.execute("DELETE FROM objects WHERE NOT EXISTS (SELECT 1 FROM files WHERE files.hash=objects.hash)",[])?;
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
        Command::Info => Ok(json!({"project":project,"root":root,"indexed_at":indexed})),
        Command::Index => index(db, root),
        Command::Search { symbol, limit } => {
            ensure!(indexed.is_some(), "INDEX_MISSING: run codebot index");
            ensure!((1..=200).contains(&limit), "Invalid limit");
            let mut stmt = db.prepare(
                "SELECT name,kind,path,start,end FROM files JOIN symbols USING(hash)
                WHERE root=?1 AND instr(name,?2)>0 ORDER BY name=?2 DESC,name,path,start LIMIT ?3",
            )?;
            let mut hits=stmt.query_map(params![root,symbol,limit+1],|r|Ok(json!({
                "name":r.get::<_,String>(0)?,"kind":r.get::<_,String>(1)?,"path":r.get::<_,String>(2)?,
                "start_line":r.get::<_,u32>(3)?,"end_line":r.get::<_,u32>(4)?
            })))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let truncated = hits.len() > limit as usize;
            hits.truncate(limit as usize);
            Ok(json!({"results":hits,"truncated":truncated,"indexed_at":indexed}))
        }
        _ => bail!("Invalid server command"),
    }
}

fn index(db: &mut Connection, root: &str) -> Result<Value> {
    let base = Path::new(root);
    let listing = git(
        base,
        &[
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "--deduplicate",
            "-z",
            "--",
            "*.rs",
        ],
    )?;
    let mut parser = tree_sitter::Parser::new();
    parser.set_language(&tree_sitter_rust::LANGUAGE.into())?;
    let tx = db.transaction()?;
    tx.execute("DELETE FROM files WHERE root=?", [root])?;
    let (mut parsed, mut hits) = (0, 0);
    for path in listing.split_terminator('\0') {
        let file = base.join(path);
        if !file.try_exists()? || !file.is_file() || file.canonicalize()? != file {
            continue;
        }
        let bytes = fs::read(&file).with_context(|| file.display().to_string())?;
        let key = format!("rust-0.24.2-v1:{}", blake3::hash(&bytes));
        if tx.execute("INSERT OR IGNORE INTO objects VALUES(?)", [&key])? == 1 {
            let tree = parser.parse(&bytes, None).context("Rust parse failed")?;
            let mut cursor = tree.walk();
            let mut insert = tx.prepare_cached("INSERT INTO symbols VALUES(?,?,?,?,?)")?;
            'walk: loop {
                let node = cursor.node();
                if matches!(
                    node.kind(),
                    "function_item"
                        | "function_signature_item"
                        | "struct_item"
                        | "enum_item"
                        | "trait_item"
                        | "type_item"
                        | "mod_item"
                        | "const_item"
                        | "static_item"
                        | "union_item"
                        | "macro_definition"
                ) && let Some(name) = node.child_by_field_name("name")
                {
                    insert.execute(params![
                        key,
                        name.utf8_text(&bytes)?,
                        node.kind().trim_end_matches("_item"),
                        node.start_position().row + 1,
                        node.end_position().row + 1
                    ])?;
                }
                if cursor.goto_first_child() {
                    continue;
                }
                while !cursor.goto_next_sibling() {
                    if !cursor.goto_parent() {
                        break 'walk;
                    }
                }
            }
            parsed += 1;
        } else {
            hits += 1;
        }
        tx.execute("INSERT INTO files VALUES(?,?,?)", params![root, path, key])?;
    }
    tx.execute("UPDATE trees SET indexed=unixepoch() WHERE root=?", [root])?;
    tx.commit()?;
    Ok(json!({"files":parsed+hits,"parsed":parsed,"cache_hits":hits}))
}
