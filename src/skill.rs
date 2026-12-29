use super::*;
use std::{fs, io::Write};

const TEXT: &str = include_str!("../skills/codebot/SKILL.md");

#[derive(clap::Args, Serialize, Deserialize)]
pub struct Options {
    #[command(subcommand)]
    action: Action,
    /// Parent skills directory, in a project or your home directory (defaults to ~/.agents/skills)
    #[arg(long, global = true)]
    dir: Option<PathBuf>,
}

#[derive(Subcommand, Serialize, Deserialize)]
enum Action {
    Show,
    Status,
    Install,
    Update,
    Uninstall,
}

fn marked(text: &str) -> String {
    format!(
        "{text}\n<!-- codebot:{} -->\n",
        blake3::hash(text.as_bytes())
    )
}

pub fn run(opts: Options) -> Result<Value> {
    if matches!(opts.action, Action::Show) {
        return Ok(json!(TEXT));
    }
    let dir = opts.dir.unwrap_or_else(|| "~/.agents/skills".into());
    // Not every shell expands `~`; PowerShell 5 passes it through.
    let dir = match dir.strip_prefix("~") {
        Ok(rest) => home()?.join(rest),
        Err(_) => env::current_dir()?.join(dir),
    }
    .join("codebot");
    let file = dir.join("SKILL.md");
    let expected = marked(TEXT);
    ensure!(!file.is_symlink(), "Refusing symlink");
    let current = if file.try_exists()? {
        Some(fs::read_to_string(&file)?)
    } else {
        None
    };
    let state = match current.as_deref() {
        None => "missing",
        Some(s) if s == expected => "current",
        Some(s)
            if s.rsplit_once("\n<!-- codebot:")
                .is_some_and(|(body, _)| marked(body) == s) =>
        {
            "outdated"
        }
        _ => "modified",
    };
    if matches!(opts.action, Action::Status) {
        return Ok(json!({"path":file,"state":state}));
    }
    ensure!(
        state != "modified",
        "Refusing to change a modified or unmanaged skill"
    );
    match opts.action {
        Action::Uninstall => {
            if current.is_some() {
                fs::remove_file(&file)?;
            }
        }
        Action::Install | Action::Update if state != "current" => {
            ensure!(
                state == "missing" || matches!(opts.action, Action::Update),
                "Run codebot skill update"
            );
            fs::create_dir_all(&dir)?;
            let tmp = dir.join(format!(".skill-{}", std::process::id()));
            fs::File::create_new(&tmp)?.write_all(expected.as_bytes())?;
            fs::rename(tmp, &file)?;
        }
        _ => (),
    }
    Ok(json!({"path":file,"installed":file.exists()}))
}
