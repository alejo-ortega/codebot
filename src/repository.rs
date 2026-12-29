use super::*;
use anyhow::{Context, bail};
use rusqlite::Connection;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, IsTerminal, Write},
    path::Path,
    process::Command as Git,
};

pub fn identity(dir: &Path) -> Result<(String, String)> {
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
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(e).context("GIT_ERROR: cannot inspect .git");
            }
            Err(_) if !current.pop() => bail!("GIT_ERROR: not inside a Git worktree"),
            Err(_) => (),
        }
    };
    let common = match fs::read_to_string(gitdir.join("commondir")) {
        Ok(path) => gitdir.join(path.trim()).canonicalize()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => gitdir,
        Err(e) => return Err(e).context("GIT_ERROR: cannot read commondir"),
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
        "GIT_ERROR: git {} in {} failed: {}",
        args[0],
        dir.display(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    String::from_utf8(output.stdout).context("GIT_ERROR: non-UTF-8 path in Git output")
}

pub fn paths(db: &Connection, project: Option<&str>) -> Result<Value> {
    let mut stmt=db.prepare("SELECT project,root,indexed FROM trees WHERE ?1 IS NULL OR project=?1 ORDER BY project,root")?;
    let rows = stmt.query_map([project], |r| {
        let project: String = r.get(0)?;
        let root: String = r.get(1)?;
        let indexed_at: Option<i64> = r.get(2)?;
        Ok(json!({"project":project,"root":root,"indexed_at":indexed_at}))
    })?;
    Ok(Value::Array(rows.collect::<rusqlite::Result<_>>()?))
}

// List rows are sorted by Git common directory, then checkout path.
pub fn groups(rows: &[Value]) -> impl Iterator<Item = (&str, Vec<&Value>)> {
    rows.chunk_by(|a, b| a["project"] == b["project"])
        .map(|group| {
            let project = group[0]["project"].as_str().unwrap();
            let label = project.strip_suffix("/.git").unwrap_or(project);
            let mut trees = group.iter().collect::<Vec<_>>();
            trees.sort_by_key(|row| row["root"] != label);
            (label, trees)
        })
}

struct Project {
    id: String,
    roots: BTreeSet<String>,
}

fn project(id: &str, root: &str) -> Result<Project> {
    let listing = git(Path::new(root), &["worktree", "list", "--porcelain", "-z"])?;
    let mut roots = BTreeSet::new();
    for entry in listing.split("\0\0").filter(|e| !e.is_empty()) {
        if entry
            .split('\0')
            .any(|f| f == "bare" || f.starts_with("prunable"))
        {
            continue;
        }
        let path = entry
            .split('\0')
            .next()
            .and_then(|p| p.strip_prefix("worktree "))
            .context("GIT_ERROR: malformed worktree listing")?;
        if !Path::new(path).try_exists()? {
            continue;
        }
        let (owner, canonical) = identity(Path::new(path))?;
        ensure!(
            owner == id,
            "GIT_ERROR: conflicting repository at {path}. Check git worktree list"
        );
        roots.insert(canonical);
    }
    ensure!(
        roots.contains(root),
        "WORKTREE_UNKNOWN: {root} missing from git worktree list. Check git worktree repair"
    );
    Ok(Project {
        id: id.into(),
        roots,
    })
}

/// Refresh registrations that can still be reached. Keep offline projects
/// visible, and collect every listing before committing any mutations.
pub fn list(db: &mut Connection) -> Result<Value> {
    let mut registered: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    {
        let mut stmt = db.prepare("SELECT project,root FROM trees")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            registered
                .entry(row.get(0)?)
                .or_default()
                .insert(row.get(1)?);
        }
    }
    let mut updates = Vec::new();
    for (id, roots) in registered {
        for root in &roots {
            if !Path::new(root).join(".git").try_exists()? {
                continue;
            }
            let (owner, canonical) = identity(Path::new(root))?;
            if id != owner || &canonical != root {
                continue;
            }
            let current = project(&id, root)?;
            if current.roots != roots {
                updates.push(current);
            }
            break;
        }
    }
    if !updates.is_empty() {
        apply(db, updates)?;
    }
    paths(db, None)
}

fn apply(db: &mut Connection, projects: Vec<Project>) -> Result<Value> {
    let tx = db.transaction()?;
    let mut removed = 0;
    let mut result = Vec::new();
    for Project { id, roots } in projects {
        tx.execute("INSERT OR IGNORE INTO projects VALUES(?)", [&id])?;
        for old in paths(&tx, Some(&id))?.as_array().unwrap() {
            let root = old["root"].as_str().unwrap();
            if !roots.contains(root) {
                removed += tx.execute("DELETE FROM trees WHERE root=?", [root])?;
            }
        }
        for root in roots {
            removed += tx.execute(
                "DELETE FROM trees WHERE root=? AND project<>?",
                [&root, &id],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO trees(root,project) VALUES(?,?)",
                [&root, &id],
            )?;
        }
        if let Value::Array(rows) = paths(&tx, Some(&id))? {
            result.extend(rows)
        }
    }
    if removed > 0 {
        tx.execute("DELETE FROM objects WHERE NOT EXISTS (SELECT 1 FROM files WHERE files.object=objects.id)",[])?;
    }
    tx.commit()?;
    if removed > 0 {
        graph::clear_cache();
    }
    Ok(Value::Array(result))
}

pub fn sync(db: &mut Connection, id: &str, root: &str) -> Result<Value> {
    apply(db, vec![project(id, root)?])
}

pub fn register(
    db: &mut Connection,
    dir: &Path,
    discover: bool,
    all: bool,
    select: Vec<String>,
) -> Result<Value> {
    let dir = dir
        .canonicalize()
        .with_context(|| format!("GIT_ERROR: cannot open {}", dir.display()))?;
    if !discover && !all && select.is_empty() && inside(&dir)? {
        let (id, root) = identity(&dir)?;
        return sync(db, &id, &root);
    }
    let mut children = BTreeMap::new();
    for entry in fs::read_dir(&dir).context("GIT_ERROR: cannot list directory")? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() || !entry.path().join(".git").try_exists()? {
            continue;
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("GIT_ERROR: non-UTF-8 repository name"))?;
        // An unrelated, broken checkout must not block explicit selection.
        if !select.is_empty() && !select.contains(&name) {
            continue;
        }
        let (id, root) = identity(&entry.path())
            .with_context(|| format!("GIT_ERROR: cannot identify {name}"))?;
        children.insert(name, (id, root));
    }
    let mut seen = BTreeSet::new();
    let mut selected = Vec::new();
    let mut candidates = Vec::new();
    for name in &select {
        ensure!(
            children.contains_key(name),
            "INVALID_ARGUMENT: unknown child {name}. Use add --discover"
        );
    }
    for (name, (id, root)) in children {
        if !seen.insert(id.clone()) {
            continue;
        }
        let p = project(&id, &root)?;
        if discover {
            let registered = db
                .prepare("SELECT 1 FROM projects WHERE id=?")?
                .exists([&id])?;
            candidates.push(
                json!({"name":name,"root":root,"registered":registered,"worktrees":p.roots.len()}),
            );
        } else {
            selected.push(p);
        }
    }
    if discover {
        return Ok(Value::Array(candidates));
    }
    ensure!(
        !selected.is_empty(),
        "GIT_ERROR: no Git repositories directly under {}",
        dir.display()
    );
    ensure!(
        all || !select.is_empty(),
        "SELECTION_REQUIRED: use add --discover, then --select NAME or --all"
    );
    apply(db, selected)
}

fn inside(path: &Path) -> Result<bool> {
    for parent in path.ancestors() {
        if parent.join(".git").try_exists()? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn selection(input: &str, n: usize) -> Result<Vec<usize>> {
    let input = input.trim();
    if input == "all" {
        return Ok((0..n).collect());
    }
    if matches!(input, "" | "q") {
        return Ok(vec![]);
    }
    let mut chosen = BTreeSet::new();
    for part in input.split(',') {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        let a = a.trim().parse::<usize>()?;
        let b = b.trim().parse::<usize>()?;
        ensure!(a > 0 && a <= b && b <= n, "invalid range");
        chosen.extend(a - 1..b);
    }
    Ok(chosen.into_iter().collect())
}

pub fn add(cmd: Command, json: bool) -> Result<Value> {
    let Command::Add {
        ref path,
        discover: false,
        all: false,
        ref select,
    } = cmd
    else {
        return server::request(cmd);
    };
    if json
        || !select.is_empty()
        || !io::stdin().is_terminal()
        || !io::stderr().is_terminal()
        || !io::stdout().is_terminal()
        || inside(&path.canonicalize()?)?
    {
        return server::request(cmd);
    }
    let reply = server::request(Command::Add {
        path: path.clone(),
        discover: true,
        all: false,
        select: vec![],
    })?;
    let Some(rows) = reply["data"].as_array() else {
        return Ok(reply);
    };
    ensure!(
        !rows.is_empty(),
        "GIT_ERROR: no Git repositories directly under {}",
        path.display()
    );
    eprintln!(
        "Repositories in {}\n",
        output::safe(&path.display().to_string())
    );
    for (i, row) in rows.iter().enumerate() {
        eprintln!(
            "{:>3}  {}  ({}){}",
            i + 1,
            output::safe(row["name"].as_str().unwrap()),
            output::count(&row["worktrees"], "worktree"),
            if row["registered"] == true {
                "  registered"
            } else {
                ""
            }
        );
    }
    loop {
        eprint!("Select repositories (1,3 or 1-3, all, q to cancel): ");
        io::stderr().flush()?;
        let mut input = String::new();
        io::stdin().read_line(&mut input)?;
        match selection(&input, rows.len()) {
            Ok(indices) if indices.is_empty() => return Ok(response(Ok(json!("Cancelled")))),
            Ok(indices) => {
                return server::request(Command::Add {
                    path: path.clone(),
                    discover: false,
                    all: false,
                    select: indices
                        .iter()
                        .map(|&i| rows[i]["name"].as_str().unwrap().to_owned())
                        .collect(),
                });
            }
            Err(_) => eprintln!("Choose numbers between 1 and {}.", rows.len()),
        }
    }
}

#[test]
fn selection_ranges() {
    assert_eq!(selection("3,1-2,1", 3).unwrap(), vec![0, 1, 2]);
    for input in ["0", "2-1", "1-4", "x"] {
        assert!(selection(input, 3).is_err())
    }
    assert!(selection("q", 3).unwrap().is_empty());
}
