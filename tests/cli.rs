use serde_json::Value;
use std::{fs, path::Path, process::Command};

struct Sandbox(tempfile::TempDir);

impl Sandbox {
    fn run(&self, dir: &Path, args: &[&str], success: bool) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_codebot"))
            .current_dir(dir)
            .env("HOME", self.0.path())
            .env("USERPROFILE", self.0.path())
            .env_remove("XDG_RUNTIME_DIR")
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_STATE_HOME")
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        let log = fs::read_to_string(self.0.path().join(".local/state/codebot/server.log"));
        assert_eq!(
            out.status.success(),
            success,
            "{args:?}: {out:?}\nserver log: {log:?}"
        );
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(value["ok"], success);
        value[if success { "data" } else { "error" }].clone()
    }
}

fn git(dir: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Tester",
            "-c",
            "user.email=test@example.org",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            // Git for Windows would check out CRLF, giving linked copies other hashes.
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    out.stdout
}

#[test]
fn worktrees_share_parse_results_but_keep_separate_files() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let root = s.0.path().join("main repo");
    fs::create_dir(&root).unwrap();
    git(&root, &["init"]);
    fs::write(root.join("api.rs"), "fn old() {}\nstruct Thing;").unwrap();
    fs::write(root.join(".gitignore"), "ignored.rs\n").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "init"]);
    git(&root, &["worktree", "add", "--detach", "../linked"]);
    let linked = s.0.path().join("linked");
    fs::write(root.join("ignored.rs"), "fn hidden(){}").unwrap();
    let before = git(&root, &["status", "--porcelain", "--untracked-files=all"]);
    let run = |args: &[&str]| s.run(&root, args, true);
    run(&["start"]);
    assert_eq!(
        s.run(&root, &["info"], false)["code"],
        "PROJECT_NOT_REGISTERED"
    );
    assert_eq!(run(&["add", "."]).as_array().unwrap().len(), 2);
    assert_eq!(
        s.run(&root, &["search", "old"], false)["code"],
        "INDEX_MISSING"
    );
    assert_eq!(run(&["index"])["parsed"], 1);
    assert_eq!(run(&["index"])["cache_hits"], 1);
    assert_eq!(s.run(&linked, &["index"], true)["cache_hits"], 1);
    fs::write(linked.join("api.rs"), "fn new_one() {}\nfn new_two() {}").unwrap();
    s.run(&linked, &["index"], true);
    assert_eq!(
        s.run(&linked, &["search", "new", "--limit", "1"], true)["truncated"],
        true
    );
    assert_eq!(
        s.run(&linked, &["search", "old"], true)["results"],
        serde_json::json!([])
    );
    run(&["stop"]);
    run(&["start"]);
    assert_eq!(run(&["search", "old"])["results"][0]["start_line"], 1);
    assert_eq!(
        before,
        git(&root, &["status", "--porcelain", "--untracked-files=all"])
    );
    fs::remove_file(linked.join("api.rs")).unwrap();
    assert_eq!(s.run(&linked, &["index"], true)["files"], 0);
    run(&["remove"]);
    assert_eq!(run(&["status"])["worktrees"], 0);
    run(&["stop"]);
}

#[test]
fn all_modes_share_one_server() {
    let sandbox = Sandbox(tempfile::tempdir().unwrap());
    let repo = sandbox.0.path().join("all");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    for line in include_str!("../fixtures/languages.tsv").lines() {
        let (file, source) = line.split_once('\t').unwrap();
        fs::write(
            repo.join(file),
            source.replace("\\n", "\n").replace("\\t", "\t"),
        )
        .unwrap();
    }
    let run = |args: &[&str]| sandbox.run(&repo, args, true);
    let modes = run(&["languages"]);
    let total = modes.as_array().unwrap().len();
    run(&["start"]);
    run(&["add"]);
    let now = std::time::Instant::now();
    let cold = run(&["index"]);
    let cold_time = now.elapsed();
    let now = std::time::Instant::now();
    let warm = run(&["index"]);
    let warm_time = now.elapsed();
    // Erlang module atoms start with a lowercase letter.
    let hits = run(&["search", "idget", "--limit", "200"]);
    run(&["stop"]);
    eprintln!("{total} fixtures: cold {cold_time:?}, cached {warm_time:?}");
    assert_eq!(cold["parsed"], total);
    assert_eq!(warm["cache_hits"], total);
    for mode in modes.as_array().unwrap() {
        let id = mode["id"].as_str().unwrap();
        assert_eq!(warm["languages"][id]["files"], 1, "{id}");
        assert!(
            hits["results"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["language"] == id),
            "{id}"
        );
    }
}

#[test]
fn mixed_index_filters_and_cache_isolation() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("mixed");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    for name in ["app.ts", "app.js", "copy.js"] {
        fs::write(repo.join(name), "class Demo { run() {} }").unwrap();
    }
    fs::write(
        repo.join("cli"),
        "#!/usr/bin/env -S python3 -u\ndef run(): pass\n",
    )
    .unwrap();
    fs::write(repo.join("main.py"), [0xff, 0xff]).unwrap();
    fs::write(repo.join("broken.rs"), "fn valid() {}\nfn incomplete(").unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    let first = run(&["index"]);
    assert_eq!(first["parsed"], 4);
    assert_eq!(first["cache_hits"], 1);
    assert_eq!(first["skipped"], 1);
    assert_eq!(first["languages"]["javascript"]["symbols"], 4);
    assert_eq!(
        run(&[
            "search",
            "Demo.run",
            "--kind",
            "method",
            "--lang",
            "typescript"
        ])["results"][0]["path"],
        "app.ts"
    );
    assert_eq!(
        run(&["search", "run", "--kind", "function"])["results"][0]["language"],
        "python"
    );
    assert_eq!(run(&["search", "valid"])["results"][0]["language"], "rust");
    fs::remove_file(repo.join("app.ts")).unwrap();
    fs::rename(repo.join("copy.js"), repo.join("moved.js")).unwrap();
    let next = run(&["index", "--lang", "javascript,typescript"]);
    assert_eq!(next["cache_hits"], 2);
    assert_eq!(
        run(&["search", "Demo.run"])["results"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(run(&["info"])["languages"]["python"]["files"], 1);
    s.run(&repo, &["index", "--lang", "pytHon"], false);
    assert_eq!(run(&["index"])["cache_hits"], 4);
    run(&["stop"]);
}

#[test]
fn migrates_rust_only_index() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("legacy");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    let dir = s.0.path().join(".local/share/codebot");
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(&dir).unwrap();
    // Git resolves symlinks such as /var on macOS and prints forward slashes.
    let root = String::from_utf8(git(&repo, &["rev-parse", "--show-toplevel"])).unwrap();
    let db = rusqlite::Connection::open(dir.join("graph.sqlite")).unwrap();
    db.execute_batch(
        "PRAGMA user_version=1;
      CREATE TABLE files(root TEXT,path TEXT,hash TEXT,PRIMARY KEY(root,path));
      CREATE TABLE symbols(hash TEXT,name TEXT,kind TEXT,start INTEGER,end INTEGER);
      INSERT INTO symbols VALUES('legacy','before','function',1,2);",
    )
    .unwrap();
    db.execute(
        "INSERT INTO files VALUES(?,'lib.rs','legacy')",
        [root.trim_end()],
    )
    .unwrap();
    drop(db);
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    assert_eq!(run(&["info"])["languages"]["rust"]["symbols"], 1);
    run(&["index"]);
    assert_eq!(run(&["info"])["languages"], serde_json::json!({}));
    run(&["stop"]);
}

#[test]
fn skill_preserves_edits() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    s.run(
        &repo,
        &["skill", "install", "--dir", ".agents/skills"],
        false,
    );
    assert!(!repo.join(".agents").exists());
    let run = |action: &str, ok| s.run(s.0.path(), &["skill", action], ok);
    let installed = run("install", true);
    assert_eq!(run("status", true)["state"], "current");
    let file = installed["path"].as_str().unwrap();
    fs::write(file, "custom").unwrap();
    run("update", false);
    run("uninstall", false);
    assert_eq!(fs::read_to_string(file).unwrap(), "custom");
}

#[test]
fn documented_commands_parse() {
    for fragment in include_str!("../skills/codebot/SKILL.md")
        .split('`')
        .skip(1)
        .step_by(2)
    {
        if let Some(args) = fragment.strip_prefix("codebot ") {
            let out = Command::new(env!("CARGO_BIN_EXE_codebot"))
                .args(args.split_whitespace())
                .arg("--help")
                .output()
                .unwrap();
            assert!(out.status.success(), "{fragment}");
        }
    }
}

#[test]
fn visualize_imports_are_resolved_in_each_worktree() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::process::Stdio;
    let s = Sandbox(tempfile::tempdir().unwrap());
    let root = s.0.path().join("primary");
    fs::create_dir_all(root.join("lib")).unwrap();
    git(&root, &["init"]);
    fs::write(
        root.join("tsconfig.json"),
        r#"{"compilerOptions":{"paths":{"@app/*":["lib/*"]}}}"#,
    )
    .unwrap();
    fs::write(root.join("lib/a.ts"), "export { main } from '../main';").unwrap();
    fs::write(
        root.join("main.ts"),
        "import '@app/a'; import './lib/a'; import 'external'; export function main() {}",
    )
    .unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "test"]);
    git(&root, &["worktree", "add", "--detach", "../linked"]);
    let linked = s.0.path().join("linked");
    fs::write(linked.join("main.ts"), "export function main() {}").unwrap();
    s.run(&root, &["start"], true);
    s.run(&root, &["add"], true);
    assert_eq!(
        s.run(&root, &["visualize", "--no-open"], false)["code"],
        "INDEX_MISSING"
    );
    s.run(&root, &["index"], true);
    assert_eq!(s.run(&linked, &["index"], true)["cache_hits"], 2);
    let snapshot = |dir: &Path| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_codebot"))
            .current_dir(dir)
            .env("HOME", s.0.path())
            .env("USERPROFILE", s.0.path())
            .env_remove("XDG_RUNTIME_DIR")
            .args(["visualize", "--no-open", "--json"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        let address = reply["data"]["url"]
            .as_str()
            .unwrap()
            .trim_start_matches("http://")
            .trim_end_matches('/');
        let get = |host: &str| {
            let mut stream = TcpStream::connect(address).unwrap();
            write!(stream, "GET /graph.json HTTP/1.0\r\nHost: {host}\r\n\r\n").unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            response
        };
        let invalid = get("invalid.test");
        let valid = get(address);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(invalid.contains("404"));
        assert!(!valid.contains(dir.to_str().unwrap()));
        serde_json::from_str::<Value>(valid.split_once("\r\n\r\n").unwrap().1).unwrap()
    };
    assert_eq!(
        snapshot(&root)["edges"],
        serde_json::json!([[0, 1], [1, 0]])
    );
    assert_eq!(snapshot(&linked)["edges"], serde_json::json!([[0, 1]]));
    fs::write(linked.join("main.ts"), "import '@app/a'").unwrap();
    s.run(&linked, &["index"], true);
    assert_eq!(
        snapshot(&linked)["edges"],
        serde_json::json!([[0, 1], [1, 0]])
    );
    s.run(&root, &["stop"], true);
}
