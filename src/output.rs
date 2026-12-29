use super::*;
fn compact_ask(data: &Value) -> Option<String> {
    let results = data.get("results")?.as_array()?;
    let terms = data.get("terms")?.as_array()?;
    let mut out = String::new();
    let terms: Vec<&str> = terms.iter().filter_map(Value::as_str).collect();
    if !terms.is_empty() {
        let _ = writeln!(out, "terms: {}", terms.join(" "));
    }
    if results.is_empty() {
        out.push_str(
            "no ranked definitions
",
        );
    }
    for (index, hit) in results.iter().enumerate() {
        let path = hit.get("path")?.as_str()?;
        let start = hit.get("start_line")?.as_i64()?;
        let end = hit.get("end_line")?.as_i64()?;
        let kind = hit.get("kind")?.as_str()?;
        let name = hit.get("name")?.as_str()?;
        let (path, kind, name) = (safe(path), safe(kind), safe(name));
        let _ = write!(out, "{} {path}:{start}-{end} {kind} {name}", index + 1);
        if let Some(evidence) = hit.get("evidence") {
            if evidence.get("complete").and_then(Value::as_bool) == Some(true) {
                out.push_str(" [complete]");
            } else if evidence.get("truncated").and_then(Value::as_bool) == Some(true) {
                out.push_str(" [truncated]");
            }
        }
        out.push('\n');
        if let Some(related) = hit.get("related").and_then(Value::as_array) {
            for child in related {
                if let (Some(path), Some(start), Some(end), Some(kind), Some(name)) = (
                    child.get("path").and_then(Value::as_str),
                    child.get("start_line").and_then(Value::as_i64),
                    child.get("end_line").and_then(Value::as_i64),
                    child.get("kind").and_then(Value::as_str),
                    child.get("name").and_then(Value::as_str),
                ) {
                    let (path, kind, name) = (safe(path), safe(kind), safe(name));
                    let _ = write!(out, "  related {path}:{start}-{end} {kind} {name}");
                    if let Some(evidence) = child.get("evidence") {
                        if evidence.get("complete").and_then(Value::as_bool) == Some(true) {
                            out.push_str(" [complete]");
                        } else if evidence.get("truncated").and_then(Value::as_bool) == Some(true) {
                            out.push_str(" [truncated]");
                        }
                    }
                    out.push('\n');
                    if let Some(text) = child
                        .get("evidence")
                        .and_then(|evidence| evidence.get("text"))
                        .and_then(Value::as_str)
                    {
                        for line in text.lines() {
                            let _ = writeln!(out, "    {line}");
                        }
                    }
                }
            }
        }
        if let Some(text) = hit
            .get("evidence")
            .and_then(|evidence| evidence.get("text"))
            .and_then(Value::as_str)
        {
            out.push_str(text);
            if !text.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    if data.get("truncated").and_then(Value::as_bool) == Some(true) {
        out.push_str(
            "… additional ranked results omitted
",
        );
    }
    Some(out)
}

fn compact_search(data: &Value) -> Option<String> {
    let results = data.get("results")?.as_array()?;
    data.get("indexed_at")?;
    let mut out = String::new();
    if results.is_empty() {
        out.push_str("no matching definitions\n");
    }
    for hit in results {
        let path = hit.get("path")?.as_str()?;
        let start = hit.get("start_line")?.as_i64()?;
        let end = hit.get("end_line")?.as_i64()?;
        let path = safe(path);
        let _ = write!(out, "{path}:{start}-{end}");
        if let Some(name) = hit
            .get("qualified_name")
            .or_else(|| hit.get("name"))
            .and_then(Value::as_str)
        {
            let kind = hit
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("definition");
            let _ = write!(out, " {} {}", safe(kind), safe(name));
        }
        out.push('\n');
    }
    if data.get("truncated").and_then(Value::as_bool) == Some(true) {
        out.push_str("… additional matches omitted\n");
    }
    Some(out)
}

pub fn safe(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_control() {
            out.extend(c.escape_default())
        } else {
            out.push(c)
        }
    }
    out
}

fn display(value: &Value) -> String {
    match value {
        Value::String(s) => safe(s),
        Value::Null => "never".into(),
        Value::Array(a) => a.iter().map(display).collect::<Vec<_>>().join(", "),
        _ => value.to_string(),
    }
}

pub fn count(value: &Value, noun: &str) -> String {
    format!("{value} {noun}{}", if value == 1 { "" } else { "s" })
}

fn label(key: &str) -> String {
    match key {
        "pid" => "PID".into(),
        "git" => "Git".into(),
        "git_version" => "Git version".into(),
        "indexed_at" => "Indexed (Unix)".into(),
        _ => {
            let mut label = key.replace('_', " ");
            label[..1].make_ascii_uppercase();
            label
        }
    }
}

pub fn render(data: &Value) -> String {
    if let Some(text) = data.as_str() {
        return format!("{text}\n");
    }
    if let Some(text) = compact_ask(data).or_else(|| compact_search(data)) {
        return text;
    }
    let mut out = String::new();
    if let Some(rows) = data.as_array() {
        if rows.is_empty() {
            return "No repositories found. Use codebot add PATH to register a checkout.\n".into();
        }
        if rows[0].get("project").is_some() {
            let width = rows
                .iter()
                .map(|row| display(&row["root"]).chars().count())
                .max()
                .unwrap();
            for (label, trees) in repository::groups(rows) {
                if !out.is_empty() {
                    out.push('\n');
                }
                if trees[0]["root"] != label {
                    let _ = writeln!(out, "{}", safe(label));
                }
                for (i, row) in trees.iter().enumerate() {
                    let branch = if row["root"] == label {
                        ""
                    } else if i + 1 == trees.len() {
                        "  └─ "
                    } else {
                        "  ├─ "
                    };
                    let root = format!("{branch}{}", display(&row["root"]));
                    let status = if row["indexed_at"].is_null() {
                        "not indexed".into()
                    } else {
                        format!("indexed {}", row["indexed_at"])
                    };
                    let _ = writeln!(out, "{root:<width$}  {status}", width = width + 5);
                }
            }
            return out;
        }
        for row in rows {
            if let Some(lang) = row.get("id") {
                let _ = writeln!(
                    out,
                    "{:<16} {} {}",
                    display(lang),
                    display(&row["extensions"]),
                    display(&row["filenames"])
                );
            } else if let Some(name) = row.get("name") {
                let _ = writeln!(
                    out,
                    "{:<24} {}{}",
                    display(name),
                    count(&row["worktrees"], "worktree"),
                    if row["registered"] == true {
                        "  registered"
                    } else {
                        ""
                    }
                );
            }
        }
        return out;
    }
    if data.get("parsed").is_some() {
        let _ = writeln!(
            out,
            "{}   {} parsed   {} reused   {} unchanged",
            count(&data["files"], "file"),
            data["parsed"],
            data["cache_hits"],
            data["unchanged"]
        );
        let _ = writeln!(
            out,
            "{} removed   {} skipped   {} evicted",
            data["removed"], data["skipped"], data["cache_evicted"]
        );
        if data["skipped"] != 0 {
            out.push_str("Skipped binary files, invalid UTF-8 or unsupported scripts.\n")
        }
        if data["verified"] == true {
            out.push_str("Content hashes verified\n")
        }
    } else if let Some(fields) = data.as_object() {
        if data.get("pid").is_some() {
            let _ = writeln!(
                out,
                "codebot {}   PID {}\n{}   {}",
                display(&data["version"]),
                data["pid"],
                count(&data["projects"], "project"),
                count(&data["worktrees"], "worktree")
            );
            if data["compatible"] == false {
                out.push_str("Incompatible server. Run codebot stop, then retry.\n")
            }
            return out;
        }
        for (key, value) in fields {
            if key == "languages" {
                continue;
            }
            if let Some(nested) = value.as_object() {
                for (k, v) in nested {
                    let _ = writeln!(out, "{:<18} {}", format!("{} check", label(k)), display(v));
                }
            } else {
                let _ = writeln!(out, "{:<18} {}", label(key), display(value));
            }
        }
        if data["freshness"] == "stale" {
            out.push_str("Changes detected. The next query will refresh this checkout.\n")
        }
        if data["freshness"] == "missing" {
            out.push_str("The first query will build the index.\n")
        }
        if data["git"] == false {
            out.push_str("Install Git and ensure it is on PATH.\n")
        }
    }
    if let Some(languages) = data["languages"].as_object()
        && !languages.is_empty()
    {
        let _ = writeln!(out, "\n{:<18} {:>8} {:>10}", "Language", "Files", "Symbols");
        for (lang, stats) in languages {
            let _ = writeln!(
                out,
                "{:<18} {:>8} {:>10}",
                safe(lang),
                display(&stats["files"]),
                display(&stats["symbols"])
            );
        }
    }
    out
}
