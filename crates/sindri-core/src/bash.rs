use std::error::Error;
use std::fmt;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::pipe::Stream;
use crate::policy::{Boundary, BoundaryError, Enforcement, Network, SYSTEM_SSH_CONFIG_D};
use crate::run::Cancel;

pub const SHELL: &str = "/bin/bash";

pub const SANDBOX_PATH: &str = "/usr/local/bin:/usr/bin:/bin";

pub const BWRAP: &str = "bwrap";

pub const TEMP_VARIABLE: &str = "TMPDIR";

const MAX_NAP: Duration = Duration::from_millis(25);

pub const MAX_RUNNING_JOBS: usize = 8;

const SIGKILL: i32 = 9;
const SIGTERM: i32 = 15;
const PR_SET_PDEATHSIG: i32 = 1;
const PR_SET_CHILD_SUBREAPER: i32 = 36;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    program: String,
    args: Vec<String>,
}

impl Invocation {
    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }

    pub fn argv(&self) -> Vec<String> {
        std::iter::once(self.program.clone())
            .chain(self.args.iter().cloned())
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub enforcement: Enforcement,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<i32>,
    pub timed_out: bool,
    pub cancelled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub promoted: Option<Promotion>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Promotion {
    pub path: PathBuf,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Completion {
    pub id: String,
    pub path: PathBuf,
    pub exit: Option<i32>,
    pub signal: Option<i32>,
    pub text: String,
}

#[derive(Debug)]
pub struct Jobs {
    root: PathBuf,
    acknowledged: std::sync::Mutex<std::collections::HashSet<String>>,
    children: std::sync::Mutex<Vec<Job>>,
    next_id: std::sync::atomic::AtomicU64,
    notices: std::sync::Mutex<Vec<(PathBuf, Instant, bool)>>,
}

#[derive(Debug)]
struct Job {
    started: Instant,
    charged: Duration,
    path: PathBuf,
    bytes: u64,
    ended: std::sync::Arc<std::sync::Mutex<Option<Duration>>>,
    stopping: std::sync::Arc<std::sync::atomic::AtomicBool>,
    writer: thread::JoinHandle<std::io::Result<()>>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Status {
    pub(crate) exit: Option<i32>,
    pub(crate) elapsed_ms: u64,
    promoted: bool,
    pub(crate) signal: Option<i32>,
}

impl Status {
    pub(crate) fn read(job: &Path) -> std::io::Result<Option<Self>> {
        match std::fs::read(job.join("status")) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

impl Jobs {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            acknowledged: std::sync::Mutex::new(std::collections::HashSet::new()),
            notices: std::sync::Mutex::new(Vec::new()),
            children: std::sync::Mutex::new(Vec::new()),
            next_id: std::sync::atomic::AtomicU64::new(1),
        }
    }

    pub fn pending_completions(&self) -> Vec<Completion> {
        use std::io::{Read, Seek, SeekFrom};

        let notices = self.notices.lock().expect("job notices lock");
        let acknowledged = self.acknowledged.lock().expect("job acknowledgement lock");
        let mut completions = Vec::new();
        let mut bytes = 2;
        let mut ordered = notices
            .iter()
            .filter_map(|(path, started, _)| {
                let id = path.to_string_lossy().into_owned();
                if acknowledged.contains(&id) {
                    return None;
                }
                let status = Status::read(path).ok().flatten()?;
                Some((path, started, id, status))
            })
            .collect::<Vec<_>>();
        ordered.sort_by_key(|(_, started, _, status)| {
            let failed = status.signal.is_some() || status.exit != Some(0);
            (!failed, *started)
        });
        for (path, _, id, status) in ordered {
            let mut text = String::new();
            for (file, label) in [("out", "stdout"), ("err", "stderr")] {
                let mut tail = Vec::new();
                if let Ok(mut file) = std::fs::File::open(path.join(file)) {
                    let length = file.metadata().map(|m| m.len()).unwrap_or_default();
                    let _ = file.seek(SeekFrom::Start(length.saturating_sub(2048)));
                    let _ = file.take(2048).read_to_end(&mut tail);
                    text.push_str(&format!(
                        "{label} (untrusted{}):\n",
                        if length > 2048 {
                            ", truncated tail"
                        } else {
                            ""
                        }
                    ));
                } else {
                    text.push_str(&format!("{label} (untrusted, unavailable):\n"));
                }
                text.push_str(&String::from_utf8_lossy(&tail));
                text.push('\n');
            }
            let completion = Completion {
                id,
                path: path.clone(),
                exit: status.exit,
                signal: status.signal,
                text,
            };
            let size = serde_json::to_vec(&completion)
                .expect("serializable job completion")
                .len()
                + usize::from(!completions.is_empty());
            // A whole oversized event must still make progress; output tails remain capped.
            if !completions.is_empty() && (completions.len() >= 16 || bytes + size > 65536) {
                break;
            }
            bytes += size;
            completions.push(completion);
        }
        completions
    }

    pub fn acknowledge_completions(&self, ids: &[String]) {
        self.acknowledged
            .lock()
            .expect("job acknowledgement lock")
            .extend(ids.iter().cloned());
    }

    pub fn table(&self, collect: bool) -> String {
        let mut notices = self.notices.lock().expect("job notices lock");
        if notices.is_empty() {
            return String::new();
        }
        let mut table = String::from(
            "jobs:\nid state elapsed_ms exit signal bytes output (tail in journal; collected = previously reported)\n",
        );
        notices.sort_by_key(|(_, _, collected)| *collected);
        for (path, started, collected) in notices.iter_mut().take(MAX_RUNNING_JOBS) {
            let status = match Status::read(path) {
                Ok(status) => status,
                Err(_) => continue,
            };
            let elapsed = status
                .as_ref()
                .map(|s| s.elapsed_ms)
                .unwrap_or_else(|| started.elapsed().as_millis() as u64);
            let exit = status
                .as_ref()
                .map(|s| {
                    s.exit
                        .map(|exit| exit.to_string())
                        .unwrap_or_else(|| "null".into())
                })
                .unwrap_or_else(|| "-".into());
            let signal = status
                .as_ref()
                .and_then(|s| s.signal)
                .map(|signal| signal.to_string())
                .unwrap_or_else(|| "-".into());
            let state = if *collected {
                "collected"
            } else if status.is_some() {
                "completed"
            } else {
                "running"
            };
            let bytes: u64 = ["out", "err"]
                .iter()
                .filter_map(|name| std::fs::metadata(path.join(name)).ok())
                .map(|m| m.len())
                .sum();
            let tail = if *collected {
                String::new()
            } else {
                let tail = std::fs::read(path.join("tail")).unwrap_or_default();
                String::from_utf8_lossy(&tail)
                    .lines()
                    .last()
                    .unwrap_or("")
                    .chars()
                    .take(80)
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect()
            };
            table.push_str(&format!(
                "{} {state} {elapsed} exit={exit} signal={signal} {bytes} {tail}\n",
                path.file_name().unwrap().to_string_lossy()
            ));
            if collect && status.is_some() {
                *collected = true;
            }
        }
        table
    }

    pub fn stop(&self) {
        let mut children = self.children.lock().expect("jobs lock");
        for job in children.iter() {
            job.stopping
                .store(true, std::sync::atomic::Ordering::Release);
        }
        for job in children.drain(..) {
            job.writer
                .join()
                .expect("job writer panicked")
                .expect("writing job status");
        }
        children.clear();
    }

    pub fn spending(&self) -> (Duration, u64) {
        let children = self.children.lock().expect("jobs lock");
        children
            .iter()
            .fold((Duration::ZERO, 0), |(clock, bytes), job| {
                let elapsed = job
                    .ended
                    .lock()
                    .expect("job ending lock")
                    .unwrap_or_else(|| job.started.elapsed());
                let written = ["out", "err"]
                    .iter()
                    .filter_map(|name| std::fs::metadata(job.path.join(name)).ok().map(|m| m.len()))
                    .sum::<u64>();
                (
                    clock + elapsed.saturating_sub(job.charged),
                    bytes + written.saturating_sub(job.bytes),
                )
            })
    }

    fn promote(
        &self,
        command: &str,
        mut child: Child,
        stdout: Stream,
        stderr: Stream,
        started: Instant,
        budget: Duration,
    ) -> std::io::Result<Option<Promotion>> {
        let mut children = self.children.lock().expect("jobs lock");
        if children
            .iter()
            .filter(|job| !job.writer.is_finished())
            .count()
            >= MAX_RUNNING_JOBS
        {
            stop(&mut child);
            let _ = child.wait();
            return Ok(None);
        }
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = self.root.join(id.to_string());
        let recorded = (|| {
            std::fs::create_dir_all(&self.root)?;
            std::fs::create_dir(&path)?;
            let pid = child.id().to_string();
            std::fs::write(path.join("cmd"), command)?;
            let began = std::time::SystemTime::now()
                .checked_sub(started.elapsed())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            let began_ms = began
                .duration_since(std::time::SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            std::fs::write(path.join("started_ms"), began_ms.to_string())?;
            std::fs::write(path.join("pid"), &pid)?;
            std::fs::write(path.join("pgid"), &pid)?;
            let bytes = stdout.journal(&path.join("out"))? + stderr.journal(&path.join("err"))?;
            Ok(Promotion {
                path: path.clone(),
                bytes,
            })
        })();
        if recorded.is_err() {
            stop(&mut child);
            let _ = child.wait();
        }
        if let Ok(promotion) = &recorded {
            let stopping = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let requested = std::sync::Arc::clone(&stopping);
            let charged = started.elapsed();
            let bytes = promotion.bytes;
            let job_path = path.clone();
            let ended = std::sync::Arc::new(std::sync::Mutex::new(None));
            let finished = ended.clone();
            let writer = thread::spawn(move || {
                use std::os::unix::process::ExitStatusExt;
                let ending = loop {
                    if let Some(ending) = child.try_wait()? {
                        break ending;
                    }
                    if requested.load(std::sync::atomic::Ordering::Acquire)
                        || started.elapsed() >= budget
                    {
                        stop(&mut child);
                        break child.wait()?;
                    }
                    thread::sleep(MAX_NAP);
                };
                *finished.lock().expect("job ending lock") = Some(started.elapsed());
                while !stdout.finished() || !stderr.finished() {
                    thread::sleep(Duration::from_millis(1));
                }
                let status = Status {
                    exit: ending.code(),
                    elapsed_ms: started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
                    promoted: true,
                    signal: ending.signal(),
                };
                let temporary = path.join("status.tmp");
                let file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&temporary)?;
                serde_json::to_writer(file, &status)?;
                std::fs::rename(temporary, path.join("status"))
            });
            children.push(Job {
                started,
                charged,
                path: job_path,
                bytes,
                ended,
                stopping,
                writer,
            });
        }
        if recorded.is_ok() {
            self.notices.lock().expect("job notices lock").push((
                self.root.join(id.to_string()),
                started,
                false,
            ));
        }
        recorded.map(Some)
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug)]
pub enum BashError {
    Boundary(BoundaryError),
    TempNotAbsolute { path: PathBuf },
    Process { program: String, reason: String },
}

impl BashError {
    pub fn exit_code(&self) -> u8 {
        match self {
            BashError::Boundary(_) | BashError::TempNotAbsolute { .. } => 2,
            BashError::Process { .. } => 3,
        }
    }
}

impl fmt::Display for BashError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BashError::Boundary(error) => write!(formatter, "{error}"),
            BashError::TempNotAbsolute { path } => {
                write!(formatter, "session temp {} is not absolute", path.display())
            }
            BashError::Process { program, reason } => {
                write!(formatter, "cannot run {program}: {reason}")
            }
        }
    }
}

impl Error for BashError {}

impl From<BoundaryError> for BashError {
    fn from(error: BoundaryError) -> BashError {
        BashError::Boundary(error)
    }
}

pub fn invocation(
    boundary: &Boundary,
    session_temp: &Path,
    command: &str,
) -> Result<Invocation, BashError> {
    let shell = Invocation {
        program: String::from(SHELL),
        args: vec![String::from("-c"), String::from(command)],
    };

    if boundary.enforcement() == Enforcement::Unsafe {
        return Ok(shell);
    }

    if !session_temp.is_absolute() {
        return Err(BashError::TempNotAbsolute {
            path: session_temp.to_path_buf(),
        });
    }

    let temp = session_temp.display().to_string();
    let mut args: Vec<String> = Vec::new();

    // `--die-with-parent` lets a timeout kill the whole sandbox; `--new-session` keeps it off
    // the terminal.
    args.push(String::from("--unshare-all"));
    if boundary.network() == Network::Shared {
        args.push(String::from("--share-net"));
    }
    args.extend(["--die-with-parent", "--new-session"].map(String::from));

    args.extend(["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"].map(String::from));

    for path in boundary.granted() {
        let path = path.display().to_string();
        args.extend([String::from("--bind"), path.clone(), path]);
    }

    if let Some(ssh_config) = boundary.ssh_config() {
        args.extend([
            String::from("--ro-bind"),
            ssh_config.display().to_string(),
            String::from(SYSTEM_SSH_CONFIG_D),
        ]);
    }

    // The session temp is mapped, never created here: `session` makes it and clears it away.
    args.extend([
        String::from("--bind"),
        temp.clone(),
        temp.clone(),
        String::from("--clearenv"),
        String::from("--setenv"),
        String::from(TEMP_VARIABLE),
        temp,
        String::from("--setenv"),
        String::from("PATH"),
        String::from(SANDBOX_PATH),
    ]);

    args.push(String::from("--"));
    args.push(shell.program);
    args.extend(shell.args);

    Ok(Invocation {
        program: String::from(BWRAP),
        args,
    })
}

/// Owns adopted descendants; drop it only after all command calls have returned.
/// Terminal job records belong to the launch, never the syscall-only forked supervisor.
pub struct LaunchCleanup {
    children: std::fs::File,
    previous: i32,
    thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl LaunchCleanup {
    pub fn new() -> std::io::Result<Self> {
        let children =
            std::fs::File::open(format!("/proc/self/task/{}/children", std::process::id()))?;
        let mut previous = 0i32;
        unsafe {
            if libc::prctl(libc::PR_GET_CHILD_SUBREAPER, &mut previous) != 0
                || prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) != 0
            {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(Self {
            children,
            previous,
            thread: std::marker::PhantomData,
        })
    }

    pub fn run_retaining_group(
        &mut self,
        boundary: &Boundary,
        session_temp: &Path,
        command: &str,
        cancel: &Cancel,
    ) -> Result<Outcome, BashError> {
        run_supervised(
            boundary,
            session_temp,
            command,
            cancel,
            None,
            true,
            None,
            false,
        )
    }
}

impl Drop for LaunchCleanup {
    fn drop(&mut self) {
        unsafe {
            supervise_cleanup(self.children.as_raw_fd(), 0);
            prctl(PR_SET_CHILD_SUBREAPER, self.previous, 0, 0, 0);
        }
    }
}

pub fn run(
    boundary: &Boundary,
    session_temp: &Path,
    command: &str,
    cancel: &Cancel,
) -> Result<Outcome, BashError> {
    run_with_handoff(boundary, session_temp, command, cancel, None)
}

pub fn run_with_handoff(
    boundary: &Boundary,
    session_temp: &Path,
    command: &str,
    cancel: &Cancel,
    descriptor: Option<i32>,
) -> Result<Outcome, BashError> {
    run_supervised(
        boundary,
        session_temp,
        command,
        cancel,
        descriptor,
        false,
        None,
        false,
    )
}

pub fn run_with_jobs(
    boundary: &Boundary,
    session_temp: &Path,
    command: &str,
    cancel: &Cancel,
    descriptor: Option<i32>,
    jobs: &Jobs,
) -> Result<Outcome, BashError> {
    run_with_background(
        boundary,
        session_temp,
        command,
        cancel,
        descriptor,
        jobs,
        false,
    )
}

pub fn run_with_background(
    boundary: &Boundary,
    session_temp: &Path,
    command: &str,
    cancel: &Cancel,
    descriptor: Option<i32>,
    jobs: &Jobs,
    background: bool,
) -> Result<Outcome, BashError> {
    run_supervised(
        boundary,
        session_temp,
        command,
        cancel,
        descriptor,
        false,
        Some(jobs),
        background,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_supervised(
    boundary: &Boundary,
    session_temp: &Path,
    command: &str,
    cancel: &Cancel,
    descriptor: Option<i32>,
    retain_group: bool,
    jobs: Option<&Jobs>,
    background: bool,
) -> Result<Outcome, BashError> {
    let command_line = command;
    let mut child = spawn_shell(
        boundary,
        session_temp,
        command,
        descriptor,
        retain_group,
        None,
    )?;
    let program = SHELL.to_owned();
    let stdout = Stream::drain(child.stdout.take());
    let stderr = Stream::drain(child.stderr.take());

    let started = Instant::now();
    let wait = if background {
        Duration::from_millis(100)
    } else {
        Duration::from_secs(boundary.timeout_seconds())
    };
    let deadline = started + wait;
    let mut nap = Duration::from_millis(1);
    let mut timed_out = false;
    let mut cancelled = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(error) => {
                stop(&mut child);
                let _ = child.wait();
                return Err(BashError::Process {
                    program,
                    reason: format!("waiting for it failed: {error}"),
                });
            }
        }
        if cancel.is_set() {
            cancelled = true;
            stop(&mut child);
            break child.wait().ok();
        }
        if Instant::now() >= deadline {
            if let Some(jobs) = jobs {
                let promoted = jobs
                    .promote(
                        command_line,
                        child,
                        stdout,
                        stderr,
                        started,
                        Duration::from_millis(boundary.command_budget_ms()),
                    )
                    .map_err(|error| BashError::Process {
                        program: program.clone(),
                        reason: error.to_string(),
                    })?;
                return Ok(Outcome {
                    enforcement: boundary.enforcement(),
                    code: promoted.is_none().then_some(1),
                    timed_out: false,
                    cancelled: false,
                    stdout: if promoted.is_none() {
                        format!(
                            "Promotion refused: the launch reached its ceiling of {MAX_RUNNING_JOBS} running jobs. Wait, collect or stop running work before promoting more."
                        )
                    } else {
                        String::new()
                    },
                    promoted,
                    stderr: String::new(),
                });
            }
            timed_out = true;
            stop(&mut child);
            break child.wait().ok();
        }
        thread::sleep(nap);
        nap = (nap * 2).min(MAX_NAP);
    };

    while !stdout.finished() || !stderr.finished() {
        if cancel.is_set() {
            cancelled = true;
            break;
        }
        if Instant::now() >= deadline {
            timed_out = true;
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }

    Ok(Outcome {
        enforcement: boundary.enforcement(),
        code: status.and_then(|status| status.code()),
        timed_out,
        cancelled,
        promoted: None,
        stdout: String::from_utf8_lossy(&stdout.collected()).into_owned(),
        stderr: String::from_utf8_lossy(&stderr.collected()).into_owned(),
    })
}

fn spawn_shell(
    boundary: &Boundary,
    session_temp: &Path,
    command: &str,
    descriptor: Option<i32>,
    retain_group: bool,
    control: Option<i32>,
) -> Result<Child, BashError> {
    let inherited = descriptor
        .map(|fd| std::fs::File::open(format!("/proc/self/fd/{fd}")))
        .transpose()
        .map_err(|error| BashError::Process {
            program: SHELL.to_owned(),
            reason: error.to_string(),
        })?;
    let descriptor = inherited.as_ref().map(AsRawFd::as_raw_fd);
    let mut invocation = invocation(boundary, session_temp, command)?;
    if descriptor.is_some() && boundary.enforcement() != Enforcement::Unsafe {
        let index = invocation.args.len() - 4;
        invocation.args.splice(
            index..index,
            [
                "--ro-bind-data".to_owned(),
                "198".to_owned(),
                session_temp.join("launch.json").display().to_string(),
            ],
        );
    }
    let program = invocation.program().to_owned();

    // No stdin: a command that reads one would hang the run. A process group of its own means
    // one kill takes everything it started.
    let parent = std::process::id();
    let launch = unsafe { libc::syscall(libc::SYS_pidfd_open, parent, 0) as i32 };
    if launch < 0 {
        return Err(BashError::Process {
            program,
            reason: std::io::Error::last_os_error().to_string(),
        });
    }
    use std::os::fd::FromRawFd;
    let launch = unsafe { std::os::fd::OwnedFd::from_raw_fd(launch) };
    let launch_fd = unsafe { libc::fcntl(launch.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 201) };
    if launch_fd < 0 {
        return Err(BashError::Process {
            program,
            reason: std::io::Error::last_os_error().to_string(),
        });
    }
    let launch = unsafe { std::os::fd::OwnedFd::from_raw_fd(launch_fd) };
    let launch_fd = launch.as_raw_fd();
    let mut command = Command::new(&program);
    unsafe {
        command.pre_exec(move || {
            // Linux PDEATHSIG follows the creating thread, not the launch process.
            if getppid() != parent as i32 {
                return Err(std::io::Error::from_raw_os_error(libc::ECHILD));
            }
            if prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            let mut blocked: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut blocked);
            libc::sigaddset(&mut blocked, SIGTERM);
            let mut previous: libc::sigset_t = std::mem::zeroed();
            if libc::sigprocmask(libc::SIG_BLOCK, &blocked, &mut previous) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            let fd = libc::open(c"/proc/thread-self/children".as_ptr(), libc::O_RDONLY);
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let supervisor = getpid();
            let root = fork();
            if root < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if root > 0 {
                // The supervisor must release Command's exec-error pipe before waiting.
                if dup2(fd, 199) < 0 || dup2(launch_fd, 200) < 0 {
                    _exit(127);
                }
                if close_range(3, 198, 0) != 0 || close_range(201, u32::MAX, 0) != 0 {
                    let error = std::io::Error::last_os_error();
                    kill(root, SIGKILL);
                    while waitpid(root, std::ptr::null_mut(), 0) < 0
                        && *libc::__errno_location() == libc::EINTR
                    {}
                    return Err(error);
                }
                let mut status = 0;
                loop {
                    let mut launch = libc::pollfd {
                        fd: 200,
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    if libc::poll(&mut launch, 1, 0) > 0 {
                        status = SIGTERM;
                        break;
                    }
                    let waited = waitpid(root, &mut status, libc::WNOHANG);
                    if waited == root {
                        break;
                    }
                    if waited < 0 && *libc::__errno_location() != libc::EINTR {
                        _exit(127);
                    }
                    let poll = libc::timespec {
                        tv_sec: 0,
                        tv_nsec: 25_000_000,
                    };
                    if libc::sigtimedwait(&blocked, std::ptr::null_mut(), &poll) == SIGTERM {
                        status = SIGTERM;
                        break;
                    }
                }
                // A reap exposes the next generation to `/proc/thread-self/children` on this thread.
                supervise_cleanup(199, if retain_group { supervisor } else { 0 });
                if status & 127 != 0 {
                    let terminating = status & 127;
                    signal(terminating, 0);
                    libc::sigemptyset(&mut blocked);
                    libc::sigaddset(&mut blocked, terminating);
                    libc::sigprocmask(libc::SIG_UNBLOCK, &blocked, std::ptr::null_mut());
                    kill(getpid(), terminating);
                    _exit(128 + terminating);
                }
                _exit((status >> 8) & 255);
            }
            libc::close(fd);
            libc::sigprocmask(libc::SIG_SETMASK, &previous, std::ptr::null_mut());
            if prctl(PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if getppid() != supervisor {
                return Err(std::io::Error::from_raw_os_error(libc::ECHILD));
            }
            if let Some(fd) = descriptor
                && (dup2(fd, 198) < 0 || fcntl(198, 2, 0) < 0)
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let input = match control {
        Some(fd) => {
            use std::os::fd::{BorrowedFd, OwnedFd};
            let fd: OwnedFd = unsafe { BorrowedFd::borrow_raw(fd) }
                .try_clone_to_owned()
                .map_err(|e| BashError::Process {
                    program: program.clone(),
                    reason: e.to_string(),
                })?;
            Stdio::from(fd)
        }
        None => Stdio::null(),
    };
    let child = command
        .args(invocation.args())
        .current_dir(boundary.workspace())
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|error| BashError::Process {
            program: program.clone(),
            reason: error.to_string(),
        })?;

    Ok(child)
}

mod persistent;
pub use persistent::Persistent;

fn stop(child: &mut Child) {
    unsafe {
        kill(child.id() as i32, SIGTERM);
    }
}

// In the forked child: stack storage and async-signal-safe syscalls only.
unsafe fn supervise_cleanup(fd: i32, retained_group: i32) {
    unsafe {
        loop {
            if libc::lseek(fd, 0, libc::SEEK_SET) < 0 {
                _exit(127);
            }
            let mut bytes = [0u8; 4096];
            let mut pid = 0i32;
            let mut swept = false;
            loop {
                let count = libc::read(fd, bytes.as_mut_ptr().cast(), bytes.len());
                if count < 0 {
                    if *libc::__errno_location() == libc::EINTR {
                        continue;
                    }
                    _exit(127);
                }
                if count == 0 {
                    if pid > 0 {
                        swept |= sweep_child(pid, retained_group);
                    }
                    break;
                }
                for &byte in &bytes[..count as usize] {
                    if byte.is_ascii_digit() {
                        pid = pid
                            .saturating_mul(10)
                            .saturating_add(i32::from(byte - b'0'));
                    } else if pid > 0 {
                        swept |= sweep_child(pid, retained_group);
                        pid = 0;
                    }
                }
            }
            if !swept {
                return;
            }
        }
    }
}

unsafe fn sweep_child(pid: i32, retained_group: i32) -> bool {
    unsafe {
        if retained_group > 0 && libc::getpgid(pid) == retained_group {
            return false;
        }
        kill(pid, SIGKILL);
        while waitpid(pid, std::ptr::null_mut(), 0) < 0 {
            match *libc::__errno_location() {
                libc::EINTR => continue,
                libc::ECHILD => break,
                _ => _exit(127),
            }
        }
        true
    }
}

// musl does not provide the close_range wrapper used by the supervisor.
unsafe fn close_range(first: u32, last: u32, flags: u32) -> i32 {
    unsafe { libc::syscall(libc::SYS_close_range, first, last, flags) as i32 }
}

unsafe extern "C" {
    fn dup2(old: i32, new: i32) -> i32;
    fn fcntl(fd: i32, command: i32, value: i32) -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
    fn prctl(option: i32, arg2: i32, arg3: i32, arg4: i32, arg5: i32) -> i32;
    fn getppid() -> i32;
    fn getpid() -> i32;
    fn fork() -> i32;
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    fn _exit(status: i32) -> !;
    fn signal(signum: i32, handler: usize) -> usize;
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use crate::config::Config;

    fn exercise(command: &str, timeout: u64, cancel: Cancel) -> (Outcome, tempfile::TempDir) {
        let temp = tempfile::tempdir().unwrap();
        let config = Config {
            timeout: Some(timeout),
            ..Config::default()
        };
        let boundary = Boundary::from_config(&config, temp.path(), Enforcement::Unsafe).unwrap();
        let command = command.replace(
            "MARKER",
            &temp.path().join("survivor").display().to_string(),
        );
        let outcome = run(&boundary, temp.path(), &command, &cancel).unwrap();
        (outcome, temp)
    }

    #[test]
    fn retained_group_belongs_to_launch_until_launch_cleanup() {
        const CHILD: &str = "SINDRI_RETAINED_GROUP_TEST";
        if std::env::var_os(CHILD).is_none() {
            let temp = tempfile::tempdir().unwrap();
            let status = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "bash::lifecycle_tests::retained_group_belongs_to_launch_until_launch_cleanup",
                    "--nocapture",
                ])
                .env(CHILD, temp.path())
                .status()
                .unwrap();
            assert!(status.success());
            let pid = std::fs::read_to_string(temp.path().join("pid")).unwrap();
            assert!(!Path::new(&format!("/proc/{}", pid.trim())).exists());
            return;
        }
        let temp = PathBuf::from(std::env::var_os(CHILD).unwrap());
        let config = Config {
            timeout: Some(5),
            ..Config::default()
        };
        let boundary = Boundary::from_config(&config, &temp, Enforcement::Unsafe).unwrap();
        let mut launch = LaunchCleanup::new().unwrap();
        let outcome = launch.run_retaining_group(
            &boundary, &temp,
            &format!("sleep 30 >/dev/null 2>&1 & echo $! > {}/pid; setsid sleep 30 >/dev/null 2>&1 & echo $! > {}/sibling; sleep 0.1; exit 7", temp.display(), temp.display()),
            &Cancel::default(),
        ).unwrap();
        assert_eq!(outcome.code, Some(7));
        assert!(!outcome.timed_out);
        let pid: i32 = std::fs::read_to_string(temp.join("pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let sibling = std::fs::read_to_string(temp.join("sibling")).unwrap();
        assert!(!Path::new(&format!("/proc/{}", sibling.trim())).exists());
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
        assert!(
            status
                .lines()
                .any(|line| line == format!("PPid:\t{}", std::process::id()))
        );
        assert_eq!(unsafe { libc::kill(pid, 0) }, 0);
        drop(launch);
        assert!(!Path::new(&format!("/proc/{pid}")).exists());
    }

    #[test]
    fn early_exit_reaps_children_owned_by_non_leader_threads() {
        let (outcome, _) = exercise(
            r#"python3 -c '
import os, threading, time
ready = threading.Event()
def worker():
    pid = os.fork()
    if pid == 0:
        os.setsid()
        time.sleep(30)
        os._exit(0)
    print(pid, flush=True)
    ready.set()
    time.sleep(30)
threading.Thread(target=worker).start()
ready.wait()
os._exit(7)
'"#,
            5,
            Cancel::default(),
        );
        assert_eq!(outcome.code, Some(7));
        for pid in outcome.stdout.lines() {
            let path = format!("/proc/{pid}");
            let survived = Path::new(&path).exists();
            if survived {
                unsafe {
                    kill(pid.parse().unwrap(), SIGKILL);
                }
            }
            assert!(!survived, "thread-owned child {pid} survived the call");
        }
    }

    #[test]
    fn cancellation_reaps_concurrent_thread_forks() {
        let temp = tempfile::tempdir().unwrap();
        let config = Config {
            timeout: Some(5),
            ..Config::default()
        };
        let boundary = Boundary::from_config(&config, temp.path(), Enforcement::Unsafe).unwrap();
        let cancel = Cancel::default();
        let trigger = cancel.clone();
        let ready = temp.path().join("ready");
        let observed = ready.clone();
        let monitor = thread::spawn(move || {
            while !observed.exists() {
                thread::yield_now();
            }
            trigger.now();
        });
        let command = format!(
            r#"python3 -c '
import os, threading, time
lock = threading.Lock()
count = 0
def worker():
    global count
    while True:
        with lock:
            pid = os.fork()
            if pid == 0:
                os.setsid()
                time.sleep(30)
                os._exit(0)
            print(pid, flush=True)
            count += 1
            if count == 16:
                open("{}", "w").close()
        time.sleep(0.001)
for _ in range(4):
    threading.Thread(target=worker).start()
time.sleep(30)
'"#,
            ready.display()
        );
        let outcome = run(&boundary, temp.path(), &command, &cancel).unwrap();
        monitor.join().unwrap();
        assert!(outcome.cancelled);
        assert!(outcome.stdout.lines().count() >= 16);
        for pid in outcome.stdout.lines() {
            let survived = Path::new(&format!("/proc/{pid}")).exists();
            if survived {
                unsafe {
                    kill(pid.parse().unwrap(), SIGKILL);
                }
            }
            assert!(
                !survived,
                "concurrently forked child {pid} survived cancellation"
            );
        }
    }

    #[test]
    fn root_early_exit_stops_detached_descendants() {
        let (outcome, temp) = exercise(
            "setsid sh -c 'sleep 1; echo alive > MARKER' >/dev/null 2>&1 & sleep 0.1; exit 7",
            5,
            Cancel::default(),
        );
        assert_eq!(outcome.code, Some(7));
        thread::sleep(Duration::from_millis(1200));
        assert!(!temp.path().join("survivor").exists());
    }
    #[test]
    fn pipe_retention_remains_under_timeout() {
        let (outcome, temp) = exercise(
            "setsid sh -c 'sleep 2; echo alive > MARKER' & wait",
            1,
            Cancel::default(),
        );
        assert!(outcome.timed_out);
        thread::sleep(Duration::from_millis(1500));
        assert!(!temp.path().join("survivor").exists());
    }

    #[test]
    fn cancellation_stops_forking_detached_descendants() {
        let cancel = Cancel::default();
        let trigger = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            trigger.now();
        });
        let (outcome, temp) = exercise(
            "while :; do setsid sh -c 'sleep 1; echo alive >> MARKER' & sleep 0.01; done",
            5,
            cancel,
        );
        assert!(outcome.cancelled);
        thread::sleep(Duration::from_millis(1200));
        assert!(!temp.path().join("survivor").exists());
    }
}
