use super::*;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone, Copy)]
pub enum Exhaustion {
    Clock,
    Output,
}

#[derive(Debug, Default)]
pub struct Persistent {
    state: Option<Session>,
    lost: bool,
    captured: Arc<AtomicU64>,
    asynchronous: bool,
    clock: Arc<AtomicU64>,
    fatal: Arc<AtomicBool>,
    clock_limit: Arc<AtomicU64>,
    output_limit: Arc<AtomicU64>,
}

#[derive(Debug)]
struct Session {
    child: Child,
    control: UnixStream,
    commands: std::fs::File,
    _delivery: tempfile::TempDir,
    shell_pid: u32,
    identity: Vec<u8>,
    control_identity: std::path::PathBuf,
    stdout: Capture,
    stderr: Capture,
    supervision: Supervision,
}

#[derive(Debug)]
struct Capture {
    bytes: Arc<Mutex<Vec<u8>>>,
    stopped: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
    fd: i32,
}

impl Capture {
    fn start(mut pipe: impl Read + AsRawFd + Send + 'static, total: Arc<AtomicU64>) -> Self {
        unsafe {
            libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK);
        }
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let stopped = Arc::new(AtomicBool::new(false));
        let buffer = bytes.clone();
        let stop = stopped.clone();
        let fd = pipe.as_raw_fd();
        let worker = thread::spawn(move || {
            let mut chunk = [0; 8192];
            while !stop.load(Ordering::Acquire) {
                let mut bytes = buffer.lock().unwrap();
                match pipe.read(&mut chunk) {
                    Ok(0) => {
                        drop(bytes);
                        thread::sleep(Duration::from_millis(1));
                    }
                    Ok(count) => {
                        total.fetch_add(count as u64, Ordering::AcqRel);
                        let keep = count.min(crate::pipe::CAPTURE_CAP.saturating_sub(bytes.len()));
                        bytes.extend_from_slice(&chunk[..keep]);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        drop(bytes);
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        });
        Self {
            bytes,
            stopped,
            worker: Some(worker),
            fd,
        }
    }

    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.bytes.lock().unwrap())
    }

    fn flush(&self) {
        // A live writer must not delay foreground completion indefinitely.
        for _ in 0..128 {
            let bytes = self.bytes.lock().unwrap();
            let mut pending: libc::c_int = 0;
            let result = unsafe { libc::ioctl(self.fd, libc::FIONREAD, &mut pending) };
            drop(bytes);
            if result != 0 || pending == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Debug)]
struct Supervision {
    stopped: Arc<AtomicBool>,
    foreground: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for Supervision {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn active_descendants(pid: u32, shell: u32) -> bool {
    let children =
        std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap_or_default();
    children
        .split_whitespace()
        .filter_map(|pid| pid.parse::<u32>().ok())
        .any(|pid| {
            if pid == shell || find_bash(pid) == Some(shell) {
                active_descendants(pid, shell)
            } else {
                true
            }
        })
}

impl Persistent {
    pub fn allowance(&self, clock: Duration, output: u64) {
        if self.fatal.load(Ordering::Acquire) {
            return;
        }
        self.clock_limit.store(
            clock.as_nanos().min(u64::MAX as u128) as u64,
            Ordering::Release,
        );
        self.output_limit.store(output, Ordering::Release);
    }

    pub fn spending(&self) -> (Duration, u64) {
        (
            Duration::from_nanos(self.clock.load(Ordering::Acquire)),
            self.captured_bytes(),
        )
    }

    pub fn budget_exhausted(&self) -> Option<Exhaustion> {
        self.fatal.load(Ordering::Acquire).then(|| {
            if self.clock.load(Ordering::Acquire) >= self.clock_limit.load(Ordering::Acquire) {
                Exhaustion::Clock
            } else {
                Exhaustion::Output
            }
        })
    }
    pub fn captured_bytes(&self) -> u64 {
        self.captured.load(Ordering::Acquire)
    }

    pub fn is_new(&self) -> bool {
        self.state.is_none() && !self.lost
    }
    pub fn stop(&mut self) {
        self.lost = true;
        self.state.take();
    }

    pub fn run(
        &mut self,
        boundary: &Boundary,
        temp: &Path,
        command: &str,
        cancel: &Cancel,
        descriptor: Option<i32>,
    ) -> Result<Outcome, BashError> {
        let error = |reason: &str| BashError::Process {
            program: SHELL.into(),
            reason: reason.into(),
        };
        if command.contains('\0') {
            return Err(error("Bash commands cannot contain NUL bytes"));
        }
        if self.lost || self.fatal.load(Ordering::Acquire) {
            return Ok(Outcome {
                enforcement: boundary.enforcement(),
                code: Some(1),
                timed_out: false,
                cancelled: false,
                stdout: String::new(),
                stderr: "persistent shell unavailable; state was lost".into(),
            });
        }
        if self.state.is_none() {
            let (control, remote) = UnixStream::pair().map_err(|e| error(&e.to_string()))?;
            control
                .set_nonblocking(true)
                .map_err(|e| error(&e.to_string()))?;
            let delivery = tempfile::Builder::new()
                .prefix("bash-")
                .tempdir_in(temp)
                .map_err(|e| error(&e.to_string()))?;
            let path = delivery.path().join("commands");
            let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
            if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
                return Err(error(&std::io::Error::last_os_error().to_string()));
            }
            use std::os::unix::fs::OpenOptionsExt;
            let commands = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&path)
                .map_err(|e| error(&e.to_string()))?;
            let driver = delivery.path().join("driver.so");
            std::fs::write(
                &driver,
                include_bytes!(concat!(env!("OUT_DIR"), "/sindri-bash.so")),
            )
            .map_err(|e| error(&e.to_string()))?;
            let quote = |path: &Path| path.display().to_string().replace('\'', "'\\''");
            let bootstrap = format!(
                "[[ $BASH_VERSION == '{}' ]] || {{ printf 'unsupported Bash version\\n' >&2; exit 125; }}; exec 3<&0; exec 0</dev/null; exec 4<'{}'; enable -f '{}' sindri_driver && sindri_driver",
                env!("SINDRI_BASH_VERSION"),
                quote(&path),
                quote(&driver)
            );
            let mut child = spawn_shell(
                boundary,
                temp,
                &bootstrap,
                descriptor,
                Some(remote.as_raw_fd()),
            )?;
            let mut ready = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(5);
            while ready.len() < 6 && !ready.ends_with(b"\n") {
                let mut byte = [0];
                match (&control).read(&mut byte) {
                    Ok(1) => ready.push(byte[0]),
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(1))
                    }
                    _ => {
                        stop(&mut child);
                        let _ = child.wait();
                        self.lost = true;
                        return Err(error("persistent shell failed to become ready"));
                    }
                }
            }
            if ready != b"ready\n" {
                stop(&mut child);
                let _ = child.wait();
                self.lost = true;
                return Err(error("invalid persistent shell readiness"));
            }
            let shell_pid = match find_bash(child.id()) {
                Some(pid) => pid,
                None => {
                    stop(&mut child);
                    let _ = child.wait();
                    self.lost = true;
                    return Err(error("cannot locate persistent Bash"));
                }
            };
            let identity = std::fs::read(format!("/proc/{shell_pid}/cmdline"))
                .map_err(|e| error(&e.to_string()))?;
            let control_identity = std::fs::read_link(format!("/proc/{shell_pid}/fd/3"))
                .map_err(|e| error(&e.to_string()))?;
            let stopped = Arc::new(AtomicBool::new(false));
            let foreground = Arc::new(AtomicBool::new(false));
            let supervision = Supervision {
                stopped: stopped.clone(),
                foreground: foreground.clone(),
                worker: Some(thread::spawn({
                    let clock = self.clock.clone();
                    let captured = self.captured.clone();
                    let fatal = self.fatal.clone();
                    let pid = child.id();
                    if self.clock_limit.load(Ordering::Acquire) == 0 {
                        self.allowance(
                            Duration::from_millis(boundary.command_budget_ms()),
                            boundary.output_budget_bytes(),
                        );
                    }
                    let clock_limit = self.clock_limit.clone();
                    let output_limit = self.output_limit.clone();
                    move || {
                        let mut previous = Instant::now();
                        while !stopped.load(Ordering::Acquire) {
                            thread::sleep(Duration::from_millis(5));
                            let now = Instant::now();
                            if foreground.load(Ordering::Acquire)
                                || active_descendants(pid, shell_pid)
                            {
                                clock.fetch_add(
                                    now.duration_since(previous)
                                        .as_nanos()
                                        .min(u64::MAX as u128)
                                        as u64,
                                    Ordering::AcqRel,
                                );
                            }
                            previous = now;
                            if clock.load(Ordering::Acquire) >= clock_limit.load(Ordering::Acquire)
                                || captured.load(Ordering::Acquire)
                                    >= output_limit.load(Ordering::Acquire)
                            {
                                fatal.store(true, Ordering::Release);
                                unsafe {
                                    libc::kill(pid as i32, libc::SIGTERM);
                                }
                                break;
                            }
                        }
                    }
                })),
            };
            self.state = Some(Session {
                supervision,
                commands,
                _delivery: delivery,
                identity,
                control_identity,
                shell_pid,
                stdout: Capture::start(child.stdout.take().unwrap(), self.captured.clone()),
                stderr: Capture::start(child.stderr.take().unwrap(), self.captured.clone()),
                child,
                control,
            });
        }
        let session = self.state.as_mut().unwrap();
        session
            .supervision
            .foreground
            .store(true, Ordering::Release);
        let size = u32::try_from(command.len()).map_err(|_| error("Bash command is too large"))?;
        let mut record = size.to_ne_bytes().to_vec();
        record.extend_from_slice(command.as_bytes());
        let mut pending = record.as_slice();
        let started = Instant::now();
        let earlier = descendants(session.child.id());
        let mut interruption = None;
        let mut status = Vec::new();
        let mut timed_out = false;
        let mut cancelled = false;
        let code = loop {
            if !pending.is_empty() {
                match session.commands.write(pending) {
                    Ok(0) => {
                        self.lost = true;
                        break None;
                    }
                    Ok(count) => pending = &pending[count..],
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => {
                        self.lost = true;
                        break None;
                    }
                }
            }
            let mut byte = [0];
            match session.control.read(&mut byte) {
                Ok(1) if byte[0] == b'a' && status.is_empty() => self.asynchronous = true,
                Ok(1) if byte[0] == b'\n' => {
                    if interruption.is_some() {
                        let deadline = Instant::now() + Duration::from_millis(250);
                        while interrupt_foreground(
                            session.child.id(),
                            session.shell_pid,
                            &earlier,
                            libc::SIGKILL,
                        ) != Ok(false)
                        {
                            if Instant::now() >= deadline {
                                self.lost = true;
                                break;
                            }
                            thread::sleep(Duration::from_millis(1));
                        }
                    }
                    break String::from_utf8_lossy(&status).parse().ok();
                }
                Ok(1) if status.len() < 3 && byte[0].is_ascii_digit() => status.push(byte[0]),
                Ok(1) => {
                    self.lost = true;
                    break None;
                }
                Ok(0) => {
                    self.lost = true;
                    break session
                        .child
                        .try_wait()
                        .ok()
                        .flatten()
                        .and_then(|s| s.code());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                _ => {
                    self.lost = true;
                    break None;
                }
            }
            if std::fs::read_link(format!("/proc/{}/fd/3", session.shell_pid))
                .map_or(true, |identity| identity != session.control_identity)
                || !is_bash(session.shell_pid)
                || std::fs::read(format!("/proc/{}/cmdline", session.shell_pid))
                    .is_ok_and(|identity| identity != session.identity)
            {
                self.lost = true;
                if std::fs::read_link(format!("/proc/{}/exe", session.shell_pid)).is_err() {
                    break session.child.wait().ok().and_then(|status| status.code());
                }
                break None;
            }
            if let Ok(Some(exit)) = session.child.try_wait() {
                self.lost = true;
                break exit.code();
            }
            if interruption.is_none() {
                cancelled = cancel.is_set();
                timed_out = started.elapsed() >= Duration::from_secs(boundary.timeout_seconds());
                if cancelled || timed_out {
                    interruption = Some(Instant::now());
                }
            }
            if let Some(interrupted) = interruption {
                let elapsed = interrupted.elapsed();
                if elapsed >= Duration::from_secs(1) || !pending.is_empty() {
                    self.lost = true;
                    break None;
                }
                let signal = if elapsed < Duration::from_millis(250) {
                    libc::SIGINT
                } else {
                    libc::SIGKILL
                };
                match interrupt_foreground(session.child.id(), session.shell_pid, &earlier, signal)
                {
                    Err(()) => {
                        self.lost = true;
                        break None;
                    }
                    // No unprotected descendant is running, so Bash itself is blocked in a builtin
                    // such as `wait` on jobs it was told to protect. Releasing those jobs keeps the
                    // shell; the alternative is losing the launch's shell and every job with it.
                    Ok(false) if signal == libc::SIGKILL => {
                        for pid in descendants(session.shell_pid) {
                            unsafe {
                                libc::kill(pid as i32, libc::SIGKILL);
                            }
                        }
                    }
                    Ok(_) => {}
                }
            }
            thread::sleep(Duration::from_millis(1));
        };
        session
            .supervision
            .foreground
            .store(false, Ordering::Release);
        self.asynchronous |= active_descendants(session.child.id(), session.shell_pid);
        session.stdout.flush();
        session.stderr.flush();
        let stdout = session.stdout.take();
        let stderr = session.stderr.take();
        let capped =
            stdout.len() == crate::pipe::CAPTURE_CAP || stderr.len() == crate::pipe::CAPTURE_CAP;
        let mut stdout = String::from_utf8_lossy(&stdout).into_owned();
        let mut stderr = String::from_utf8_lossy(&stderr).into_owned();
        if self.asynchronous && (!stdout.is_empty() || !stderr.is_empty()) {
            stdout.insert_str(0, "[unassigned asynchronous shell output; shared stdout/stderr, not attributable to this command]\n");
        }
        if capped {
            stderr.push_str("\n[shell output preview reached its retention limit; additional captured bytes may have been discarded]\n");
        }
        if self.lost {
            stderr.push_str("\npersistent shell lost command readiness; subsequent Bash calls are unavailable\n");
            self.state.take();
        }
        Ok(Outcome {
            enforcement: boundary.enforcement(),
            code,
            timed_out,
            cancelled,
            stdout,
            stderr,
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        stop(&mut self.child);
        let _ = self.child.wait();
    }
}

fn is_bash(pid: u32) -> bool {
    std::fs::read_link(format!("/proc/{pid}/exe"))
        .is_ok_and(|path| path.file_name().is_some_and(|name| name == "bash"))
}

fn find_bash(pid: u32) -> Option<u32> {
    if is_bash(pid) {
        return Some(pid);
    }
    let children = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).ok()?;
    children
        .split_whitespace()
        .filter_map(|pid| pid.parse().ok())
        .find_map(find_bash)
}

fn descendants(pid: u32) -> Vec<u32> {
    let mut found = Vec::new();
    let mut pending = vec![pid];
    while let Some(parent) = pending.pop() {
        if let Ok(children) =
            std::fs::read_to_string(format!("/proc/{parent}/task/{parent}/children"))
        {
            for child in children
                .split_whitespace()
                .filter_map(|pid| pid.parse::<u32>().ok())
            {
                found.push(child);
                pending.push(child);
            }
        }
    }
    found
}

fn interrupt_foreground(
    supervisor: u32,
    shell: u32,
    earlier: &[u32],
    signal: i32,
) -> Result<bool, ()> {
    let mut protected = earlier.to_vec();
    for &pid in earlier {
        if find_bash(pid) != Some(shell) {
            protected.extend(descendants(pid));
        }
    }
    let children = descendants(supervisor);
    let current = descendants(shell);
    // An adopted worker could have forked from earlier work after the snapshot.
    // Without ancestry history, killing it cannot honestly preserve that work.
    if earlier.iter().any(|&pid| pid != shell)
        && children
            .iter()
            .any(|pid| !protected.contains(pid) && !current.contains(pid))
    {
        return Err(());
    }
    let mut active = false;
    for child in children {
        if !protected.contains(&child) {
            let stat = std::fs::read_to_string(format!("/proc/{child}/stat")).unwrap_or_default();
            if stat.is_empty()
                || stat
                    .rsplit_once(") ")
                    .is_some_and(|(_, fields)| fields.starts_with('Z'))
            {
                continue;
            }
            active = true;
            unsafe {
                libc::kill(child as i32, signal);
            }
        }
    }
    Ok(active)
}
