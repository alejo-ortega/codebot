use anyhow::{Context, Result, ensure};
use semver::Version;
use serde_json::{Value, json};
use std::{env, process::Command};

const RELEASES: &str = "https://github.com/alejo-ortega/codebot/releases";

fn release_version(redirect: &str) -> Result<Version> {
    let tag = redirect
        .trim()
        .strip_prefix(&format!("{RELEASES}/tag/v"))
        .context("Unexpected GitHub release redirect")?;
    let version = Version::parse(tag)?;
    ensure!(
        version.pre.is_empty() && version.build.is_empty(),
        "Expected a stable release"
    );
    Ok(version)
}

fn latest() -> Result<Version> {
    // Resolve the same latest release as the installers, then pin both downloads.
    let output = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" })
        .args([
            "-q",
            "-fsSI",
            "--max-time",
            "20",
            "-w",
            "%{redirect_url}",
            "-o",
        ])
        .arg(if cfg!(windows) { "NUL" } else { "/dev/null" })
        .arg(format!("{RELEASES}/latest"))
        .output()
        .context("Checking GitHub Releases requires curl")?;
    ensure!(
        output.status.success(),
        "Release check failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    release_version(std::str::from_utf8(&output.stdout)?)
}

fn install(version: &Version) -> Result<()> {
    let exe = env::current_exe()?;
    let dir = exe.parent().context("Missing executable directory")?;
    let name = format!("codebot{}", env::consts::EXE_SUFFIX);
    ensure!(
        exe.file_name() == Some(name.as_ref()),
        "Cannot update a renamed executable: {}",
        exe.display()
    );
    if let Some(root) = dir.parent()
        && dir.ends_with("bin")
        && root.join(".crates2.json").exists()
    {
        let metadata: Value = serde_json::from_slice(&std::fs::read(root.join(".crates2.json"))?)?;
        ensure!(
            !metadata["installs"]
                .as_object()
                .is_some_and(|packages| packages.keys().any(|key| key.starts_with("codebot "))),
            "Cargo manages this installation. Update your source checkout and run cargo install --locked --path ."
        );
    }

    #[cfg(windows)]
    let mut installer = Command::new("powershell.exe");
    #[cfg(windows)]
    installer.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        include_str!("../docs/public/install.ps1"),
    ]);
    #[cfg(not(windows))]
    let mut installer = Command::new("bash");
    #[cfg(not(windows))]
    installer.args(["-c", include_str!("../docs/public/install.sh")]);

    let output = installer
        .env("CODEBOT_VERSION", version.to_string())
        .env("CODEBOT_INSTALL_DIR", dir)
        .output()
        .context("Could not start the bundled installer")?;
    ensure!(
        output.status.success(),
        "Update failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

pub fn run(check: bool, json: bool) -> Result<Value> {
    let current = env!("CARGO_PKG_VERSION");
    let latest = latest()?;
    let available = latest > Version::parse(current)?;
    let updated = available && !check;
    let message = if updated {
        install(&latest)?;
        format!(
            "Updated codebot {current} to {latest}. Restart any running server with `codebot stop` then `codebot start`. If installed, refresh the skill with `codebot skill update`."
        )
    } else if available {
        format!(
            "codebot {latest} is available (installed: {current}). Run `codebot update` to install it."
        )
    } else {
        format!("codebot {current} is up to date (latest: {latest}).")
    };
    if json {
        Ok(
            json!({"current":current,"latest":latest.to_string(),"available":available,"updated":updated}),
        )
    } else {
        Ok(Value::String(message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_accept_stable_codebot_tags() {
        let parse = |tag: &str| release_version(&format!("{RELEASES}/tag/{tag}"));
        assert!(parse("v0.10.0").unwrap() > parse("v0.9.9").unwrap());
        for tag in ["latest", "v1.2", "v1.2.3-rc.1", "v1.2.3/other"] {
            assert!(parse(tag).is_err());
        }
        assert!(release_version("https://example.org/tag/v1.2.3").is_err());
    }
}
