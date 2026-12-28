use super::*;
use crate::indexer;
use anyhow::{Context, bail};
use rusqlite::{Connection, OptionalExtension, params};
use std::{path::Path, process::Command as Git};

pub fn open(path: PathBuf) -> Result<Connection> {
    let mut db = Connection::open(path)?;
    db.execute_batch("PRAGMA foreign_keys=ON")?;
    let tx = db.transaction()?;
    let version = tx.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))?;
    ensure!(version <= 2, "Database requires newer codebot");
    if version == 1 {
        tx.execute_batch(
            "ALTER TABLE files ADD COLUMN language TEXT NOT NULL DEFAULT 'rust';
            ALTER TABLE files ADD COLUMN component TEXT;
            ALTER TABLE files ADD COLUMN lines INTEGER;
            ALTER TABLE symbols ADD COLUMN parent TEXT;",
        )?;
    }
    tx.execute_batch(include_str!("schema.sql"))?;
    tx.commit()?;
    Ok(db)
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
        Command::Visualize { .. } => crate::visualize::snapshot(
            db,
            root,
            indexed.context("INDEX_MISSING: run codebot index")?,
        ),
        Command::Info => Ok(
            json!({"project":project,"root":root,"indexed_at":indexed,"languages":indexer::stats(db,root)?}),
        ),
        Command::Index { lang } => indexer::index(db, root, &lang),
        Command::Search {
            symbol,
            limit,
            lang,
            kind,
        } => {
            languages::validate(&lang)?;
            ensure!(indexed.is_some(), "INDEX_MISSING: run codebot index");
            ensure!((1..=200).contains(&limit), "Invalid limit");
            let mut stmt = db.prepare(
                "SELECT name,kind,path,start,end,language,parent,qualified FROM definitions
                WHERE root=?1 AND instr(qualified,?2)>0
                AND (?4='[]' OR language IN (SELECT value FROM json_each(?4)))
                AND (?5='[]' OR kind IN (SELECT value FROM json_each(?5)))
                ORDER BY qualified=?2 DESC,name=?2 DESC,name,path,start LIMIT ?3",
            )?;
            let mut hits=stmt.query_map(params![root,symbol,limit+1,serde_json::to_string(&lang)?,serde_json::to_string(&kind)?],|r|Ok(json!({
                "name":r.get::<_,String>(0)?,"kind":r.get::<_,String>(1)?,"path":r.get::<_,String>(2)?,
                "start_line":r.get::<_,u32>(3)?,"end_line":r.get::<_,u32>(4)?,
                "language":r.get::<_,String>(5)?,"parent":r.get::<_,Option<String>>(6)?,"qualified_name":r.get::<_,String>(7)?
            })))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let truncated = hits.len() > limit as usize;
            hits.truncate(limit as usize);
            Ok(json!({"results":hits,"truncated":truncated,"indexed_at":indexed}))
        }
        _ => bail!("Invalid server command"),
    }
}
