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
fn private(dir: &std::path::Path) -> Result<()> {
    outside_checkout(dir)?;
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(dir)
        .with_context(|| format!("Cannot create {}", dir.display()))?;
    inspect(dir)?;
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

fn exchange(
    mut stream: UnixStream,
    cwd: PathBuf,
    command: Command,
    timeout: Option<Duration>,
) -> Result<Value> {
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    stream.set_read_timeout(timeout)?;
    let bytes = serde_json::to_vec(&Request { cwd, command })?;
    ensure!(
        bytes.len() <= 65536,
        "Request exceeds 64 KiB. Split the selection into smaller batches"
    );
    stream.write_all(&bytes)?;
    stream.shutdown(std::net::Shutdown::Write)?;
    Ok(serde_json::from_reader(stream)?)
}

fn socket() -> Result<PathBuf> {
    Ok(runtime()?.join("server.sock"))
}
fn log_path() -> Result<PathBuf> {
    Ok(directory("XDG_STATE_HOME", ".local/state")?.join("server.log"))
}

fn connect() -> Result<Option<UnixStream>> {
    connect_inner(false)
}

fn connect_starting() -> Result<Option<UnixStream>> {
    connect_inner(true)
}

fn connect_inner(starting: bool) -> Result<Option<UnixStream>> {
    let path = socket()?;
    match is_socket(&path) {
        Ok(false) if starting => return Ok(None),
        Ok(false) => bail!(
            "SERVER_UNAVAILABLE: refusing to replace non-socket {}",
            path.display()
        ),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(e)
                .with_context(|| format!("SERVER_UNAVAILABLE: cannot inspect {}", path.display()));
        }
        Ok(true) => (),
    }
    match UnixStream::connect(&path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
            Ok(None)
        }
        Err(e) => Err(e).with_context(|| {
            format!(
                "SERVER_UNAVAILABLE: cannot connect to {}. Check codebot doctor",
                path.display()
            )
        }),
    }
}

fn status(stream: UnixStream, timeout: Option<Duration>) -> Result<Value> {
    let mut reply = exchange(stream, env::current_dir()?, Command::Status, timeout)
        .context("SERVER_UNAVAILABLE: server busy or unresponsive. Check codebot doctor")?;
    ensure!(
        reply["ok"] == true,
        "SERVER_UNAVAILABLE: {}",
        reply["error"]["message"]
    );
    let info = &mut reply["data"];
    info["compatible"] =
        json!(info["protocol"] == 1 && info["version"] == env!("CARGO_PKG_VERSION"));
    Ok(reply)
}

fn compatible(reply: &Value) -> Result<()> {
    ensure!(
        reply["data"]["compatible"] == true,
        "SERVER_UNAVAILABLE: incompatible server {}. Run codebot stop, then retry with codebot {}",
        reply["data"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    Ok(())
}

pub fn request(command: Command) -> Result<Value> {
    request_at(env::current_dir()?, command)
}

pub fn request_at(cwd: PathBuf, command: Command) -> Result<Value> {
    let stopping = matches!(command, Command::Stop);
    let lifecycle = stopping || matches!(command, Command::Status);
    let stream = match connect()? {
        Some(s) => s,
        None if lifecycle => bail!("SERVER_UNAVAILABLE: server is stopped. Run codebot start"),
        None => launch().with_context(|| {
            format!(
                "SERVER_UNAVAILABLE: startup failed. Check {}",
                log_path().unwrap_or_default().display()
            )
        })?,
    };
    if matches!(command, Command::Status) {
        return status(stream, Some(Duration::from_secs(5)));
    }
    let stream = if lifecycle {
        stream
    } else {
        // An older daemon could silently ignore new flags. Check before sending
        // the operation, and never replay an operation on transport failure.
        compatible(&status(stream, Some(Duration::from_secs(30)))?)?;
        connect()?.context("SERVER_UNAVAILABLE: server stopped before request. Retry")?
    };
    let reply = exchange(stream, cwd, command, None)
        .context("SERVER_UNAVAILABLE: connection lost. Check codebot doctor before retrying")?;
    if stopping && reply["ok"] == true {
        wait_for_socket_removal()?;
    }
    Ok(reply)
}

fn wait_for_socket_removal() -> Result<()> {
    let path = socket()?;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match is_socket(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            _ if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10))
            }
            _ => bail!("SERVER_UNAVAILABLE: timed out removing {}", path.display()),
        }
    }
}

fn inspect(dir: &std::path::Path) -> Result<&'static str> {
    outside_checkout(dir)?;
    if !dir.try_exists()? {
        return Ok("not created");
    }
    let meta = dir.symlink_metadata()?;
    ensure!(meta.is_dir(), "Expected directory: {}", dir.display());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid has no preconditions.
        ensure!(
            meta.mode() & 0o077 == 0 && meta.uid() == unsafe { libc::geteuid() },
            "Expected private directory (0700): {}",
            dir.display()
        );
    }
    ensure!(
        !meta.permissions().readonly(),
        "Directory is read-only: {}",
        dir.display()
    );
    Ok("ok")
}

pub fn doctor() -> Result<Value> {
    let git = Process::new("git")
        .arg("--version")
        .output()
        .ok()
        .filter(|r| r.status.success())
        .map(|r| String::from_utf8_lossy(&r.stdout).trim().to_owned());
    let check = |dir: PathBuf| {
        inspect(&dir)
            .map(String::from)
            .unwrap_or_else(|e| format!("{e:#}"))
    };
    let probe = connect().and_then(|s| {
        s.map(|s| status(s, Some(Duration::from_secs(2))))
            .transpose()
    });
    let running = matches!(probe, Ok(Some(_)));
    let health = match probe {
        Ok(Some(reply)) => compatible(&reply)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_else(|| "running".into()),
        Ok(None) if is_socket(&socket()?).unwrap_or(false) => {
            "stale socket. Run codebot start".into()
        }
        Ok(None) => "stopped".into(),
        Err(e) => format!("{e:#}"),
    };
    Ok(
        json!({"git":git.is_some(),"git_version":git,"runtime":runtime()?,"data":data()?,
        "server":running,"server_status":health,
        "socket":socket()?,"log":log_path()?,"storage":{"runtime":check(runtime()?),"data":check(data()?),"state":check(directory("XDG_STATE_HOME",".local/state")?)}}),
    )
}

pub fn start() -> Result<Value> {
    if let Some(stream) = connect()? {
        compatible(&status(stream, Some(Duration::from_secs(5)))?)?;
        return Ok(json!("Already running"));
    }
    let reply = status(
        launch().context("SERVER_UNAVAILABLE: startup failed")?,
        Some(Duration::from_secs(5)),
    )?;
    compatible(&reply)?;
    Ok(reply["data"].clone())
}

fn lock_file(name: &str) -> Result<File> {
    Ok(File::options()
        .read(true)
        .create(true)
        .append(true)
        .open(runtime()?.join(name))?)
}

fn launch() -> Result<UnixStream> {
    private(&runtime()?)?;
    let gate = lock_file("startup.lock")?;
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match gate.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Err(e) => return Err(e).context("Cannot acquire startup.lock. Check codebot doctor"),
        }
    }
    if let Some(s) = connect()? {
        return Ok(s);
    }
    let log = log_path()?;
    private(&directory("XDG_STATE_HOME", ".local/state")?)?;
    let stderr = File::options()
        .create(true)
        .append(true)
        .open(&log)
        .with_context(|| format!("Cannot write {}", log.display()))?;
    let offset = stderr.metadata()?.len();
    let mut server = Process::new(env::current_exe()?);
    server
        .arg("serve")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr);
    detach(&mut server);
    let mut child = server.spawn()?;
    while std::time::Instant::now() < deadline {
        if let Some(s) = connect_starting()? {
            return Ok(s);
        }
        if let Some(exit) = child.try_wait()? {
            if let Some(s) = connect_starting()? {
                return Ok(s);
            }
            use std::io::{Seek, SeekFrom};
            let mut reason = String::new();
            if let Ok(mut f) = File::open(&log)
                && f.seek(SeekFrom::Start(offset)).is_ok()
            {
                let _ = f.take(2048).read_to_string(&mut reason);
            }
            bail!(
                "Server exited ({exit}): {}. Check {}",
                reason.trim(),
                log.display()
            )
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    bail!("Server startup timed out. Check {}", log.display())
}

#[cfg(unix)]
fn is_socket(path: &std::path::Path) -> std::io::Result<bool> {
    use std::os::unix::fs::FileTypeExt;
    Ok(path.symlink_metadata()?.file_type().is_socket())
}
#[cfg(windows)]
fn is_socket(path: &std::path::Path) -> std::io::Result<bool> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FindClose, FindFirstFileW, WIN32_FIND_DATAW,
        },
        System::SystemServices::IO_REPARSE_TAG_AF_UNIX,
    };
    let name: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: name is NUL terminated, data is writable, and the search
    // handle is closed exactly once after a successful lookup.
    unsafe {
        let handle = FindFirstFileW(name.as_ptr(), &mut data);
        if handle == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        FindClose(handle);
    }
    Ok(data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        && data.dwReserved0 == IO_REPARSE_TAG_AF_UNIX)
}

fn unlink_socket(path: &std::path::Path) -> Result<()> {
    match is_socket(path) {
        Ok(true) => fs::remove_file(path)?,
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
        Ok(false) => bail!("Refusing to remove non-socket {}", path.display()),
    }
    Ok(())
}

#[cfg(unix)]
fn remove_owned_socket(path: &std::path::Path) -> Result<()> {
    unlink_socket(path)
}

#[cfg(windows)]
fn remove_owned_socket(path: &std::path::Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

pub fn serve() -> Result<Value> {
    let dir = runtime()?;
    private(&dir)?;
    let lock = lock_file("server.lock")?;
    lock.try_lock().context("Server already running")?;
    ensure!(
        connect()?.is_none(),
        "Server socket is already in use. Check codebot doctor"
    );
    private(&data()?)?;
    let database = data()?.join("graph.sqlite");
    let mut db = graph::open(database.clone())
        .with_context(|| format!("Cannot open {}", database.display()))?;
    let path = socket()?;
    unlink_socket(&path)?;
    let listener =
        UnixListener::bind(&path).with_context(|| format!("Cannot bind {}", path.display()))?;
    loop {
        let (mut stream, _) = match listener.accept() {
            Ok(pair) => pair,
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::Interrupted | ErrorKind::ConnectionAborted
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        let timeout = Some(Duration::from_secs(5));
        if stream.set_read_timeout(timeout).is_err() || stream.set_write_timeout(timeout).is_err() {
            continue;
        }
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
            drop(listener);
            drop(db);
            remove_owned_socket(&path)?;
            drop(lock);
            let _ = stream.write_all(reply.to_string().as_bytes());
            break;
        }
        let _ = stream.write_all(reply.to_string().as_bytes());
    }
    Ok(json!("Stopped"))
}
