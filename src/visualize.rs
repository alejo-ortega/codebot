use super::*;
use anyhow::Context;
use rusqlite::Connection;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Component, Path},
};
use tiny_http::{Header, Method, Response, Server};

fn normalize(path: &Path) -> Option<String> {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(s) => result.push(s),
            Component::CurDir => (),
            Component::ParentDir if result.pop() => (),
            _ => return None,
        }
    }
    // Git stores slash-separated paths on every platform.
    Some(
        result
            .iter()
            .map(|part| part.to_str())
            .collect::<Option<Vec<_>>>()?
            .join("/"),
    )
}

fn resolve(
    files: &BTreeMap<String, usize>,
    config: &Value,
    from: &str,
    spec: &str,
) -> Option<usize> {
    let mut options = Vec::new();
    if spec.starts_with('.') {
        options.push(Path::new(from).parent()?.join(spec))
    } else {
        let base = Path::new(config["baseUrl"].as_str().unwrap_or("."));
        if let Some(aliases) = config["paths"].as_object() {
            let mut entries = aliases.iter().collect::<Vec<_>>();
            entries.sort_by_key(|(k, _)| (k.contains('*'), std::cmp::Reverse(k.len())));
            for (pattern, targets) in entries {
                let capture = if let Some((prefix, suffix)) = pattern.split_once('*') {
                    let Some(rest) = spec
                        .strip_prefix(prefix)
                        .and_then(|s| s.strip_suffix(suffix))
                    else {
                        continue;
                    };
                    rest
                } else if spec == pattern {
                    ""
                } else {
                    continue;
                };
                if let Some(paths) = targets.as_array() {
                    options.extend(
                        paths
                            .iter()
                            .filter_map(Value::as_str)
                            .map(|p| base.join(p.replace('*', capture))),
                    );
                }
                break;
            }
        }
        if config["baseUrl"].is_string() {
            options.push(base.join(spec))
        }
    }
    for option in options {
        let Some(p) = normalize(&option) else {
            continue;
        };
        if let Some(id) = files.get(&p) {
            return Some(*id);
        }
        // TypeScript projects often spell imports with the emitted JS extension.
        for (ext, replacements) in [
            (".js", &[".ts", ".tsx"][..]),
            (".mjs", &[".mts"][..]),
            (".cjs", &[".cts"][..]),
        ] {
            if let Some(stem) = p.strip_suffix(ext) {
                for replacement in replacements {
                    if let Some(id) = files.get(&format!("{stem}{replacement}")) {
                        return Some(*id);
                    }
                }
            }
        }
        for prefix in [&p, &format!("{p}/index")] {
            for ext in ["ts", "tsx", "js", "jsx", "mts", "cts", "mjs", "cjs", "d.ts"] {
                if let Some(id) = files.get(&format!("{prefix}.{ext}")) {
                    return Some(*id);
                }
            }
        }
    }
    None
}

pub fn snapshot(db: &Connection, root: &str, indexed: i64) -> Result<Value> {
    let mut ids = BTreeMap::new();
    let mut files = Vec::new();
    let mut stmt = db.prepare("SELECT path,language FROM files WHERE root=? ORDER BY path")?;
    let mut rows = stmt.query([root])?;
    while let Some(r) = rows.next()? {
        let path: String = r.get(0)?;
        ids.insert(path.clone(), files.len());
        files.push(json!({"path":path,"lang":r.get::<_,String>(1)?,"symbols":[]}));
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
    let config_path = Path::new(root).canonicalize()?.join("tsconfig.json");
    let config: Value = if ids.contains_key("tsconfig.json")
        && config_path.canonicalize().is_ok_and(|p| p == config_path)
    {
        std::fs::read(config_path)
            .ok()
            .and_then(|s| serde_json::from_slice(&s).ok())
            .unwrap_or_default()
    } else {
        Value::Null
    };
    let mut edges = BTreeSet::new();
    let mut stmt =
        db.prepare("SELECT path,specifier FROM files JOIN imports USING(object) WHERE root=?")?;
    let mut rows = stmt.query([root])?;
    while let Some(r) = rows.next()? {
        let from: String = r.get(0)?;
        if let Some(to) = resolve(
            &ids,
            &config["compilerOptions"],
            &from,
            &r.get::<_, String>(1)?,
        ) {
            edges.insert((ids[&from], to));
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

pub fn serve(port: u16, no_open: bool, no_refresh: bool, json: bool) -> Result<()> {
    let mut reply = server::request(Command::Visualize {
        port,
        no_open,
        no_refresh,
    })?;
    ensure!(
        reply["ok"] == true,
        "{}",
        reply["error"]["message"]
            .as_str()
            .unwrap_or("Restart codebot and reindex")
    );
    let data = serde_json::to_vec(&reply["data"].take())?;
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
    for request in server.incoming_requests() {
        let valid = request.method() == &Method::Get
            && request
                .headers()
                .iter()
                .any(|h| h.field.equiv("Host") && h.value.as_str() == host);
        let (mime, body): (&str, &[u8]) = match request.url() {
            "/" if valid => ("text/html", include_bytes!("../web/dist/index.html")),
            "/app.js" if valid => ("text/javascript", include_bytes!("../web/dist/app.js")),
            "/app.css" if valid => ("text/css", include_bytes!("../web/dist/app.css")),
            "/licenses" if valid => ("text/plain", include_bytes!("../web/THIRD-PARTY.txt")),
            "/graph.json" if valid => ("application/json", &data),
            _ => {
                let _ = request.respond(Response::empty(404));
                continue;
            }
        };
        let mut res = Response::new(200.into(), vec![], body, Some(body.len()), None);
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
