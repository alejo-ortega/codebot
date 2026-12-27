use super::*;
use anyhow::{Context, bail};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    process::{Command as Process, Stdio},
    time::Duration,
};

#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

fn directory(key: &str, fallback: &str) -> Result<PathBuf> {
    let base = env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or(home()?.join(fallback));
    Ok(base.join("codebot"))
}
fn runtime() -> Result<PathBuf> {
    directory("XDG_RUNTIME_DIR", ".cache")
}
fn data() -> Result<PathBuf> {
    directory("XDG_DATA_HOME", ".local/share")
}
#[cfg(unix)]
fn private(dir: &PathBuf) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    outside_checkout(dir)?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir()
            && meta.mode() & 0o077 == 0
            // SAFETY: geteuid has no preconditions and cannot fail.
            && meta.uid() == unsafe { libc::geteuid() },
        "Expected private directory (0700): {}",
        dir.display()
    );
    Ok(())
}
// Windows has no mode bits. Directories in the user profile inherit an ACL that
// excludes other unprivileged users.
#[cfg(windows)]
fn private(dir: &PathBuf) -> Result<()> {
    outside_checkout(dir)?;
    fs::create_dir_all(dir)?;
    ensure!(
        dir.symlink_metadata()?.is_dir(),
        "Expected directory: {}",
        dir.display()
    );
    Ok(())
}

/// Detach the server from the caller's terminal and output pipes.
#[cfg(unix)]
fn detach(server: &mut Process) {
    use std::os::unix::process::CommandExt;
    server.process_group(0);
}
#[cfg(windows)]
fn detach(server: &mut Process) {
    use std::os::windows::{io::AsRawHandle, process::CommandExt};
    use windows_sys::Win32::{
        Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation},
        System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW},
    };
    // Child processes receive every inheritable handle, even with null stdio.
    // Without this, a caller capturing our output waits until the server exits.
    for handle in [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ] {
        // SAFETY: these are our own standard handles. Failure for a missing or
        // console handle is harmless.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    }
    server.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
}

#[derive(Serialize, Deserialize)]
struct Request {
    cwd: PathBuf,
    command: Command,
}

pub fn request(command: Command) -> Result<Value> {
    let mut stream = UnixStream::connect(runtime()?.join("server.sock"))
        .context("SERVER_UNAVAILABLE: run codebot start")?;
    serde_json::to_writer(
        &mut stream,
        &Request {
            cwd: env::current_dir()?,
            command,
        },
    )?;
    stream.shutdown(std::net::Shutdown::Write)?;
    Ok(serde_json::from_reader(stream)?)
}

pub fn doctor() -> Result<Value> {
    let git = Process::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|r| r.status.success());
    Ok(
        json!({"git":git,"runtime":runtime()?,"data":data()?,"server":request(Command::Status).is_ok()}),
    )
}

pub fn start() -> Result<Value> {
    if request(Command::Status).is_ok() {
        return Ok(json!("Already running"));
    }
    let state = directory("XDG_STATE_HOME", ".local/state")?;
    private(&state)?;
    let log = state.join("server.log");
    let mut server = Process::new(env::current_exe()?);
    server
        .arg("serve")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(File::options().create(true).append(true).open(&log)?);
    detach(&mut server);
    let mut child = server.spawn()?;
    for _ in 0..100 {
        if child.try_wait()?.is_some() {
            break;
        }
        if let Ok(reply) = request(Command::Status) {
            return Ok(reply["data"].clone());
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    bail!("Server startup failed; check {}", log.display())
}

pub fn serve() -> Result<Value> {
    let dir = runtime()?;
    private(&dir)?;
    // Windows cannot lock a file opened only for appending.
    let lock = File::options()
        .read(true)
        .create(true)
        .append(true)
        .open(dir.join("server.lock"))?;
    lock.try_lock().context("Server already running")?;
    private(&data()?)?;
    let mut db = graph::open(data()?.join("graph.sqlite"))?;
    let path = dir.join("server.sock");
    // Remove unconditionally: exists() cannot follow a stale socket on Windows.
    match fs::remove_file(&path) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
        _ => (),
    }
    let listener = UnixListener::bind(&path)?;
    for connection in listener.incoming() {
        let mut stream = connection?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut stop = false;
        let reply = response((|| {
            let req: Request = serde_json::from_reader((&stream).take(65536))?;
            if matches!(req.command, Command::Stop) {
                stop = true;
                return Ok(json!("Stopped"));
            }
            graph::run(&mut db, req.cwd, req.command)
        })());
        if stop {
            fs::remove_file(&path)?
        }
        let _ = stream.write_all(reply.to_string().as_bytes());
        if stop {
            break;
        }
    }
    Ok(json!("Stopped"))
}
