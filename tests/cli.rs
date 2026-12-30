use serde_json::Value;
use std::{fs, path::Path, process::Command};

struct Sandbox(tempfile::TempDir);

impl Sandbox {
    fn raw(&self, dir: &Path, args: &[&str], json: bool) -> std::process::Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_codebot"));
        command
            .current_dir(dir)
            .env("HOME", self.0.path())
            .env("USERPROFILE", self.0.path())
            .env("XDG_RUNTIME_DIR", self.0.path().join(".cache"))
            .env("XDG_DATA_HOME", self.0.path().join(".local/share"))
            .env("XDG_STATE_HOME", self.0.path().join(".local/state"))
            .args(args);
        if json {
            command.arg("--json");
        }
        command.output().unwrap()
    }

    fn run(&self, dir: &Path, args: &[&str], success: bool) -> Value {
        let out = self.raw(dir, args, true);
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

fn assert_imported_implementation_wins(
    root_name: &str,
    files: &[(&str, &str)],
    question: &str,
    implementation: &str,
    decoy: &str,
) {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join(root_name);
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init"]);
    for (path, source) in files {
        let path = repo.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", question, "--limit", "6"]);
    let results = hits["results"].as_array().unwrap();
    assert_eq!(results[0]["path"], implementation, "{results:?}");
    let implementation_rank = results
        .iter()
        .position(|hit| hit["path"] == implementation)
        .unwrap();
    let decoy_rank = results.iter().position(|hit| hit["path"] == decoy).unwrap();
    assert!(implementation_rank < decoy_rank, "{results:?}");
    run(&["stop"]);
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
        s.run(&root, &["search", "old", "--no-refresh"], false)["code"],
        "INDEX_MISSING"
    );
    assert_eq!(run(&["index"])["parsed"], 1);
    // An unchanged refresh neither re-reads nor re-parses the file.
    assert_eq!(run(&["index"])["unchanged"], 1);
    // The linked worktree reads the file but reuses the shared parsed object.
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
    assert_eq!(warm["unchanged"], total);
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
    // moved.js reuses the content object of copy.js; app.js is not even read.
    assert_eq!(next["cache_hits"], 1);
    assert_eq!(next["unchanged"], 1);
    assert_eq!(next["removed"], 2);
    assert_eq!(
        run(&["search", "Demo.run"])["results"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(run(&["info"])["languages"]["python"]["files"], 1);
    s.run(&repo, &["index", "--lang", "pytHon"], false);
    let full = run(&["index"]);
    assert_eq!(full["unchanged"], 4);
    assert_eq!(full["cache_hits"], 0);
    run(&["stop"]);
}

#[test]
fn search_combines_exact_and_substring_matches() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("substrings");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("jobs.py"),
        "def run():\n    pass\n\ndef runner():\n    pass\n\ndef rerun():\n    pass\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["search", "run", "--limit", "5"]);
    let names: Vec<_> = hits["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.first(), Some(&"run"), "{names:?}");
    assert!(names.contains(&"runner"), "{names:?}");
    assert!(names.contains(&"rerun"), "{names:?}");
    assert_eq!(hits["truncated"], false);
    run(&["stop"]);
}

#[test]
fn exact_search_prefers_top_level_definitions_over_longer_methods() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("ordering");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(repo.join("api.py"), "def request():\n    pass\n").unwrap();
    let long_body = ["        pass"].repeat(30).join("\n");
    fs::write(
        repo.join("session.py"),
        format!("class Session:\n    def request(self):\n{long_body}\n"),
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["search", "request", "--limit", "2"]);
    assert_eq!(hits["results"][0]["path"], "api.py");
    assert_eq!(hits["results"][1]["path"], "session.py");
    run(&["stop"]);
}

#[test]
fn exact_search_does_not_treat_contest_as_a_test_file() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("gopaths");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(repo.join("contest.go"), "package main\nfunc Winner() {}\n").unwrap();
    fs::write(repo.join("league.go"), "package main\nfunc Winner() {}\n").unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    assert_eq!(
        run(&["search", "Winner", "--limit", "1"])["results"][0]["path"],
        "contest.go"
    );
    run(&["stop"]);
}

#[test]
fn nested_callables_are_indexed_without_local_constants() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("nestedjs");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("outer.js"),
        "function outer() {\n  const helper = () => 42;\n  const value = 1;\n  return helper() + value;\n}\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    assert_eq!(run(&["search", "helper"])["results"][0]["name"], "helper");
    assert_eq!(run(&["search", "value"])["results"], serde_json::json!([]));
    run(&["stop"]);
}

#[test]
fn ask_uses_indented_documentation_comments() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("comments");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("session.py"),
        "class Session:\n    # Rotate credentials before reuse.\n    def refresh(self):\n        pass\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "how are credentials rotated"]);
    assert_eq!(
        hits["results"][0]["name"],
        "refresh",
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    run(&["stop"]);
}

#[test]
fn ask_preserves_same_named_methods_in_different_classes() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("cachemethods");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("cache.py"),
        "class LocalCache:\n    def clear(self):\n        pass\n\nclass RemoteCache:\n    def clear(self):\n        pass\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "how are caches cleared", "--limit", "10"]);
    let clears: Vec<_> = hits["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|hit| hit["name"] == "clear")
        .collect();
    assert_eq!(clears.len(), 2, "{hits:?}");
    assert_ne!(clears[0]["start_line"], clears[1]["start_line"]);
    run(&["stop"]);
}

#[test]
fn partial_refresh_removes_definitions_when_script_language_changes() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("scriptchange");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    let script = repo.join("deploy");
    fs::write(&script, "#!/usr/bin/env python3\ndef setup():\n    pass\n").unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    assert_eq!(
        run(&["search", "setup", "--lang", "python"])["results"][0]["name"],
        "setup"
    );
    fs::write(&script, "#!/usr/bin/env bash\nsetup() { :; }\n").unwrap();
    let refresh = run(&["index", "--lang", "python"]);
    assert_eq!(refresh["removed"], 1);
    assert_eq!(
        run(&["search", "setup", "--lang", "python"])["results"],
        serde_json::json!([])
    );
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
fn ask_ranks_relevant_definitions_without_overmatching() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("askrepo");
    fs::create_dir_all(repo.join("db")).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("db/query.py"),
        "class QuerySet:\n    def filter(self):\n        pass\n\ndef get_queryset():\n    pass\n",
    )
    .unwrap();
    fs::write(
        repo.join("db/text.py"),
        "def repr_row():\n    pass\n\nclass Represented:\n    pass\n\ndef evaluate_expression():\n    pass\n\ndef eval_string():\n    pass\n",
    )
    .unwrap();
    fs::write(
        repo.join("db/test_query.py"),
        "def test_queryset_filtering():\n    pass\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    let missing = s.run(
        &repo,
        &["ask", "how are querysets constructed", "--no-refresh"],
        false,
    );
    assert_eq!(missing["code"], "INDEX_MISSING", "{missing:?}");
    run(&["index"]);

    // The class whose whole identifier is the term outranks partial matches.
    let hits = run(&["ask", "how are querysets constructed"]);
    let results = hits["results"].as_array().unwrap();
    assert_eq!(results[0]["name"], "QuerySet", "{results:?}");

    // Compact output: exactly these keys, no scoring internals. Container
    // results may include structural implementation pointers as additive
    // context.
    let mut keys: Vec<_> = results[0].as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        ["end_line", "kind", "name", "path", "related", "start_line"],
        "{keys:?}"
    );
    assert_eq!(results[0]["related"][0]["name"], "filter", "{results:?}");
    // Results carry source lines an agent can open directly.
    assert!(results[0]["start_line"].as_u64().unwrap() > 0);
    assert!(results[0]["end_line"].as_u64().unwrap() >= results[0]["start_line"].as_u64().unwrap());

    // repr must not match Represented; eval must not match evaluate.
    let hits = run(&["ask", "where is repr computed for rows"]);
    let names: Vec<_> = hits["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"repr_row"), "{names:?}");
    assert!(!names.contains(&"Represented"), "{names:?}");
    let hits = run(&["ask", "how are expressions evaluated"]);
    let names: Vec<_> = hits["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"evaluate_expression"), "{names:?}");
    assert!(!names.contains(&"eval_string"), "{names:?}");

    // Test files lose to the definition they exercise.
    let hits = run(&["ask", "how is queryset filtering implemented"]);
    let results = hits["results"].as_array().unwrap();
    assert!(
        !results[0]["path"].as_str().unwrap().contains("test_"),
        "{results:?}"
    );

    // Answers are deterministic across repeated queries.
    let first = run(&["ask", "how are querysets constructed"]);
    let second = run(&["ask", "how are querysets constructed"]);
    assert_eq!(
        serde_json::to_string(&first).unwrap(),
        serde_json::to_string(&second).unwrap()
    );

    // Kind and language filters narrow the candidate set.
    let hits = run(&["ask", "how are querysets constructed", "--kind", "class"]);
    assert!(
        hits["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|hit| hit["kind"] == "class")
    );
    let hits = run(&["ask", "how are querysets constructed", "--lang", "rust"]);
    assert_eq!(hits["results"], serde_json::json!([]));

    // Questions without searchable words are rejected.
    assert_eq!(
        s.run(&repo, &["ask", "?!"], false)["message"]
            .as_str()
            .unwrap(),
        "Question has no searchable words"
    );
    // The query alias resolves to the same command.
    assert_eq!(
        run(&["query", "how are querysets constructed"])["results"][0]["name"],
        "QuerySet"
    );
    run(&["stop"]);
}

#[test]
fn search_matches_qualified_names_by_namespace_suffix() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("qualifiedsuffix");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("JsonTextReader.cs"),
        "namespace Newtonsoft.Json;\npublic class JsonTextReader {\n    public bool Read() { return true; }\n    public bool ReadString() { return true; }\n}\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["search", "JsonTextReader.Read", "--limit", "5"]);
    let results = hits["results"].as_array().unwrap();
    assert_eq!(results[0]["name"], "Read", "{results:?}");
    assert_eq!(results[0]["start_line"], 3, "{results:?}");
    run(&["stop"]);
}

#[test]
fn ask_prefers_broad_implementation_evidence_over_interface_collisions() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("rankingevidence");
    fs::create_dir_all(repo.join("contrib/admin")).unwrap();
    fs::create_dir_all(repo.join("db/models")).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("contrib/admin/filters.py"),
        "class FieldListFilter:\n    def queryset(self, request, queryset):\n        return queryset.filter(self.lookup())\n\nclass EmptyFieldListFilter:\n    def queryset(self, request, queryset):\n        return queryset.filter(self.condition())\n",
    )
    .unwrap();
    fs::write(
        repo.join("db/models/query.py"),
        "class QuerySet:\n    \"\"\"Represent a lazy database lookup for a set of objects.\"\"\"\n    def filter(self, *args, **kwargs):\n        return self._filter_or_exclude(False, args, kwargs)\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "how are database querysets filtered and evaluated"]);
    assert_eq!(
        hits["results"][0]["name"],
        "QuerySet",
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    run(&["stop"]);
}

#[test]
fn exact_search_prefers_code_definitions_over_same_named_headings() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("headingcollision");
    fs::create_dir_all(repo.join("doc")).unwrap();
    fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init"]);
    fs::write(repo.join("doc/config.md"), "# Config\n\nDocumentation.\n").unwrap();
    fs::write(repo.join("src/Config.php"), "<?php\nclass Config {}\n").unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["search", "Config", "--limit", "2"]);
    assert_eq!(hits["results"][0]["path"], "src/Config.php");
    assert_eq!(hits["results"][1]["path"], "doc/config.md");
    run(&["stop"]);
}

#[test]
fn search_starts_after_attributes_and_prefers_richer_partial_implementations() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("partialdefinitions");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("JsonReader.Async.cs"),
        "namespace Acme;\npublic partial class JsonReader { void ReadAsyncMarker() {} }\n",
    )
    .unwrap();
    fs::write(
        repo.join("JsonReader.cs"),
        "namespace Acme;\n[Marker]\n[Other]\npublic partial class JsonReader {\n    void Read() {}\n    void Close() {}\n    void Reset() {}\n}\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["search", "JsonReader", "--limit", "5"]);
    let results = hits["results"].as_array().unwrap();
    assert_eq!(results[0]["path"], "JsonReader.cs", "{results:?}");
    assert_eq!(results[0]["start_line"], 4, "{results:?}");
    run(&["stop"]);
}

#[test]
fn exact_search_prefers_canonical_file_for_longer_partial_type_parts() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("partialcanonical");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init"]);
    let async_members = (0..12)
        .map(|index| format!("    void WriteAsync{index}() {{}}"))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(
        repo.join("JsonWriter.Async.cs"),
        format!("namespace Acme;\npublic partial class JsonWriter {{\n{async_members}\n}}\n"),
    )
    .unwrap();
    fs::write(
        repo.join("JsonWriter.cs"),
        "namespace Acme;\npublic partial class JsonWriter { void Write() {} }\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    assert_eq!(
        run(&["search", "JsonWriter", "--limit", "1"])["results"][0]["path"],
        "JsonWriter.cs"
    );
    run(&["stop"]);
}

#[test]
fn ask_uses_python_imports_to_resolve_same_named_implementations() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("importresolution");
    fs::create_dir_all(repo.join("pkg")).unwrap();
    git(&repo, &["init"]);
    let implementation = "def verify_credentials(username, secret):\n    \"\"\"Check a user credential pair.\"\"\"\n    return bool(username and secret)\n";
    fs::write(repo.join("pkg/crypto.py"), implementation).unwrap();
    fs::write(repo.join("pkg/decoy.py"), implementation).unwrap();
    fs::write(
        repo.join("pkg/user.py"),
        "from pkg.crypto import verify_credentials\n\ndef login(user, secret):\n    return verify_credentials(user, secret)\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "where are user credentials verified", "--limit", "5"]);
    let results = hits["results"].as_array().unwrap();
    assert_eq!(results[0]["path"], "pkg/crypto.py", "{results:?}");
    assert!(
        results
            .iter()
            .position(|hit| hit["path"] == "pkg/crypto.py")
            .unwrap()
            < results
                .iter()
                .position(|hit| hit["path"] == "pkg/decoy.py")
                .unwrap(),
        "{results:?}"
    );
    run(&["stop"]);
}

#[test]
fn ask_uses_typescript_imports_to_resolve_same_named_implementations() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("tsimportresolution");
    fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init"]);
    let implementation = "// Verify user credentials for authentication.
export function verifyCredentials() { return true }
";
    fs::write(repo.join("src/crypto.ts"), implementation).unwrap();
    fs::write(repo.join("src/decoy.ts"), implementation).unwrap();
    fs::write(
        repo.join("src/user.ts"),
        "import { verifyCredentials } from './crypto';

export function login() { return verifyCredentials() }
",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "where are user credentials verified", "--limit", "5"]);
    let results = hits["results"].as_array().unwrap();
    assert_eq!(results[0]["path"], "src/crypto.ts", "{results:?}");
    assert!(
        results
            .iter()
            .position(|hit| hit["path"] == "src/crypto.ts")
            .unwrap()
            < results
                .iter()
                .position(|hit| hit["path"] == "src/decoy.ts")
                .unwrap(),
        "{results:?}"
    );
    run(&["stop"]);
}

#[test]
fn ask_uses_nested_rust_imports_to_resolve_same_named_implementations() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("rustimportresolution");
    fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init"]);
    let implementation = "// Verify user credentials for authentication.
pub fn verify_credentials() -> bool { true }
";
    fs::write(repo.join("src/lib.rs"), "").unwrap();
    fs::write(repo.join("src/crypto.rs"), implementation).unwrap();
    fs::write(repo.join("src/decoy.rs"), implementation).unwrap();
    fs::write(
        repo.join("src/user.rs"),
        "use crate::crypto::{self, verify_credentials};

pub fn login() { verify_credentials(); }
",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "where are user credentials verified", "--limit", "5"]);
    let results = hits["results"].as_array().unwrap();
    assert_eq!(results[0]["path"], "src/crypto.rs", "{results:?}");
    assert!(
        results
            .iter()
            .position(|hit| hit["path"] == "src/crypto.rs")
            .unwrap()
            < results
                .iter()
                .position(|hit| hit["path"] == "src/decoy.rs")
                .unwrap(),
        "{results:?}"
    );
    run(&["stop"]);
}

#[test]
fn ask_import_resolution_breaks_same_name_ordering_ties() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("importorderingties");
    fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init"]);
    let implementation = "// Verify user credentials for authentication.
export function verifyCredentials() { return true }
";
    fs::write(repo.join("src/aaa.ts"), implementation).unwrap();
    fs::write(repo.join("src/zzz.ts"), implementation).unwrap();
    fs::write(
        repo.join("src/user.ts"),
        "import { verifyCredentials } from './zzz';

export function login() { return verifyCredentials() }
",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "where are user credentials verified", "--limit", "5"]);
    let results = hits["results"].as_array().unwrap();
    assert_eq!(results[0]["path"], "src/zzz.ts", "{results:?}");
    run(&["stop"]);
}

#[test]
fn ask_prefers_imported_backing_implementation_over_same_named_wrapper() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("backingimplementation");
    fs::create_dir_all(repo.join("pkg")).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("pkg/backing.py"),
        "def check_password(password, encoded):
    \"\"\"Verify whether a user credential password matches its encoded hash.\"\"\"
    return password and encoded
",
    )
    .unwrap();
    fs::write(
        repo.join("pkg/api.py"),
        "from pkg.backing import check_password

class User:
    def check_password(self, password, encoded):
        \"\"\"Check whether this user's password hash matches.\"\"\"
        return check_password(password, encoded)
",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&[
        "ask",
        "where does authentication check user credentials and password hashes",
        "--limit",
        "5",
    ]);
    let results = hits["results"].as_array().unwrap();
    assert_eq!(results[0]["path"], "pkg/backing.py", "{results:?}");
    run(&["stop"]);
}

#[test]
fn ask_breaks_equal_scores_toward_richer_implementations() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("implementationtie");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("nodes.js"),
        "function createNodeWrapper() {
  return createNode()
}

function createNode() {
  const alpha = 1
  const beta = 2
  const gamma = 3
  const delta = 4
  const epsilon = 5
  const zeta = 6
  return { alpha, beta, gamma, delta, epsilon, zeta }
}
",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "where are nodes created"]);
    assert_eq!(
        hits["results"][0]["name"],
        "createNode",
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    run(&["stop"]);
}

#[test]
fn typescript_overloads_rank_the_implementation() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("overloadimplementation");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("refresh.ts"),
        "function refresh(value: string): string;
function refresh(value: string): string;
function refresh(value: string): string;
function refresh(value: string) {
  return value.trim();
}
",
    )
    .unwrap();
    fs::write(
        repo.join("declarations.ts"),
        "export declare function configureOnly(input: string): void;
",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "where is refresh", "--limit", "5"]);
    assert_eq!(
        hits["results"][0]["start_line"],
        4,
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    assert!(
        hits["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|hit| hit["start_line"].as_u64().is_some_and(|line| line > 3)),
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    let declarations = run(&["search", "configureOnly"]);
    assert_eq!(
        declarations["results"][0]["kind"],
        "function",
        "{}",
        serde_json::to_string_pretty(&declarations).unwrap()
    );
    run(&["stop"]);
}

#[test]
fn ask_adds_implementation_leads_for_tiny_typescript_factories() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("implementationlead");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("ref.ts"),
        "export function ref(value?: unknown) {
  return createRef(value)
}

function createRef(value: unknown) {
  return new RefImpl(value)
}

class RefImpl {
  private current: unknown
  constructor(value: unknown) {
    this.current = value
  }
  get value() {
    return this.current
  }
  set value(next: unknown) {
    this.current = next
  }
}
",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&[
        "ask",
        "how do refs create reactive objects",
        "--source",
        "--budget",
        "1500",
    ]);
    let ref_hit = hits["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|hit| hit["name"] == "ref")
        .unwrap_or_else(|| panic!("{}", serde_json::to_string_pretty(&hits).unwrap()));
    assert_eq!(
        ref_hit["related"][0]["name"],
        "RefImpl",
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    let implementation_evidence = hits["results"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|hit| hit["related"].as_array().into_iter().flatten())
        .filter(|hit| hit["name"] == "RefImpl" && hit["evidence"].is_object())
        .count();
    assert_eq!(
        implementation_evidence,
        1,
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    run(&["stop"]);
}

#[test]
fn ask_prioritizes_decisive_related_method_evidence() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("relatedmethods");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("gitignore.rs"),
        "/// Ignore rules from gitignore files matched against paths.
pub struct Gitignore {
    rules: usize,
}

impl Gitignore {
    pub fn size_limit(&mut self, size: usize) {
        self.rules = size;
    }

    pub fn matched(&self, path: &str) -> bool {
        self.matched_stripped(path)
    }

    pub fn matched_path_or_any_parents(&self, path: &str) -> bool {
        if path.is_empty() {
            return false;
        }
        self.matched(path)
    }

    fn matched_stripped(&self, path: &str) -> bool {
        let trimmed = path.trim_start_matches('/');
        if trimmed.is_empty() {
            return false;
        }
        trimmed.len() > self.rules
    }
}
",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&[
        "ask",
        "where are ignore rules from gitignore files matched against paths",
        "--source",
        "--budget",
        "1500",
    ]);
    assert_eq!(
        hits["results"][0]["name"],
        "Gitignore",
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    let related = hits["results"][0]["related"].as_array().unwrap();
    let matched = hits["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|hit| hit["name"] == "matched")
        .unwrap_or_else(|| panic!("{}", serde_json::to_string_pretty(&hits).unwrap()));
    assert!(
        matched["evidence"].is_object(),
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    assert_eq!(
        related[0]["name"],
        "matched_path_or_any_parents",
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    assert!(
        related[0]["evidence"].is_object(),
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    assert!(
        related
            .iter()
            .any(|hit| hit["name"] == "matched_stripped" && hit["evidence"].is_object()),
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    assert!(
        related
            .iter()
            .all(|hit| hit["name"] != "size_limit" || !hit["evidence"].is_object()),
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    run(&["stop"]);
}

#[test]
fn ask_reflects_edits_after_reindexing() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("fresh");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(repo.join("api.rs"), "fn alpha_handler() {}\n").unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    assert_eq!(
        run(&["ask", "how are alpha requests handled"])["results"][0]["name"],
        "alpha_handler"
    );
    // Reindexing within the same second must still refresh cached parse data.
    fs::write(repo.join("api.rs"), "fn beta_processor() {}\n").unwrap();
    run(&["index"]);
    assert_eq!(
        run(&["ask", "how are alpha requests handled"])["results"],
        serde_json::json!([])
    );
    assert_eq!(
        run(&["ask", "where is beta processing"])["results"][0]["name"],
        "beta_processor"
    );
    run(&["stop"]);
}

#[test]
fn migrates_v3_index_and_backfills_file_metadata() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("v3repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(repo.join("lib.rs"), "fn migrated() {}\n").unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    run(&["stop"]);
    // Downgrade the database to schema 3: no file metadata columns.
    let db =
        rusqlite::Connection::open(s.0.path().join(".local/share/codebot/graph.sqlite")).unwrap();
    db.execute_batch(
        "DROP VIEW IF EXISTS definitions;
        ALTER TABLE files DROP COLUMN size;
        ALTER TABLE files DROP COLUMN mtime;
        ALTER TABLE symbols DROP COLUMN terms;
        PRAGMA user_version=3;",
    )
    .unwrap();
    drop(db);
    run(&["start"]);
    // The migrated index answers queries before any refresh.
    assert_eq!(
        run(&[
            "search",
            "migrated",
            "--format",
            "locations",
            "--no-refresh"
        ])["results"][0]["path"],
        "lib.rs"
    );
    // Rows without metadata are re-read once, then skipped while unchanged.
    let first = run(&["index"]);
    assert_eq!(first["unchanged"], 0);
    assert_eq!(first["cache_hits"], 1);
    let second = run(&["index"]);
    assert_eq!(second["unchanged"], 1);
    assert_eq!(second["cache_hits"], 0);
    assert_eq!(
        run(&["ask", "what has been migrated"])["results"][0]["name"],
        "migrated"
    );
    run(&["stop"]);
}

#[test]
fn migrates_v2_hash_index() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("legacy2");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    let dir = s.0.path().join(".local/share/codebot");
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(&dir).unwrap();
    let root = String::from_utf8(git(&repo, &["rev-parse", "--show-toplevel"])).unwrap();
    let db = rusqlite::Connection::open(dir.join("graph.sqlite")).unwrap();
    // Schema 2: content hashes instead of object ids, no qualified names.
    db.execute_batch(
        "PRAGMA user_version=2;
      CREATE TABLE files(root TEXT,path TEXT,hash TEXT,language TEXT NOT NULL,component TEXT,lines INTEGER,PRIMARY KEY(root,path));
      CREATE TABLE symbols(hash TEXT,name TEXT,kind TEXT,start INTEGER,end INTEGER,parent TEXT);
      INSERT INTO symbols VALUES('legacy','before','function',1,2,'Mod');",
    )
    .unwrap();
    db.execute(
        "INSERT INTO files VALUES(?,'lib.rs','legacy','rust',NULL,2)",
        [root.trim_end()],
    )
    .unwrap();
    // A registered tree makes the migrated rows searchable without reindexing.
    let project = format!("{}/.git", root.trim_end());
    db.execute_batch(
        "CREATE TABLE projects(id TEXT PRIMARY KEY);
        CREATE TABLE trees(root TEXT PRIMARY KEY,project TEXT NOT NULL,indexed INTEGER);",
    )
    .unwrap();
    db.execute("INSERT INTO projects VALUES(?)", [&project])
        .unwrap();
    db.execute(
        "INSERT INTO trees VALUES(?,?,1)",
        [root.trim_end().to_owned(), project],
    )
    .unwrap();
    drop(db);
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    // The converted row keeps its qualified name and answers detailed searches.
    let hits = run(&["search", "Mod.before", "--no-refresh"]);
    assert_eq!(hits["results"][0]["qualified_name"], "Mod.before");
    assert_eq!(run(&["info"])["languages"]["rust"]["symbols"], 1);
    // Refreshing replaces the legacy row and backfills metadata in schema 4.
    fs::write(repo.join("lib.rs"), "fn present() {}\n").unwrap();
    run(&["index"]);
    assert_eq!(
        run(&["search", "present", "--format", "locations"])["results"][0]["path"],
        "lib.rs"
    );
    assert_eq!(run(&["index"])["unchanged"], 1);
    run(&["stop"]);
}

#[test]
fn migrates_v6_index_and_uses_legacy_python_imports() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("legacy6");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    write_files(
        &repo,
        &[
            (
                "crypto/impl.py",
                "# Verify user credentials for authentication.\ndef verify_credentials():\n    pass\n",
            ),
            (
                "crypto/decoy.py",
                "# Verify user credentials for authentication.\ndef verify_credentials():\n    pass\n",
            ),
            (
                "app/user.py",
                "from crypto.impl import verify_credentials\n\ndef login():\n    return verify_credentials()\n",
            ),
        ],
    );
    let dir = s.0.path().join(".local/share/codebot");
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(&dir).unwrap();
    let root = String::from_utf8(git(&repo, &["rev-parse", "--show-toplevel"])).unwrap();
    let root = root.trim_end();
    let project = format!("{root}/.git");
    let db = rusqlite::Connection::open(dir.join("graph.sqlite")).unwrap();
    db.execute_batch(include_str!("../src/schema.sql")).unwrap();
    db.execute_batch("DROP TABLE facts; PRAGMA user_version=6;")
        .unwrap();
    db.execute("INSERT INTO projects VALUES(?)", [&project])
        .unwrap();
    db.execute(
        "INSERT INTO trees VALUES(?,?,1,0)",
        rusqlite::params![root, project],
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO objects VALUES(1,'legacy:impl'),(2,'legacy:decoy'),(3,'legacy:user');
        INSERT INTO symbols VALUES
          (1,'verify_credentials','function',2,3,NULL,'verify_credentials','verify:4 user:4 credentials:4 authentication:4'),
          (2,'verify_credentials','function',2,3,NULL,'verify_credentials','verify:4 user:4 credentials:4 authentication:4');
        INSERT INTO imports VALUES(3,'crypto.impl.verify_credentials');",
    )
    .unwrap();
    for (path, object) in [
        ("crypto/impl.py", 1),
        ("crypto/decoy.py", 2),
        ("app/user.py", 3),
    ] {
        db.execute(
            "INSERT INTO files VALUES(?,?,?,'python',NULL,NULL,100,1,'x')",
            rusqlite::params![root, path, object],
        )
        .unwrap();
    }
    drop(db);

    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    let hits = run(&["ask", "where are user credentials verified", "--no-refresh"]);
    assert_eq!(hits["results"][0]["path"], "crypto/impl.py", "{hits:?}");
    run(&["stop"]);
}

#[test]
fn ask_uses_evidence_and_main_clause_before_time_context() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("clauses");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("pipeline.py"),
        "def prepare_request():\n    \"\"\"Construct the outgoing HTTP request payload.\"\"\"\n    pass\n\ndef send():\n    \"\"\"Send a prepared outgoing HTTP request.\"\"\"\n    pass\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&[
        "ask",
        "how are outgoing HTTP requests prepared before sending",
    ]);
    assert_eq!(
        hits["results"][0]["name"],
        "prepare_request",
        "{}",
        serde_json::to_string_pretty(&hits).unwrap()
    );
    run(&["stop"]);
}

#[test]
fn reindex_evicts_unreferenced_parse_objects() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("eviction");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(repo.join("lib.rs"), "fn before() {}\n").unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let database = s.0.path().join(".local/share/codebot/graph.sqlite");
    let objects = || {
        rusqlite::Connection::open(&database)
            .unwrap()
            .query_row("SELECT count(*) FROM objects", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
    };
    assert_eq!(objects(), 1);
    fs::write(repo.join("lib.rs"), "fn after_replacement() {}\n").unwrap();
    let refresh = run(&["index"]);
    assert_eq!(refresh["cache_evicted"], 1);
    assert_eq!(objects(), 1);
    assert_eq!(
        run(&["search", "after_replacement", "--format", "locations"])["results"][0]["path"],
        "lib.rs"
    );
    run(&["stop"]);
}

#[test]
fn skill_preserves_edits() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    let local = |action: &str| s.run(&repo, &["skill", action, "--dir", ".agents/skills"], true);
    local("install");
    assert!(repo.join(".agents/skills/codebot/SKILL.md").exists());
    assert_eq!(local("status")["state"], "current");
    assert_eq!(local("uninstall")["installed"], false);
    s.run(
        &repo,
        &["skill", "install", "--dir", "~/.claude/skills"],
        true,
    );
    assert!(!repo.join("~").exists());
    assert!(s.0.path().join(".claude/skills/codebot/SKILL.md").exists());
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
    fs::create_dir_all(root.join("crypto")).unwrap();
    fs::create_dir_all(root.join("app")).unwrap();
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
    fs::write(
        root.join("crypto/crypto.go"),
        "package crypto\nfunc Render() {}\n",
    )
    .unwrap();
    fs::write(
        root.join("app/main.go"),
        "package main\nimport \"visual.test/crypto\"\nfunc main() { crypto.Render() }\n",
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
        s.run(&root, &["visualize", "--no-open", "--no-refresh"], false)["code"],
        "INDEX_MISSING"
    );
    s.run(&root, &["index"], true);
    assert_eq!(s.run(&linked, &["index"], true)["cache_hits"], 4);
    let other = s.0.path().join("secondary");
    fs::create_dir(&other).unwrap();
    git(&other, &["init"]);
    fs::write(other.join("widget.py"), "def render_widget(): pass\n").unwrap();
    s.run(&other, &["add"], true);
    let output = String::from_utf8(s.raw(&other, &["list"], false).stdout).unwrap();
    let lines = output.lines().collect::<Vec<_>>();
    assert!(lines[0].contains("primary") && lines[0].contains("indexed"));
    assert!(lines[1].starts_with("  └─ ") && lines[1].contains("linked"));
    assert_eq!(lines[2], "");
    assert!(lines[3].contains("secondary") && lines[3].contains("not indexed"));
    s.run(&other, &["index"], true);
    let snapshot = |dir: &Path| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_codebot"))
            .current_dir(dir)
            .env("HOME", s.0.path())
            .env("USERPROFILE", s.0.path())
            .env("XDG_RUNTIME_DIR", s.0.path().join(".cache"))
            .env("XDG_DATA_HOME", s.0.path().join(".local/share"))
            .env("XDG_STATE_HOME", s.0.path().join(".local/state"))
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
        let http = |host: &str, path: &str, question: &str| {
            let mut stream = TcpStream::connect(address).unwrap();
            let method = if question.is_empty() { "GET" } else { "POST" };
            write!(stream, "{method} {path} HTTP/1.0\r\nHost: {host}\r\nOrigin: http://{host}\r\nContent-Length: {}\r\n\r\n{question}", question.len()).unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            response
        };
        let invalid = http("invalid.test", "/graph.json", "");
        let valid = http(address, "/graph.json", "");
        let list = http(address, "/repositories.json", "");
        let missing = http(address, "/graph.json?tree=99", "");
        let graph = http(address, "/graph.json?tree=2", "");
        let answer = http(address, "/ask?tree=2", "render widget");
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(invalid.contains("404"));
        assert!(missing.contains("404"));
        let parse = |res: &str| {
            serde_json::from_str::<Value>(res.split_once("\r\n\r\n").unwrap().1).unwrap()
        };
        let trees = parse(&list);
        assert_eq!(trees.as_array().unwrap().len(), 3);
        assert_eq!(trees[0]["repository"], trees[1]["repository"]);
        assert_ne!(trees[0]["repository"], trees[2]["repository"]);
        assert_eq!(parse(&graph)["files"][0]["path"], "widget.py");
        assert_eq!(parse(&answer)["results"][0]["name"], "render_widget");
        assert!(!valid.contains(dir.to_str().unwrap()));
        parse(&valid)
    };
    let edge_paths = |graph: &Value| {
        let files = graph["files"].as_array().unwrap();
        let mut edges: Vec<(String, String)> = graph["edges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|edge| {
                (
                    files[edge[0].as_u64().unwrap() as usize]["path"]
                        .as_str()
                        .unwrap()
                        .to_owned(),
                    files[edge[1].as_u64().unwrap() as usize]["path"]
                        .as_str()
                        .unwrap()
                        .to_owned(),
                )
            })
            .collect();
        edges.sort();
        edges
    };
    let pairs = |expected: &[(&str, &str)]| {
        let mut edges: Vec<(String, String)> = expected
            .iter()
            .map(|(from, to)| (from.to_string(), to.to_string()))
            .collect();
        edges.sort();
        edges
    };
    let typescript_and_go = pairs(&[
        ("app/main.go", "crypto/crypto.go"),
        ("lib/a.ts", "main.ts"),
        ("main.ts", "lib/a.ts"),
    ]);
    assert_eq!(edge_paths(&snapshot(&root)), typescript_and_go);
    assert_eq!(
        edge_paths(&snapshot(&linked)),
        pairs(&[("app/main.go", "crypto/crypto.go"), ("lib/a.ts", "main.ts"),])
    );
    assert_eq!(edge_paths(&snapshot(s.0.path())), typescript_and_go);
    fs::write(linked.join("main.ts"), "import '@app/a'").unwrap();
    s.run(&linked, &["index"], true);
    assert_eq!(edge_paths(&snapshot(&linked)), typescript_and_go);
    s.run(&root, &["stop"], true);
}

#[test]
fn search_text_output_is_compact_locations() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("compactsearch");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("pipeline.py"),
        "def prepare_request(data):
    return data
",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let args = [
        "search",
        "prepare_request",
        "--limit",
        "5",
        "--format",
        "locations",
    ];
    let json_out = s.raw(&repo, &args, true);
    let text_out = s.raw(&repo, &args, false);
    assert!(json_out.status.success(), "{json_out:?}");
    assert!(text_out.status.success(), "{text_out:?}");
    let text = String::from_utf8(text_out.stdout).unwrap();
    assert!(text.contains("pipeline.py:1-2"), "{text}");
    assert!(!text.contains("\"results\""), "{text}");
    assert!(
        text.len() < String::from_utf8(json_out.stdout).unwrap().len() / 2,
        "compact search output was not smaller: {text}"
    );
    run(&["stop"]);
}

#[test]
fn ask_text_output_is_compact_and_marks_evidence() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("compactask");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("pipeline.py"),
        "def prepare_request(data):
    # Prepare an outgoing HTTP request.
    return data
",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let args = [
        "ask",
        "how are outgoing HTTP requests prepared",
        "--source",
        "--budget",
        "800",
    ];
    let json_out = s.raw(&repo, &args, true);
    let text_out = s.raw(&repo, &args, false);
    assert!(json_out.status.success(), "{json_out:?}");
    assert!(text_out.status.success(), "{text_out:?}");
    let text = String::from_utf8(text_out.stdout).unwrap();
    assert!(text.contains("terms:"), "{text}");
    assert!(
        text.contains("pipeline.py:1-3 function prepare_request"),
        "{text}"
    );
    assert!(
        text.contains("[complete]") || text.contains("[truncated]"),
        "{text}"
    );
    assert!(text.contains("Prepare an outgoing HTTP request"), "{text}");
    assert!(!text.contains("\"results\""), "{text}");
    assert!(
        text.len() < String::from_utf8(json_out.stdout).unwrap().len() * 3 / 4,
        "compact output was not smaller: {text}"
    );
    run(&["stop"]);
}

#[test]
fn ask_source_inlines_bounded_line_numbered_evidence() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("sourceevidence");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("pipeline.py"),
        "def prepare_request():\n    \"\"\"Construct the outgoing HTTP request payload.\"\"\"\n    return {'ready': True}\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&[
        "ask",
        "how are outgoing HTTP requests prepared",
        "--source",
        "--budget",
        "800",
    ]);
    let first = &hits["results"][0];
    assert_eq!(first["name"], "prepare_request");
    let evidence = &first["evidence"];
    assert_eq!(evidence["complete"], true, "{hits:?}");
    assert!(
        evidence["text"]
            .as_str()
            .unwrap()
            .contains("1\tdef prepare_request"),
        "{evidence:?}"
    );
    assert!(
        evidence["text"].as_str().unwrap().contains("2\t"),
        "{evidence:?}"
    );
    assert_eq!(hits["source"]["mode"], "focused");
    assert_eq!(hits["source"]["budget_tokens"], 800);
    assert!(hits["source"]["evidence_bytes"].as_u64().unwrap() > 0);
    run(&["stop"]);
}

#[test]
fn ask_source_focuses_matching_lines_in_large_definitions() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("focusedevidence");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    let mut body = String::from(
        "def rotate_pipeline():\n    \"\"\"Rotate credentials in a long running pipeline.\"\"\"\n",
    );
    for index in 0..28 {
        body.push_str(&format!("    value_{index} = {index}\n"));
    }
    body.push_str(
        "    return rotate_credentials()\n\ndef rotate_credentials():\n    return 'rotated'\n",
    );
    fs::write(repo.join("pipeline.py"), body).unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&[
        "ask",
        "long running pipeline credential rotation",
        "--source",
        "--budget",
        "256",
    ]);
    let evidence = &hits["results"][0]["evidence"];
    let text = evidence["text"].as_str().unwrap();
    assert!(text.contains("rotate_credentials()"), "{text}");
    assert!(text.contains("omitted"), "{text}");
    assert_eq!(evidence["complete"], false);
    assert_eq!(evidence["truncated"], true);
    run(&["stop"]);
}

#[test]
fn ask_source_rejects_stale_file_content() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("staleevidence");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("api.rs"),
        "fn alpha_handler() {
    handle_alpha();
}
fn handle_alpha() {}
",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    fs::write(
        repo.join("api.rs"),
        "// inserted before the indexed definitions


fn alpha_handler() {
    handle_alpha();
}
fn handle_alpha() {}
",
    )
    .unwrap();
    let error = s.run(
        &repo,
        &[
            "ask",
            "how are alpha requests handled",
            "--source",
            "--budget",
            "800",
            "--no-refresh",
        ],
        false,
    );
    assert_eq!(error["code"], "INDEX_STALE", "{error:?}");
    run(&["index"]);
    let hits = run(&[
        "ask",
        "how are alpha requests handled",
        "--source",
        "--budget",
        "800",
    ]);
    assert!(hits["results"][0]["start_line"].as_i64().unwrap() > 2);
    assert!(hits["results"][0]["evidence"].is_object());
    run(&["stop"]);
}

#[test]
fn ask_source_rejects_renamed_file_content() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("renameevidence");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("api.rs"),
        "fn alpha_handler() {
    handle_alpha();
}
fn handle_alpha() {}
",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    fs::rename(repo.join("api.rs"), repo.join("handlers.rs")).unwrap();
    let error = s.run(
        &repo,
        &[
            "ask",
            "how are alpha requests handled",
            "--source",
            "--budget",
            "800",
            "--no-refresh",
        ],
        false,
    );
    assert_eq!(error["code"], "INDEX_STALE", "{error:?}");
    run(&["stop"]);
}

#[test]
fn ask_source_escapes_terminal_control_characters() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("controlevidence");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("output.py"),
        "def prepare_output():
    message = '\x1b[2J\x1b[Hcleared'
    return message
",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&[
        "ask",
        "how is output prepared",
        "--source",
        "--budget",
        "800",
    ]);
    let evidence = hits["results"][0]["evidence"]["text"].as_str().unwrap();
    assert!(!evidence.contains('\x1b'), "{evidence:?}");
    assert!(evidence.contains("\\e[2J\\e[H"), "{evidence:?}");
    assert_eq!(hits["results"][0]["evidence"]["complete"], false);
    assert_eq!(hits["results"][0]["evidence"]["truncated"], true);
    run(&["stop"]);
}

#[test]
fn ask_uses_qualified_compound_identifiers() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("compoundquery");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(
        repo.join("client.py"),
        "class Session:\n    def send(self):\n        return 'session'\n\nclass Other:\n    def send(self):\n        return 'other'\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "how does Session.send work"]);
    assert_eq!(hits["results"][0]["path"], "client.py");
    assert_eq!(hits["results"][0]["start_line"], 2, "{hits:?}");
    run(&["stop"]);
}

#[test]
fn ask_test_intent_relaxes_test_path_demotion() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("testintent");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(repo.join("cache.py"), "def clear_cache():\n    pass\n").unwrap();
    fs::write(
        repo.join("test_cache.py"),
        "def test_clear_cache():\n    assert True\n",
    )
    .unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let implementation = run(&["ask", "where is cache clearing implemented"]);
    assert_eq!(implementation["results"][0]["path"], "cache.py");
    let tests = run(&["ask", "where are the cache clearing tests"]);
    assert_eq!(tests["results"][0]["path"], "test_cache.py", "{tests:?}");
    run(&["stop"]);
}

#[test]
fn ask_matches_cjk_bigrams() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("cjkquery");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(repo.join("auth.py"), "def 凭证轮换():\n    pass\n").unwrap();
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "where is 凭证 handled"]);
    assert_eq!(hits["results"][0]["name"], "凭证轮换", "{hits:?}");
    run(&["stop"]);
}

#[test]
fn lazy_start_is_shared_and_probes_are_offline() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let dir = s.0.path();
    for command in ["status", "stop"] {
        assert_eq!(s.run(dir, &[command], false)["code"], "SERVER_UNAVAILABLE");
    }
    assert_eq!(s.run(dir, &["doctor"], true)["server"], false);
    assert!(!dir.join(".cache/codebot").exists());
    std::thread::scope(|scope| {
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let barrier = barrier.clone();
                let sandbox = &s;
                scope.spawn(move || {
                    barrier.wait();
                    assert_eq!(sandbox.run(dir, &["list"], true), serde_json::json!([]));
                    sandbox.run(dir, &["status"], true)["pid"].clone()
                })
            })
            .collect();
        let pids: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
        assert!(pids.iter().all(|p| p == &pids[0]));
    });
    assert_eq!(s.run(dir, &["start"], true), "Already running");
    assert_eq!(s.run(dir, &["doctor"], true)["server_status"], "running");
    for _ in 0..3 {
        s.run(dir, &["stop"], true);
        s.run(dir, &["list"], true);
    }
    s.run(dir, &["stop"], true);
    let path = dir.join(".cache/codebot/server.sock");
    fs::write(&path, "keep").unwrap();
    assert_eq!(s.run(dir, &["list"], false)["code"], "SERVER_UNAVAILABLE");
    assert_eq!(fs::read_to_string(&path).unwrap(), "keep");
    #[cfg(unix)]
    {
        fs::remove_file(&path).unwrap();
        drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
        s.run(dir, &["list"], true);
        s.run(dir, &["stop"], true);
    }
}

#[test]
fn parent_selection_is_one_level_atomic_and_non_interactive() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let parent = s.0.path().join("projects");
    for name in ["api", "web ui", "中文", "deep/nested"] {
        let dir = parent.join(name);
        fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init"]);
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(parent.join("deep/nested"), parent.join("alias")).unwrap();
    let run = |args: &[&str]| s.run(&parent, args, true);
    assert_eq!(
        s.run(&parent, &["add"], false)["code"],
        "SELECTION_REQUIRED"
    );
    let list = run(&["add", "--discover"]);
    assert_eq!(list.as_array().unwrap().len(), 3);
    assert_eq!(list[0]["name"], "api");
    assert_eq!(list[1]["name"], "web ui");
    assert_eq!(list[2]["name"], "中文");
    assert_eq!(
        s.run(
            &parent,
            &["add", "--select", "api", "--select", "../bad"],
            false
        )["code"],
        "INVALID_ARGUMENT"
    );
    assert_eq!(run(&["list"]), serde_json::json!([]));
    assert_eq!(
        run(&["add", "--select", "web ui", "--select", "api"])
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(run(&["add", "--discover"])[1]["registered"], true);
    assert_eq!(run(&["add", "--all"]).as_array().unwrap().len(), 3);
    assert_eq!(run(&["status"])["projects"], 3);
    assert_eq!(
        s.run(&parent.join("deep/nested"), &["info"], false)["code"],
        "PROJECT_NOT_REGISTERED"
    );
    let text = s.raw(&parent, &["list"], false);
    assert!(text.status.success() && text.stderr.is_empty());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("web ui") && !text.contains('{') && !text.contains('\x1b'));
    run(&["stop"]);
}

#[test]
fn automatic_refresh_tracks_content_and_preserves_snapshots() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let dir = s.0.path().join("repo");
    fs::create_dir(&dir).unwrap();
    git(&dir, &["init"]);
    let file = dir.join("api.rs");
    fs::write(&file, "fn alpha() {}").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "initial"]);
    let run = |args: &[&str]| s.run(&dir, args, true);
    run(&["add"]);
    assert_eq!(run(&["info"])["coverage"], "missing");
    let first = run(&["search", "alpha"]);
    assert_eq!(first["results"][0]["name"], "alpha");
    assert_eq!(run(&["index"])["unchanged"], 1);
    assert_eq!(run(&["search", "alpha"])["indexed_at"], first["indexed_at"]);
    assert_eq!(run(&["info"])["freshness"], "current");
    fs::write(&file, "fn bravo() {}").unwrap();
    assert_eq!(run(&["info"])["freshness"], "stale");
    assert_eq!(
        run(&["search", "alpha", "--no-refresh"])["results"][0]["name"],
        "alpha"
    );
    assert_eq!(
        run(&["ask", "bravo", "--source"])["results"][0]["name"],
        "bravo"
    );
    let before = run(&["info"])["indexed_at"].clone();
    assert_eq!(run(&["index", "--verify"])["parsed"], 0);
    assert_eq!(run(&["info"])["indexed_at"], before);
    let stamp = fs::metadata(&file).unwrap().modified().unwrap();
    fs::write(&file, "fn delta() {}").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    assert_eq!(run(&["index", "--verify"])["parsed"], 1);
    assert_eq!(run(&["search", "delta"])["results"][0]["name"], "delta");
    git(&dir, &["checkout", "-b", "other"]);
    git(&dir, &["commit", "-am", "changed"]);
    git(&dir, &["checkout", "--detach", "HEAD~"]);
    assert_eq!(run(&["search", "alpha"])["results"][0]["name"], "alpha");
    fs::rename(&file, dir.join("moved.rs")).unwrap();
    assert_eq!(run(&["search", "alpha"])["results"][0]["path"], "moved.rs");
    fs::write(dir.join(".gitignore"), "moved.rs\n").unwrap();
    assert_eq!(run(&["search", "alpha"])["results"], serde_json::json!([]));
    fs::write(&file, "fn echo() {}").unwrap();
    fs::write(dir.join("lib.py"), "def python_only(): pass").unwrap();
    run(&["index", "--lang", "rust"]);
    assert_eq!(run(&["info"])["coverage"], "partial");
    assert_eq!(run(&["info"])["freshness"], "stale");
    assert_eq!(
        run(&["search", "python_only"])["results"][0]["path"],
        "lib.py"
    );
    assert_eq!(run(&["info"])["coverage"], "full");
    run(&["stop"]);
}

#[test]
fn new_linked_checkout_is_discovered_on_first_use() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let parent = s.0.path();
    let main = parent.join("main");
    fs::create_dir(&main).unwrap();
    git(&main, &["init"]);
    fs::write(main.join("sample.rs"), "fn shared() {}").unwrap();
    git(&main, &["add", "."]);
    git(&main, &["commit", "-m", "initial"]);
    let run = |args: &[&str]| s.run(&main, args, true);
    run(&["add"]);
    run(&["index"]);
    git(&main, &["worktree", "add", "--detach", "../linked"]);
    let linked = parent.join("linked");
    assert_eq!(s.run(&linked, &["index"], true)["cache_hits"], 1);
    assert_eq!(
        s.run(parent, &["add", "--discover"], true)
            .as_array()
            .unwrap()
            .len(),
        1
    );
    fs::write(linked.join("sample.rs"), "fn linked_only() {}").unwrap();
    assert_eq!(
        s.run(&linked, &["search", "linked_only"], true)["results"][0]["name"],
        "linked_only"
    );
    assert_eq!(
        run(&["search", "linked_only"])["results"],
        serde_json::json!([])
    );
    git(&main, &["worktree", "move", "../linked", "../moved"]);
    assert_eq!(run(&["list"]).as_array().unwrap().len(), 2);
    assert_eq!(
        s.run(&parent.join("moved"), &["search", "linked_only"], true)["results"][0]["name"],
        "linked_only"
    );
    git(&main, &["worktree", "remove", "--force", "../moved"]);
    assert_eq!(run(&["worktree", "list"]).as_array().unwrap().len(), 1);
    run(&["stop"]);
}

#[test]
fn failed_refresh_preserves_the_last_complete_snapshot() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let dir = s.0.path().join("repo");
    fs::create_dir(&dir).unwrap();
    git(&dir, &["init"]);
    fs::write(dir.join("api.rs"), "fn before() {}").unwrap();
    git(&dir, &["add", "."]);
    let run = |args: &[&str]| s.run(&dir, args, true);
    run(&["add"]);
    let first = run(&["search", "before"]);
    fs::write(dir.join("api.rs"), "fn after() {}").unwrap();
    let index = dir.join(".git/index");
    let bytes = fs::read(&index).unwrap();
    fs::write(&index, b"invalid git index").unwrap();
    let error = s.run(&dir, &["search", "after"], false);
    assert_eq!(error["code"], "GIT_ERROR");
    assert!(error["message"].as_str().unwrap().contains("ls-files"));
    assert_eq!(run(&["search", "before", "--no-refresh"]), first);
    fs::write(index, bytes).unwrap();
    assert_eq!(run(&["search", "after"])["results"][0]["name"], "after");
    run(&["stop"]);
}

#[test]
fn startup_reports_database_errors_and_log_path() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let dir = s.0.path();
    s.run(dir, &["start"], true);
    s.run(dir, &["stop"], true);
    let db = rusqlite::Connection::open(dir.join(".local/share/codebot/graph.sqlite")).unwrap();
    db.execute_batch("PRAGMA user_version=999").unwrap();
    drop(db);
    let err = s.run(dir, &["list"], false);
    assert_eq!(err["code"], "SERVER_UNAVAILABLE");
    let message = err["message"].as_str().unwrap();
    assert!(
        message.contains("requires newer codebot") && message.contains("server.log"),
        "{message}"
    );
    assert_eq!(s.run(dir, &["doctor"], true)["server"], false);
}

#[test]
fn unchanged_queries_do_not_rewrite_files_and_verify_bypasses_matching_metadata() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let dir = s.0.path().join("repo");
    fs::create_dir(&dir).unwrap();
    git(&dir, &["init"]);
    let file = dir.join("api.rs");
    fs::write(&file, "fn first() {}").unwrap();
    let run = |args: &[&str]| s.run(&dir, args, true);
    run(&["add"]);
    run(&["index"]);
    run(&["stop"]);
    let database = s.0.path().join(".local/share/codebot/graph.sqlite");
    let db = rusqlite::Connection::open(&database).unwrap();
    db.execute_batch("
        CREATE TRIGGER forbid_insert BEFORE INSERT ON files BEGIN SELECT raise(ABORT,'file insert'); END;
        CREATE TRIGGER forbid_update BEFORE UPDATE ON files BEGIN SELECT raise(ABORT,'file update'); END;
        CREATE TRIGGER forbid_delete BEFORE DELETE ON files BEGIN SELECT raise(ABORT,'file delete'); END;
    ").unwrap();
    drop(db);
    assert_eq!(run(&["ask", "first"])["results"][0]["name"], "first");
    assert_eq!(run(&["index", "--verify"])["parsed"], 0);
    run(&["stop"]);
    let db = rusqlite::Connection::open(&database).unwrap();
    db.execute_batch(
        "DROP TRIGGER forbid_insert; DROP TRIGGER forbid_update; DROP TRIGGER forbid_delete;",
    )
    .unwrap();
    let original: i64 = db
        .query_row("SELECT object FROM files", [], |r| r.get(0))
        .unwrap();
    drop(db);
    // Keep the old object alive in a second file, then simulate a filesystem
    // reporting the new file's exact metadata for the old content.
    fs::copy(&file, dir.join("copy.rs")).unwrap();
    fs::write(&file, "fn other() {}").unwrap();
    run(&["index"]);
    run(&["stop"]);
    let db = rusqlite::Connection::open(&database).unwrap();
    db.execute("UPDATE files SET object=? WHERE path='api.rs'", [original])
        .unwrap();
    drop(db);
    assert_eq!(run(&["index"])["unchanged"], 2);
    run(&["index", "--verify"]);
    assert_eq!(
        run(&["search", "other", "--no-refresh"])["results"][0]["path"],
        "api.rs"
    );
    run(&["stop"]);
}

#[test]
fn ask_uses_wave_one_language_dependencies_to_resolve_same_named_implementations() {
    let go_implementation = "package crypto\n// Verify user credentials for authentication.\nfunc VerifyCredentials() bool { return true }\n";
    assert_imported_implementation_wins(
        "goimportresolution",
        &[
            ("crypto/crypto.go", go_implementation),
            (
                "decoy/decoy.go",
                "package decoy\n// Verify user credentials for authentication.\nfunc VerifyCredentials() bool { return true }\n",
            ),
            (
                "app/main.go",
                "package app\nimport \"acme.test/project/crypto\"\nfunc Login() bool { return crypto.VerifyCredentials() }\n",
            ),
        ],
        "where are user credentials verified",
        "crypto/crypto.go",
        "decoy/decoy.go",
    );

    assert_imported_implementation_wins(
        "godotimportresolution",
        &[
            (
                "crypto/crypto.go",
                "package crypto\n// Verify user credentials for authentication.\nfunc VerifyCredentials() bool { return true }\n",
            ),
            (
                "decoy/decoy.go",
                "package decoy\n// Verify user credentials for authentication.\nfunc VerifyCredentials() bool { return true }\n",
            ),
            (
                "app/main.go",
                "package app\nimport . \"acme.test/project/crypto\"\nfunc Login() bool { return VerifyCredentials() }\n",
            ),
        ],
        "where are user credentials verified",
        "crypto/crypto.go",
        "decoy/decoy.go",
    );

    let java_implementation = "package com.acme.crypto;\npublic class Credentials {\n    // Verify user credentials for authentication.\n    public static boolean verifyCredentials() { return true; }\n}\n";
    assert_imported_implementation_wins(
        "javaimportresolution",
        &[
            ("com/acme/crypto/Credentials.java", java_implementation),
            (
                "com/acme/decoy/Credentials.java",
                "package com.acme.decoy;\npublic class Credentials {\n    // Verify user credentials for authentication.\n    public static boolean verifyCredentials() { return true; }\n}\n",
            ),
            (
                "com/acme/app/User.java",
                "package com.acme.app;\nimport com.acme.crypto.Credentials;\npublic class User {\n    boolean login() { return Credentials.verifyCredentials(); }\n}\n",
            ),
        ],
        "where are user credentials verified",
        "com/acme/crypto/Credentials.java",
        "com/acme/decoy/Credentials.java",
    );

    assert_imported_implementation_wins(
        "phpimportresolution",
        &[
            (
                "src/Crypto/Credentials.php",
                "<?php\nnamespace Acme\\Crypto;\nclass Credentials {\n    // Verify user credentials for authentication.\n    public static function verifyCredentials() { return true; }\n}\n",
            ),
            (
                "src/Decoy/Credentials.php",
                "<?php\nnamespace Acme\\Decoy;\nclass Credentials {\n    // Verify user credentials for authentication.\n    public static function verifyCredentials() { return true; }\n}\n",
            ),
            (
                "src/App/User.php",
                "<?php\nnamespace Acme\\App;\nuse Acme\\Crypto\\Credentials;\nclass User {\n    public function login() { return Credentials::verifyCredentials(); }\n}\n",
            ),
        ],
        "where are user credentials verified",
        "src/Crypto/Credentials.php",
        "src/Decoy/Credentials.php",
    );

    assert_imported_implementation_wins(
        "rubyimportresolution",
        &[
            (
                "lib/acme/crypto/credentials.rb",
                "module Acme\n  module Crypto\n    class Credentials\n      # Verify user credentials for authentication.\n      def self.verify_credentials\n        true\n      end\n    end\n  end\nend\n",
            ),
            (
                "lib/acme/decoy/credentials.rb",
                "module Acme\n  module Decoy\n    class Credentials\n      # Verify user credentials for authentication.\n      def self.verify_credentials\n        true\n      end\n    end\n  end\nend\n",
            ),
            (
                "app/user.rb",
                "require_relative '../lib/acme/crypto/credentials'\nclass User\n  def login\n    Acme::Crypto::Credentials.verify_credentials\n  end\nend\n",
            ),
        ],
        "where are user credentials verified",
        "lib/acme/crypto/credentials.rb",
        "lib/acme/decoy/credentials.rb",
    );

    assert_imported_implementation_wins(
        "csharpimportresolution",
        &[
            (
                "Crypto/Credentials.cs",
                "namespace Acme.Crypto;\npublic class Credentials {\n    // Verify user credentials for authentication.\n    public static bool VerifyCredentials() { return true; }\n}\n",
            ),
            (
                "Decoy/Credentials.cs",
                "namespace Acme.Decoy;\npublic class Credentials {\n    // Verify user credentials for authentication.\n    public static bool VerifyCredentials() { return true; }\n}\n",
            ),
            (
                "App/User.cs",
                "using Acme.Crypto;\nnamespace Acme.App;\npublic class User {\n    bool Login() { return Credentials.VerifyCredentials(); }\n}\n",
            ),
        ],
        "where are user credentials verified",
        "Crypto/Credentials.cs",
        "Decoy/Credentials.cs",
    );

    assert_imported_implementation_wins(
        "cppimportresolution",
        &[
            (
                "include/acme/crypto.h",
                "#pragma once\nnamespace acme {\n// Verify user credentials for authentication.\ninline bool verifyCredentials() { return true; }\n}\n",
            ),
            (
                "include/acme/decoy.h",
                "#pragma once\nnamespace acme {\n// Verify user credentials for authentication.\ninline bool verifyCredentials() { return true; }\n}\n",
            ),
            (
                "app/user.cpp",
                "#include \"acme/crypto.h\"\nbool login() { return acme::verifyCredentials(); }\n",
            ),
        ],
        "where are user credentials verified",
        "include/acme/crypto.h",
        "include/acme/decoy.h",
    );
}

#[test]
fn ask_uses_dependency_edge_cases_across_wave_one_languages() {
    let question = "where are user credentials verified";

    assert_imported_implementation_wins(
        "goaliasresolution",
        &[
            (
                "crypto/crypto.go",
                "package crypto\n// Verify user credentials for authentication.\nfunc VerifyCredentials() bool { return true }\n",
            ),
            (
                "decoy/decoy.go",
                "package decoy\n// Verify user credentials for authentication.\nfunc VerifyCredentials() bool { return true }\n",
            ),
            (
                "app/main.go",
                "package app\nimport secure \"acme.test/project/crypto\"\nfunc Login() bool { return secure.VerifyCredentials() }\n",
            ),
        ],
        question,
        "crypto/crypto.go",
        "decoy/decoy.go",
    );

    let java_implementation = "package com.acme.crypto;\npublic class Credentials {\n    // Verify user credentials for authentication.\n    public static boolean verifyCredentials() { return true; }\n}\n";
    assert_imported_implementation_wins(
        "javastaticwildcardresolution",
        &[
            ("com/acme/crypto/Credentials.java", java_implementation),
            (
                "com/acme/decoy/Credentials.java",
                "package com.acme.decoy;\npublic class Credentials {\n    // Verify user credentials for authentication.\n    public static boolean verifyCredentials() { return true; }\n}\n",
            ),
            (
                "com/acme/app/User.java",
                "package com.acme.app;\nimport static com.acme.crypto.Credentials.*;\npublic class User {\n    boolean login() { return verifyCredentials(); }\n}\n",
            ),
        ],
        question,
        "com/acme/crypto/Credentials.java",
        "com/acme/decoy/Credentials.java",
    );

    assert_imported_implementation_wins(
        "javastaticimportresolution",
        &[
            ("com/acme/crypto/Credentials.java", java_implementation),
            (
                "com/acme/decoy/Credentials.java",
                "package com.acme.decoy;\npublic class Credentials {\n    // Verify user credentials for authentication.\n    public static boolean verifyCredentials() { return true; }\n}\n",
            ),
            (
                "com/acme/app/User.java",
                "package com.acme.app;\nimport static com.acme.crypto.Credentials.verifyCredentials;\npublic class User {\n    boolean login() { return verifyCredentials(); }\n}\n",
            ),
        ],
        question,
        "com/acme/crypto/Credentials.java",
        "com/acme/decoy/Credentials.java",
    );

    assert_imported_implementation_wins(
        "javaobjectcreationresolution",
        &[
            (
                "com/acme/zzz/Credentials.java",
                "package com.acme.zzz;\n// Verify user credentials for authentication.\npublic class Credentials {\n    public boolean verifyCredentials() { return true; }\n}\n",
            ),
            (
                "com/acme/aaa/Credentials.java",
                "package com.acme.aaa;\n// Verify user credentials for authentication.\npublic class Credentials {\n    public boolean verifyCredentials() { return true; }\n}\n",
            ),
            (
                "com/acme/app/User.java",
                "package com.acme.app;\nimport com.acme.zzz.Credentials;\npublic class User {\n    boolean login() { return new Credentials().verifyCredentials(); }\n}\n",
            ),
        ],
        question,
        "com/acme/zzz/Credentials.java",
        "com/acme/aaa/Credentials.java",
    );

    assert_imported_implementation_wins(
        "javasharedfileresolution",
        &[
            (
                "com/acme/crypto/Support.java",
                "package com.acme.crypto;\nclass Credentials {\n    // Verify user credentials for authentication.\n    static boolean verifyCredentials() { return true; }\n}\npublic class Support {}\n",
            ),
            (
                "com/acme/decoy/Credentials.java",
                "package com.acme.decoy;\npublic class Credentials {\n    // Verify user credentials for authentication.\n    public static boolean verifyCredentials() { return true; }\n}\n",
            ),
            (
                "com/acme/app/User.java",
                "package com.acme.app;\nimport com.acme.crypto.Credentials;\npublic class User {\n    boolean login() { return Credentials.verifyCredentials(); }\n}\n",
            ),
        ],
        question,
        "com/acme/crypto/Support.java",
        "com/acme/decoy/Credentials.java",
    );

    assert_imported_implementation_wins(
        "phpgroupuseresolution",
        &[
            (
                "src/Crypto/Credentials.php",
                "<?php\nnamespace Acme\\Crypto;\nclass Credentials {\n    // Verify user credentials for authentication.\n    public static function verifyCredentials() { return true; }\n}\n",
            ),
            (
                "src/Decoy/Credentials.php",
                "<?php\nnamespace Acme\\Decoy;\nclass Credentials {\n    // Verify user credentials for authentication.\n    public static function verifyCredentials() { return true; }\n}\n",
            ),
            (
                "src/App/User.php",
                "<?php\nnamespace Acme\\App;\nuse Acme\\Crypto\\{Credentials as AuthCredentials};\nclass User {\n    public function login() { return AuthCredentials::verifyCredentials(); }\n}\n",
            ),
        ],
        question,
        "src/Crypto/Credentials.php",
        "src/Decoy/Credentials.php",
    );

    assert_imported_implementation_wins(
        "phpincluderesolution",
        &[
            (
                "src/Crypto/Credentials.php",
                "<?php\nnamespace Acme\\Crypto;\nclass Credentials {\n    // Verify user credentials for authentication.\n    public static function verifyCredentials() { return true; }\n}\n",
            ),
            (
                "src/Decoy/Credentials.php",
                "<?php\nnamespace Acme\\Decoy;\nclass Credentials {\n    // Verify user credentials for authentication.\n    public static function verifyCredentials() { return true; }\n}\n",
            ),
            (
                "app/user.php",
                "<?php\nrequire_once __DIR__ . '/../src/Crypto/Credentials.php';\nuse Acme\\Crypto\\Credentials;\nclass User {\n    public function login() { return Credentials::verifyCredentials(); }\n}\n",
            ),
        ],
        question,
        "src/Crypto/Credentials.php",
        "src/Decoy/Credentials.php",
    );

    assert_imported_implementation_wins(
        "rubyrequirelibresolution",
        &[
            (
                "lib/acme/crypto/credentials.rb",
                "module Acme\n  module Crypto\n    class Credentials\n      # Verify user credentials for authentication.\n      def self.verify_credentials\n        true\n      end\n    end\n  end\nend\n",
            ),
            (
                "lib/acme/decoy/credentials.rb",
                "module Acme\n  module Decoy\n    class Credentials\n      # Verify user credentials for authentication.\n      def self.verify_credentials\n        true\n      end\n    end\n  end\nend\n",
            ),
            (
                "app/user.rb",
                "require 'acme/crypto/credentials'\nclass User\n  def login\n    Acme::Crypto::Credentials.verify_credentials\n  end\nend\n",
            ),
        ],
        question,
        "lib/acme/crypto/credentials.rb",
        "lib/acme/decoy/credentials.rb",
    );

    assert_imported_implementation_wins(
        "csharpstaticresolution",
        &[
            (
                "Crypto/Credentials.cs",
                "namespace Acme.Crypto;\npublic class Credentials {\n    // Verify user credentials for authentication.\n    public static bool VerifyCredentials() { return true; }\n}\n",
            ),
            (
                "Decoy/Credentials.cs",
                "namespace Acme.Decoy;\npublic class Credentials {\n    // Verify user credentials for authentication.\n    public static bool VerifyCredentials() { return true; }\n}\n",
            ),
            (
                "App/User.cs",
                "using static Acme.Crypto.Credentials;\nnamespace Acme.App;\npublic class User {\n    bool Login() { return VerifyCredentials(); }\n}\n",
            ),
        ],
        question,
        "Crypto/Credentials.cs",
        "Decoy/Credentials.cs",
    );

    assert_imported_implementation_wins(
        "csharpnestednamespacebase-resolution",
        &[
            (
                "zzz/Credentials.cs",
                "namespace Acme.Parent;\npublic class Credentials {\n}\n",
            ),
            (
                "aaa/Credentials.cs",
                "namespace Acme.Elsewhere;\npublic class Credentials {\n}\n",
            ),
            (
                "feature/UserCredentials.cs",
                "namespace Acme.Parent.Feature;\npublic class UserCredentials : Credentials {\n}\n",
            ),
        ],
        "credentials",
        "zzz/Credentials.cs",
        "aaa/Credentials.cs",
    );

    assert_imported_implementation_wins(
        "csharpaliasresolution",
        &[
            (
                "Crypto/Credentials.cs",
                "namespace Acme.Crypto;\npublic class Credentials {\n    // Verify user credentials for authentication.\n    public static bool VerifyCredentials() { return true; }\n}\n",
            ),
            (
                "Decoy/Credentials.cs",
                "namespace Acme.Decoy;\npublic class Credentials {\n    // Verify user credentials for authentication.\n    public static bool VerifyCredentials() { return true; }\n}\n",
            ),
            (
                "App/User.cs",
                "using Creds = Acme.Crypto.Credentials;\nnamespace Acme.App;\npublic class User {\n    bool Login() { return Creds.VerifyCredentials(); }\n}\n",
            ),
        ],
        question,
        "Crypto/Credentials.cs",
        "Decoy/Credentials.cs",
    );

    assert_imported_implementation_wins(
        "cppsystemincluderesolution",
        &[
            (
                "include/acme/crypto.h",
                "#pragma once\nnamespace acme {\n// Verify user credentials for authentication.\ninline bool verifyCredentials() { return true; }\n}\n",
            ),
            (
                "include/acme/decoy.h",
                "#pragma once\nnamespace acme {\n// Verify user credentials for authentication.\ninline bool verifyCredentials() { return true; }\n}\n",
            ),
            (
                "app/user.cpp",
                "#include <acme/crypto.h>\nbool login() { return acme::verifyCredentials(); }\n",
            ),
        ],
        question,
        "include/acme/crypto.h",
        "include/acme/decoy.h",
    );

    assert_imported_implementation_wins(
        "cpptransitiveincluderesolution",
        &[
            (
                "include/acme/detail.h",
                "#pragma once\nnamespace acme {\n// Verify user credentials for authentication.\ninline bool verifyCredentials() { return true; }\n}\n",
            ),
            (
                "include/acme/decoy.h",
                "#pragma once\nnamespace acme {\n// Verify user credentials for authentication.\ninline bool verifyCredentials() { return true; }\n}\n",
            ),
            (
                "include/acme/public.h",
                "#pragma once\n#include <acme/detail.h>\n",
            ),
            (
                "app/user.cpp",
                "#include <acme/public.h>\nbool login() { return acme::verifyCredentials(); }\n",
            ),
        ],
        question,
        "include/acme/detail.h",
        "include/acme/decoy.h",
    );

    assert_imported_implementation_wins(
        "cpptypeincluderesolution",
        &[
            (
                "include/acme/crypto.h",
                "#pragma once\nnamespace acme {\n// Verify user credentials for authentication.\nclass Credentials { public: bool verify(); };\n}\n",
            ),
            (
                "include/acme/decoy.h",
                "#pragma once\nnamespace acme {\n// Verify user credentials for authentication.\nclass Credentials { public: bool verify(); };\n}\n",
            ),
            (
                "app/user.cpp",
                "#include <acme/crypto.h>\nbool login() { acme::Credentials credentials; return credentials.verify(); }\n",
            ),
        ],
        question,
        "include/acme/crypto.h",
        "include/acme/decoy.h",
    );

    assert_imported_implementation_wins(
        "tsnamespaceresolution",
        &[
            (
                "src/crypto.ts",
                "// Verify user credentials for authentication.\nexport function verifyCredentials() { return true }\n",
            ),
            (
                "src/decoy.ts",
                "// Verify user credentials for authentication.\nexport function verifyCredentials() { return true }\n",
            ),
            (
                "src/user.ts",
                "import * as crypto from './crypto';\nexport function login() { return crypto.verifyCredentials() }\n",
            ),
        ],
        question,
        "src/crypto.ts",
        "src/decoy.ts",
    );

    assert_imported_implementation_wins(
        "vueembeddedresolution",
        &[
            (
                "src/crypto.ts",
                "// Verify user credentials for authentication.\nexport function verifyCredentials() { return true }\n",
            ),
            (
                "src/decoy.ts",
                "// Verify user credentials for authentication.\nexport function verifyCredentials() { return true }\n",
            ),
            (
                "src/User.vue",
                "<template><div /></template>\n<script lang=\"ts\">\nimport { verifyCredentials } from './crypto'\nexport function login() { return verifyCredentials() }\n</script>\n",
            ),
        ],
        question,
        "src/crypto.ts",
        "src/decoy.ts",
    );
}

#[test]
fn ask_follows_python_barrels_and_typescript_paths_and_defaults() {
    let question = "where are user credentials verified";
    assert_imported_implementation_wins(
        "pythonbarrelreexport",
        &[
            (
                "acme/impl.py",
                "# Verify user credentials for authentication.\ndef verify_credentials(): return True\n",
            ),
            (
                "acme/decoy.py",
                "# Verify user credentials for authentication.\ndef verify_credentials(): return True\n",
            ),
            ("acme/__init__.py", "from .impl import verify_credentials\n"),
            (
                "user.py",
                "from acme import verify_credentials\ndef login(): return verify_credentials()\n",
            ),
        ],
        question,
        "acme/impl.py",
        "acme/decoy.py",
    );

    assert_imported_implementation_wins(
        "pythonwildcardbarrelreexport",
        &[
            (
                "acme/impl.py",
                "# Verify user credentials for authentication.\ndef verify_credentials(): return True\n",
            ),
            (
                "acme/decoy.py",
                "# Verify user credentials for authentication.\ndef verify_credentials(): return True\n",
            ),
            ("acme/__init__.py", "from .impl import *\n"),
            (
                "user.py",
                "from acme import verify_credentials\ndef login(): return verify_credentials()\n",
            ),
        ],
        question,
        "acme/impl.py",
        "acme/decoy.py",
    );

    assert_imported_implementation_wins(
        "typescripttsconfigpath",
        &[
            (
                "tsconfig.json",
                r#"{"compilerOptions":{"paths":{"@app/*":["src/*"]}}}
"#,
            ),
            (
                "src/crypto.ts",
                "// Verify user credentials for authentication.\nexport function verifyCredentials() { return true }\n",
            ),
            (
                "src/decoy.ts",
                "// Verify user credentials for authentication.\nexport function verifyCredentials() { return true }\n",
            ),
            (
                "user.ts",
                "import { verifyCredentials } from '@app/crypto'\nexport function login() { return verifyCredentials() }\n",
            ),
        ],
        question,
        "src/crypto.ts",
        "src/decoy.ts",
    );

    assert_imported_implementation_wins(
        "typescriptdefaultimport",
        &[
            (
                "src/crypto.ts",
                "// Verify user credentials for authentication.\nexport default function verifyCredentials() { return true }\n",
            ),
            (
                "src/decoy.ts",
                "// Verify user credentials for authentication.\nexport default function verifyCredentials() { return true }\n",
            ),
            (
                "src/user.ts",
                "import verifyCredentials from './crypto'\nexport function login() { return verifyCredentials() }\n",
            ),
        ],
        question,
        "src/crypto.ts",
        "src/decoy.ts",
    );
}

#[test]
fn ask_uses_typescript_dynamic_imports() {
    assert_imported_implementation_wins(
        "typescriptdynamicnamespace",
        &[
            (
                "src/crypto.ts",
                "// Verify user credentials for authentication.\nexport function verifyCredentials() { return true }\n",
            ),
            (
                "src/decoy.ts",
                "// Verify user credentials for authentication.\nexport function verifyCredentials() { return true }\n",
            ),
            (
                "src/user.ts",
                "export async function login() { const crypto = await import('./crypto'); return crypto.verifyCredentials() }\n",
            ),
        ],
        "where are user credentials verified",
        "src/crypto.ts",
        "src/decoy.ts",
    );
}

fn write_files(repo: &Path, files: &[(&str, &str)]) {
    for (path, source) in files {
        let path = repo.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
}

fn assert_has_symbol(hits: &Value, path: &str, name: &str, kind: &str, parent: Option<&str>) {
    let results = hits["results"].as_array().unwrap();
    assert!(
        results.iter().any(|hit| {
            hit["path"] == path
                && hit["name"] == name
                && hit["kind"] == kind
                && (parent.is_none() && hit["parent"].is_null()
                    || parent.is_some_and(|parent| hit["parent"] == parent))
        }),
        "missing {path} {name} {kind} {parent:?}: {results:?}"
    );
}

#[test]
fn ask_rewards_multiple_query_concepts_in_one_identifier() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("compoundidentifierranking");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init"]);
    write_files(
        &repo,
        &[
            (
                "specific.py",
                "# Create user objects.\ndef create_user_object():\n    pass\n",
            ),
            (
                "generic.py",
                "# Create user objects.\ndef create():\n    pass\n",
            ),
        ],
    );
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "where are user objects created"]);
    assert_eq!(hits["results"][0]["path"], "specific.py", "{hits:?}");
    assert_eq!(hits["results"][0]["name"], "create_user_object", "{hits:?}");
    run(&["stop"]);
}

#[test]
fn ask_demotes_build_scripts_without_build_intent() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("buildscriptdemotion");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init"]);
    write_files(
        &repo,
        &[
            (
                "src/settings.py",
                "# Copy serialization settings.\ndef copy_settings():\n    pass\n",
            ),
            (
                "Build/package.py",
                "# Copy serialization settings.\ndef copy_settings():\n    pass\n",
            ),
        ],
    );
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "where are serialization settings copied"]);
    assert_eq!(hits["results"][0]["path"], "src/settings.py", "{hits:?}");
    run(&["stop"]);
}

#[test]
fn ask_uses_cpp_template_documentation_over_doc_tooling() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("cppdocevidence");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init"]);
    write_files(
        &repo,
        &[
            (
                "include/acme/format.h",
                "#pragma once\nnamespace acme {\n/** Formats arguments according to specifications and returns the result as a string. */\ntemplate <typename... T>\nauto format(format_string<T...> fmt, T&&... args) -> std::string {\n  return vformat(fmt, args...);\n}\n}\n",
            ),
            (
                "support/python/mkdocstrings_handlers/cxx/__init__.py",
                "def render(node):\n    return str(node)\ndef render_decl(node):\n    return str(node)\n",
            ),
        ],
    );
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&["ask", "how are format arguments rendered into a string"]);
    assert_eq!(
        hits["results"][0]["path"], "include/acme/format.h",
        "{hits:?}"
    );
    assert_eq!(hits["results"][0]["name"], "format", "{hits:?}");
    run(&["stop"]);
}

#[test]
fn ask_demotes_dotnet_test_names_and_deduplicates_partial_types() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("dotnetpartial");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init"]);
    write_files(
        &repo,
        &[
            (
                "Src/Product/Widget.cs",
                "namespace Product;\n// Write JSON values as output text.\npublic partial class Widget {\n    // Write JSON values as output text.\n    public void WriteValue() {}\n}\n",
            ),
            (
                "Src/Product/Widget.Async.cs",
                "namespace Product;\n// Write JSON values as output text.\npublic partial class Widget {\n    public System.Threading.Tasks.Task WriteValueAsync() { return null; }\n}\n",
            ),
            (
                "Src/Product.Tests/WidgetTests.cs",
                "namespace Product.Tests;\n// Write JSON values as output text.\npublic class WidgetTests {\n    // Write JSON values as output text.\n    public void WriteValue() {}\n}\n",
            ),
        ],
    );
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let hits = run(&[
        "ask",
        "where are JSON values written as output text",
        "--limit",
        "10",
    ]);
    let results = hits["results"].as_array().unwrap();
    assert!(
        results
            .iter()
            .take(5)
            .all(|hit| !hit["path"].as_str().unwrap().contains(".Tests")),
        "{results:?}"
    );
    assert_eq!(
        results
            .iter()
            .filter(|hit| hit["kind"] == "class" && hit["name"] == "Widget")
            .count(),
        1,
        "{results:?}"
    );
    assert!(
        results
            .iter()
            .take(5)
            .any(|hit| { hit["path"] == "Src/Product/Widget.cs" && hit["name"] == "WriteValue" }),
        "{results:?}"
    );
    run(&["stop"]);
}

#[test]
fn extraction_golden_cases_cover_wave_one_correctness() {
    let s = Sandbox(tempfile::tempdir().unwrap());
    let repo = s.0.path().join("extractiongold");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init"]);
    write_files(
        &repo,
        &[
            (
                "include/acme/widget.h",
                r#"#pragma once
class ForwardOnly;
namespace acme {
class ACME_API Widget {
 public:
  void render();
};
inline void acme::Widget::render() {}
class ACME_SO_VISIBILITY("default") MacroError : public std::runtime_error {};
}
"#,
            ),
            (
                "include/acme/plain.h",
                "#pragma once\nstruct plain_config { int std; };\nint plain_render(int value);\n",
            ),
            (
                "widget.rb",
                "class Ui::Widget\n  attr_reader :name, :title\n  attr_writer :enabled\n  attr_accessor :count\nend\n",
            ),
            (
                "src/Credentials.php",
                "<?php\nnamespace Acme\\Crypto;\nclass Credentials {}\n",
            ),
            (
                "sample.go",
                "package sample\nconst Answer = 42\nvar DefaultName = \"widget\"\ntype Widget struct{}\nfunc (Widget) Render() {}\n",
            ),
            (
                "sample.kt",
                "package com.acme\ninterface Runner { fun run() }\ntypealias Name = String\nconst val answer = 42\n",
            ),
            (
                "sample.dart",
                "mixin Walker { void walk() {} }\nclass Widget {\n  Widget();\n  String get name => 'x';\n}\n",
            ),
            (
                "sample.swift",
                "protocol Runner {\n  func run()\n  var enabled: Bool { get }\n}\nstruct Widget {\n  func render() {}\n}\n",
            ),
        ],
    );
    let run = |args: &[&str]| s.run(&repo, args, true);
    run(&["start"]);
    run(&["add"]);
    run(&["index"]);
    let cpp = run(&["search", "", "--lang", "cpp", "--limit", "50"]);
    assert_has_symbol(
        &cpp,
        "include/acme/widget.h",
        "Widget",
        "class",
        Some("acme"),
    );
    assert_has_symbol(
        &cpp,
        "include/acme/widget.h",
        "render",
        "method",
        Some("acme.Widget"),
    );
    assert_eq!(
        cpp["results"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|hit| hit["name"] == "render")
            .count(),
        1,
        "{cpp:?}"
    );
    assert_has_symbol(
        &cpp,
        "include/acme/widget.h",
        "MacroError",
        "class",
        Some("acme"),
    );
    assert_eq!(
        run(&["search", "ForwardOnly", "--lang", "cpp"])["results"],
        serde_json::json!([])
    );
    let c = run(&["search", "", "--lang", "c", "--limit", "50"]);
    assert_has_symbol(&c, "include/acme/plain.h", "plain_render", "function", None);
    let ruby = run(&["search", "", "--lang", "ruby", "--limit", "50"]);
    assert_has_symbol(&ruby, "widget.rb", "Widget", "class", Some("Ui"));
    assert_has_symbol(&ruby, "widget.rb", "name", "method", Some("Ui.Widget"));
    assert_has_symbol(&ruby, "widget.rb", "enabled=", "method", Some("Ui.Widget"));
    assert_has_symbol(&ruby, "widget.rb", "count=", "method", Some("Ui.Widget"));
    let php = run(&["search", "", "--lang", "php", "--limit", "50"]);
    assert_has_symbol(
        &php,
        "src/Credentials.php",
        "Credentials",
        "class",
        Some("Acme.Crypto"),
    );
    let go = run(&["search", "", "--lang", "go", "--limit", "50"]);
    assert_has_symbol(&go, "sample.go", "Answer", "constant", None);
    assert_has_symbol(&go, "sample.go", "DefaultName", "variable", None);
    assert_has_symbol(&go, "sample.go", "Widget", "struct", None);
    assert_has_symbol(&go, "sample.go", "Render", "method", Some("Widget"));
    let kotlin = run(&["search", "", "--lang", "kotlin", "--limit", "50"]);
    assert_has_symbol(&kotlin, "sample.kt", "Runner", "interface", None);
    assert_has_symbol(&kotlin, "sample.kt", "run", "method", Some("Runner"));
    assert_has_symbol(&kotlin, "sample.kt", "Name", "type_alias", None);
    assert_has_symbol(&kotlin, "sample.kt", "answer", "constant", None);
    let dart = run(&["search", "", "--lang", "dart", "--limit", "50"]);
    assert_has_symbol(&dart, "sample.dart", "Walker", "interface", None);
    assert_has_symbol(&dart, "sample.dart", "walk", "method", Some("Walker"));
    assert_has_symbol(
        &dart,
        "sample.dart",
        "Widget",
        "constructor",
        Some("Widget"),
    );
    assert_has_symbol(&dart, "sample.dart", "name", "method", Some("Widget"));
    let swift = run(&["search", "", "--lang", "swift", "--limit", "50"]);
    assert_has_symbol(&swift, "sample.swift", "Runner", "interface", None);
    assert_has_symbol(&swift, "sample.swift", "run", "method", Some("Runner"));
    assert_has_symbol(
        &swift,
        "sample.swift",
        "enabled",
        "property",
        Some("Runner"),
    );
    assert_has_symbol(&swift, "sample.swift", "Widget", "struct", None);
    assert_has_symbol(&swift, "sample.swift", "render", "method", Some("Widget"));
    run(&["stop"]);
}

#[test]
fn ask_uses_python_src_layout_and_plain_module_usage() {
    assert_imported_implementation_wins(
        "pythonsrclayout",
        &[
            (
                "src/acme/impl.py",
                "# Verify user credentials for authentication.\ndef verify_credentials(): return True\n",
            ),
            (
                "src/acme/decoy.py",
                "# Verify user credentials for authentication.\ndef verify_credentials(): return True\n",
            ),
            (
                "src/acme/user.py",
                "import acme.impl\ndef login(): return acme.impl.verify_credentials()\n",
            ),
        ],
        "where are user credentials verified",
        "src/acme/impl.py",
        "src/acme/decoy.py",
    );
}

#[test]
fn ask_uses_typescript_reexports_and_commonjs_dependencies() {
    assert_imported_implementation_wins(
        "typescriptreexportbarrel",
        &[
            (
                "src/impl.ts",
                "// Verify user credentials for authentication.\nexport function verifyCredentials() { return true }\n",
            ),
            (
                "src/decoy.ts",
                "// Verify user credentials for authentication.\nexport function verifyCredentials() { return true }\n",
            ),
            ("src/index.ts", "export * from './impl'\n"),
            (
                "src/user.ts",
                "import { verifyCredentials } from './index'\nexport function login() { return verifyCredentials() }\n",
            ),
        ],
        "where are user credentials verified",
        "src/impl.ts",
        "src/decoy.ts",
    );
    assert_imported_implementation_wins(
        "typescriptcjsnamespace",
        &[
            (
                "src/impl.js",
                "// Verify user credentials for authentication.\nfunction verifyCredentials() { return true }\nmodule.exports = { verifyCredentials }\n",
            ),
            (
                "src/decoy.js",
                "// Verify user credentials for authentication.\nfunction verifyCredentials() { return true }\nmodule.exports = { verifyCredentials }\n",
            ),
            (
                "src/user.js",
                "const crypto = require('./impl')\nfunction login() { return crypto.verifyCredentials() }\n",
            ),
        ],
        "where are user credentials verified",
        "src/impl.js",
        "src/decoy.js",
    );
}

#[test]
fn ask_uses_rust_workspace_crate_dependencies() {
    assert_imported_implementation_wins(
        "rustworkspacecrates",
        &[
            (
                "crates/crypto/src/lib.rs",
                "// Verify user credentials for authentication.\npub fn verify_credentials() -> bool { true }\n",
            ),
            (
                "crates/decoy/src/lib.rs",
                "// Verify user credentials for authentication.\npub fn verify_credentials() -> bool { true }\n",
            ),
            (
                "crates/app/src/lib.rs",
                "use crypto::verify_credentials;\npub fn login() -> bool { verify_credentials() }\n",
            ),
        ],
        "where are user credentials verified",
        "crates/crypto/src/lib.rs",
        "crates/decoy/src/lib.rs",
    );

    assert_imported_implementation_wins(
        "rustwildcardreexport",
        &[
            (
                "src/crypto.rs",
                "// Verify user credentials for authentication.\npub fn verify_credentials() -> bool { true }\n",
            ),
            (
                "src/decoy.rs",
                "// Verify user credentials for authentication.\npub fn verify_credentials() -> bool { true }\n",
            ),
            ("src/lib.rs", "pub use crate::crypto::*;\n"),
            (
                "src/user.rs",
                "use crate::verify_credentials;\npub fn login() -> bool { verify_credentials() }\n",
            ),
        ],
        "where are user credentials verified",
        "src/crypto.rs",
        "src/decoy.rs",
    );
}
