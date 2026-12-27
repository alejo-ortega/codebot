use super::*;
use anyhow::{Context, bail};
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::unix::{
        fs::DirBuilderExt,
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    process::{Command as Process, Stdio},
    time::Duration,
};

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
fn private(dir: &PathBuf) -> Result<()> {
    outside_checkout(dir)?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    use std::os::unix::fs::MetadataExt;
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir()
            && meta.mode() & 0o077 == 0
            && meta.uid() == fs::metadata("/proc/self")?.uid(),
        "Expected private directory (0700): {}",
        dir.display()
    );
    Ok(())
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
    let mut child = Process::new(env::current_exe()?)
        .arg("serve")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(File::options().create(true).append(true).open(&log)?)
        .process_group(0)
        .spawn()?;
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
    let lock = File::options()
        .create(true)
        .append(true)
        .open(dir.join("server.lock"))?;
    lock.try_lock().context("Server already running")?;
    private(&data()?)?;
    let mut db = graph::open(data()?.join("graph.sqlite"))?;
    let path = dir.join("server.sock");
    if path.exists() {
        fs::remove_file(&path)?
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
