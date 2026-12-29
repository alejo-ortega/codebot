mod evidence;
mod extract;
mod graph;
mod indexer;
mod languages;
mod lexical;
mod server;
mod skill;
mod update;
mod visualize;

use anyhow::{Result, ensure};
use clap::{Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{env, fmt::Write as _, path::PathBuf, process::ExitCode};

// Bump when extracted evidence changes; object keys must not reuse incompatible parses.
const INDEX_EXTRACTION_VERSION: u32 = 17;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Serialize, Deserialize)]
enum Command {
    /// Run the server in the foreground
    Serve,
    /// Launch a background server
    Start,
    /// Stop the background server
    Stop,
    /// Show server version, PID and registration counts
    Status,
    /// Check Git, storage paths and server availability
    Doctor,
    /// Check GitHub Releases and install a newer version in place
    Update {
        /// Report availability without installing
        #[arg(long)]
        check: bool,
    },
    /// Register a Git checkout and its linked worktrees
    Add {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// List registered checkouts
    List,
    /// Show the current root and last index time
    Info,
    /// Unregister the current repository and all its worktrees
    Remove,
    /// Inspect or refresh linked checkout registrations
    #[command(subcommand)]
    Worktree(Worktree),
    /// List built-in language IDs and filename rules
    Languages,
    /// Refresh definitions in the current checkout
    Index {
        #[arg(long, value_delimiter = ',')]
        lang: Vec<String>,
    },
    /// Rank definitions relevant to a plain-language code question
    #[command(visible_alias = "query")]
    Ask {
        question: String,
        #[arg(long, value_delimiter = ',')]
        lang: Vec<String>,
        #[arg(long, value_delimiter = ',')]
        kind: Vec<String>,
        #[arg(long,default_value_t=5,value_parser=clap::value_parser!(u32).range(1..=50))]
        limit: u32,
        /// Inline line-numbered source evidence, bounded by the token budget
        #[arg(long)]
        source: bool,
        /// Prefer whole definition spans instead of focused excerpts
        #[arg(long, requires = "source")]
        full: bool,
        /// Approximate token budget for source-bearing output
        #[arg(long,default_value_t=1500,value_parser=clap::value_parser!(u32).range(256..=50000))]
        budget: u32,
    },
    /// Find definitions by name substring
    Search {
        symbol: String,
        #[arg(long, value_delimiter = ',')]
        lang: Vec<String>,
        #[arg(long, value_delimiter = ',')]
        kind: Vec<String>,
        #[arg(long,default_value_t=20,value_parser=clap::value_parser!(u32).range(1..=200))]
        limit: u32,
        #[arg(long, value_enum, default_value = "detailed")]
        format: SearchFormat,
    },
    /// Open a local interactive snapshot of the indexed checkout
    Visualize {
        #[arg(long, default_value_t = 0)]
        port: u16,
        #[arg(long)]
        no_open: bool,
    },
    /// Manage the embedded agent skill
    Skill(skill::Options),
}

#[derive(Clone, Copy, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum SearchFormat {
    Detailed,
    Locations,
}

#[derive(Subcommand, Serialize, Deserialize)]
enum Worktree {
    List,
    Sync,
}

fn outside_checkout(path: &std::path::Path) -> Result<()> {
    use std::path::Component;
    ensure!(
        !path.components().any(|c| c == Component::ParentDir),
        "Use a path without '..'"
    );
    let existing = path
        .ancestors()
        .find(|p| p.exists())
        .ok_or_else(|| anyhow::anyhow!("No existing ancestor for {}", path.display()))?;
    for parent in existing.canonicalize()?.ancestors() {
        ensure!(
            !parent.join(".git").try_exists()?,
            "Refusing to write inside Git checkout: {}",
            parent.display()
        );
    }
    Ok(())
}

fn home() -> Result<PathBuf> {
    let path = env::home_dir().ok_or_else(|| anyhow::anyhow!("Home directory missing"))?;
    ensure!(path.is_absolute(), "Home directory must be absolute");
    Ok(path)
}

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
            let _ = write!(out, " {kind} {name}");
        }
        out.push('\n');
    }
    if data.get("truncated").and_then(Value::as_bool) == Some(true) {
        out.push_str("… additional matches omitted\n");
    }
    Some(out)
}

fn response(result: Result<Value>) -> Value {
    match result {
        Ok(data) => json!({"ok":true,"data":data}),
        Err(e) => {
            let message = format!("{e:#}");
            let code = match message.split(':').next().unwrap_or_default() {
                c @ ("SERVER_UNAVAILABLE"
                | "PROJECT_NOT_REGISTERED"
                | "WORKTREE_UNKNOWN"
                | "INDEX_MISSING"
                | "INDEX_STALE"
                | "GIT_ERROR") => c,
                _ => "COMMAND_FAILED",
            };
            json!({"ok":false,"error":{"code":code,"message":message}})
        }
    }
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) if e.use_stderr() && env::args_os().any(|a| a == "--json") => {
            println!(
                "{}",
                json!({"ok":false,"error":{"code":"INVALID_ARGUMENT","message":e.to_string()}})
            );
            return ExitCode::from(2);
        }
        Err(e) => e.exit(),
    };
    let reply = match cli.command {
        Command::Visualize { port, no_open } => match visualize::serve(port, no_open, cli.json) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => response(Err(e)),
        },
        Command::Languages => response(Ok(json!(languages::ALL))),
        Command::Skill(opts) => response(skill::run(opts)),
        Command::Serve => response(server::serve()),
        Command::Start => response(server::start()),
        Command::Doctor => response(server::doctor()),
        Command::Update { check } => response(update::run(check, cli.json)),
        command => server::request(command).unwrap_or_else(|e| response(Err(e))),
    };
    let ok = reply["ok"] == true;
    if cli.json {
        println!("{reply}")
    } else if !ok {
        eprintln!(
            "{}",
            reply["error"]["message"]
                .as_str()
                .unwrap_or("Invalid response")
        )
    } else if let Some(s) = reply["data"].as_str() {
        println!("{s}")
    } else if let Some(s) = compact_ask(&reply["data"]) {
        print!("{s}")
    } else if let Some(s) = compact_search(&reply["data"]) {
        print!("{s}")
    } else {
        println!("{:#}", reply["data"])
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
