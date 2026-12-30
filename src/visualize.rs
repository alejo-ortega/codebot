use super::*;
use anyhow::Context;
use rusqlite::Connection;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::Path,
};
use tiny_http::{Header, Method, Response, Server};

pub fn snapshot(db: &Connection, root: &str, indexed: i64) -> Result<Value> {
    let mut ids = BTreeMap::new();
    let mut files = Vec::new();
    let mut dependency_files = Vec::new();
    let mut stmt = db.prepare("SELECT path,language FROM files WHERE root=? ORDER BY path")?;
    let mut rows = stmt.query([root])?;
    while let Some(r) = rows.next()? {
        let path: String = r.get(0)?;
        let language: String = r.get(1)?;
        ids.insert(path.clone(), files.len());
        dependency_files.push(crate::dependencies::FileRow {
            path: path.clone(),
            language: language.clone(),
        });
        files.push(json!({"path":path,"lang":language,"symbols":[]}));
    }
    let mut stmt = db.prepare(
        "SELECT path,qualified,kind,start,end FROM definitions
         WHERE root=? ORDER BY path,start,qualified",
    )?;
    let mut rows = stmt.query([root])?;
    while let Some(r) = rows.next()? {
        let id = ids[&r.get::<_, String>(0)?];
        files[id]["symbols"].as_array_mut().unwrap().push(json!([
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?
        ]));
    }
    let mut fact_stmt = db.prepare(
        "SELECT files.path,files.language,facts.kind,facts.specifier,facts.leaf,facts.alias,facts.qualifier,facts.flags FROM facts JOIN files USING(object) WHERE files.root=?",
    )?;
    let dependency_facts: Vec<crate::dependencies::FactRow> = fact_stmt
        .query_map([root], |row| {
            Ok(crate::dependencies::FactRow {
                path: row.get::<_, String>(0)?,
                language: row.get::<_, String>(1)?,
                kind: row.get::<_, String>(2)?,
                specifier: row.get::<_, String>(3)?,
                leaf: row.get::<_, String>(4)?,
                alias: row.get::<_, String>(5)?,
                qualifier: row.get::<_, String>(6)?,
                flags: row.get::<_, String>(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let tsconfig = crate::dependencies::load_tsconfig(root);
    let mut edges = BTreeSet::new();
    for edge in crate::dependencies::resolve(&dependency_files, &dependency_facts, &tsconfig) {
        if edge.from == edge.to {
            continue;
        }
        if let (Some(from), Some(to)) = (ids.get(&edge.from), ids.get(&edge.to)) {
            edges.insert((*from, *to));
        }
    }
    let name = Path::new(root)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let repo = crate::repository::git(Path::new(root), &["remote", "get-url", "origin"])
        .ok()
        .and_then(|url| {
            let (_, slug) = url
                .trim()
                .trim_end_matches(".git")
                .split_once("github.com/")?;
            slug.split('/')
                .all(|s| {
                    s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
                })
                .then(|| slug.to_owned())
        })
        .unwrap_or_else(|| name.to_string());
    Ok(json!({"repo":repo,"indexed":indexed,"files":files,"edges":edges}))
}

fn open_browser(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut launcher = std::process::Command::new("open");
    #[cfg(windows)]
    let mut launcher = {
        let mut cmd = std::process::Command::new("rundll32.exe");
        cmd.arg("url.dll,FileProtocolHandler");
        cmd
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut launcher = std::process::Command::new("xdg-open");
    // Reap the launcher without blocking the HTTP listener.
    let mut child = launcher
        .arg(url)
        .stdout(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        if !child.wait().is_ok_and(|status| status.success()) {
            eprintln!("Could not launch browser. Open the printed URL manually.");
        }
    });
    Ok(())
}

fn data(mut reply: Value) -> Result<Value> {
    ensure!(
        reply["ok"] == true,
        "{}",
        reply["error"]["message"]
            .as_str()
            .unwrap_or("Restart codebot and reindex")
    );
    Ok(reply["data"].take())
}

#[derive(Serialize)]
struct Checkout {
    repository: String,
    root: String,
    current: bool,
}

fn catalog(no_refresh: bool) -> Result<Vec<Checkout>> {
    let current = repository::identity(&env::current_dir()?).ok();
    let list = data(server::request(Command::List)?)?;
    let mut entries = Vec::new();
    for (label, trees) in repository::groups(list.as_array().context("Invalid repository list")?) {
        for row in trees {
            let root = row["root"].as_str().context("Invalid checkout")?;
            let current = current
                .as_ref()
                .is_some_and(|(id, path)| id == &row["project"] && path == root);
            if !row["indexed_at"].is_null() || (current && !no_refresh) {
                entries.push(Checkout {
                    repository: label.into(),
                    root: root.into(),
                    current,
                });
            }
        }
    }
    ensure!(
        !entries.is_empty(),
        "INDEX_MISSING: run codebot index in a registered checkout"
    );
    Ok(entries)
}

fn query(tree: &Checkout, no_refresh: bool, body: Option<&mut dyn Read>) -> Result<Value> {
    let command = if let Some(body) = body {
        let mut question = String::new();
        body.take(4097).read_to_string(&mut question)?;
        ensure!(
            !question.trim().is_empty() && question.len() <= 4096,
            "Enter a question of up to 4096 bytes"
        );
        Command::Ask {
            question,
            no_refresh: true,
            lang: vec![],
            kind: vec![],
            limit: 5,
            source: false,
            full: false,
            budget: 1500,
        }
    } else {
        Command::Visualize {
            port: 0,
            no_open: true,
            no_refresh,
        }
    };
    data(server::request_at(tree.root.clone().into(), command)?)
}

pub fn serve(port: u16, no_open: bool, no_refresh: bool, json: bool) -> Result<()> {
    let trees = catalog(no_refresh)?;
    let default = trees.iter().position(|t| t.current).unwrap_or(0);
    let list = serde_json::to_vec(&trees)?;
    let server = Server::http(("127.0.0.1", port)).map_err(|e| anyhow::anyhow!("{e}"))?;
    let host = server.server_addr().to_string();
    let url = format!("http://{host}/");
    if json {
        println!("{}", response(Ok(json!({"url":url}))))
    } else {
        println!("{url}  (Ctrl+C to stop)")
    };
    std::io::stdout().flush().context("Print visualizer URL")?;
    if !no_open && let Err(err) = open_browser(&url) {
        eprintln!("Could not launch browser: {err}");
    }
    for mut request in server.incoming_requests() {
        let host_ok = request
            .headers()
            .iter()
            .any(|h| h.field.equiv("Host") && h.value.as_str() == host);
        let valid = host_ok && request.method() == &Method::Get;
        let ask = host_ok
            && request.method() == &Method::Post
            && request
                .headers()
                .iter()
                .any(|h| h.field.equiv("Origin") && h.value.as_str() == url.trim_end_matches('/'));
        let (path, tree) = match request.url().split_once("?tree=") {
            Some((path, id)) => (path, id.parse::<usize>().ok().and_then(|i| trees.get(i))),
            None => (request.url(), trees.get(default)),
        };
        let payload;
        let mut status = 200;
        let (mime, body): (&str, &[u8]) = match (path, tree) {
            ("/", Some(_)) if valid => ("text/html", include_bytes!("../web/dist/index.html")),
            ("/app.js", _) if valid => ("text/javascript", include_bytes!("../web/dist/app.js")),
            ("/app.css", _) if valid => ("text/css", include_bytes!("../web/dist/app.css")),
            ("/licenses", _) if valid => ("text/plain", include_bytes!("../web/THIRD-PARTY.txt")),
            ("/repositories.json", _) if valid => ("application/json", &list),
            (_, Some(tree)) if (valid && path == "/graph.json") || (ask && path == "/ask") => {
                let result = query(tree, no_refresh, ask.then(|| request.as_reader()));
                payload = serde_json::to_vec(&result.unwrap_or_else(|e| {
                    status = 400;
                    json!({"error":e.to_string()})
                }))?;
                ("application/json", &payload)
            }
            _ => {
                let _ = request.respond(Response::empty(404));
                continue;
            }
        };
        let mut res = Response::new(status.into(), vec![], body, Some(body.len()), None);
        for (k, v) in [
            ("Content-Type", mime),
            ("Cache-Control", "no-store"),
            ("Cross-Origin-Resource-Policy", "same-origin"),
            ("X-Content-Type-Options", "nosniff"),
            (
                "Content-Security-Policy",
                "default-src 'self'; worker-src 'self' blob:; font-src 'self' data:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'",
            ),
        ] {
            res.add_header(Header::from_bytes(k, v).unwrap());
        }
        let _ = request.respond(res);
    }
    Ok(())
}
