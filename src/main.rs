mod dependencies;
mod evidence;
mod extract;
mod graph;
mod indexer;
mod languages;
mod lexical;
mod output;
mod repository;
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
const INDEX_EXTRACTION_VERSION: u32 = 23;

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
    /// Register a checkout or select repositories directly inside a directory
    Add {
        #[arg(default_value = ".")]
        path: PathBuf,
        /// List immediate child repositories without registering them
        #[arg(long, conflicts_with_all=["all","select"])]
        #[serde(default)]
        discover: bool,
        /// Register every discovered child repository
        #[arg(long, conflicts_with = "select")]
        #[serde(default)]
        all: bool,
        /// Register a child by directory name (repeatable)
        #[arg(long)]
        #[serde(default)]
        select: Vec<String>,
    },
    /// List registered checkouts
    List,
    /// Check index freshness, coverage and definitions in the current checkout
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
        /// Check file contents even when metadata matches
        #[arg(long)]
        #[serde(default)]
        verify: bool,
        #[arg(long, value_delimiter = ',')]
        lang: Vec<String>,
    },
    /// Rank definitions relevant to a plain-language code question
    #[command(visible_alias = "query")]
    Ask {
        /// Read the last completed index without refreshing
        #[arg(long)]
        #[serde(default)]
        no_refresh: bool,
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
        /// Read the last completed index without refreshing
        #[arg(long)]
        #[serde(default)]
        no_refresh: bool,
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
    /// Browse indexed repositories and worktrees and ask questions locally
    Visualize {
        /// Read the last completed index without refreshing
        #[arg(long)]
        #[serde(default)]
        no_refresh: bool,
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
                | "SELECTION_REQUIRED"
                | "INVALID_ARGUMENT"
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
        cmd @ Command::Add { .. } => {
            repository::add(cmd, cli.json).unwrap_or_else(|e| response(Err(e)))
        }
        Command::Visualize {
            port,
            no_open,
            no_refresh,
        } => match visualize::serve(port, no_open, no_refresh, cli.json) {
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
            output::safe(
                reply["error"]["message"]
                    .as_str()
                    .unwrap_or("Invalid response")
            )
        )
    } else {
        print!("{}", output::render(&reply["data"]))
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
