use super::*;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

#[derive(Debug, Default)]
pub struct Persistent {
    state: Option<Session>,
    lost: bool,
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
    stdout: std::process::ChildStdout,
    stderr: std::process::ChildStderr,
}

fn drain(pipe: &mut (impl Read + AsRawFd), bytes: &mut Vec<u8>) {
    unsafe {
        libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK);
    }
    let mut chunk = [0; 8192];
    // Bound each sweep so a continuous writer cannot starve supervision.
    for _ in 0..128 {
        match pipe.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(count) => {
                let keep = count.min(crate::pipe::JOURNAL_STREAM_CAP.saturating_sub(bytes.len()));
                bytes.extend_from_slice(&chunk[..keep]);
            }
        }
    }
}

impl Persistent {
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
        if !cfg!(feature = "experimental-native-bash") {
            return Err(error(
                "persistent Bash foundation is unavailable: experimental-native-bash is not enabled; release compatibility remains unresolved",
            ));
        }
        if command.contains('\0') {
            return Err(error("Bash commands cannot contain NUL bytes"));
        }
        if self.lost {
            return Ok(Outcome {
                enforcement: boundary.enforcement(),
                code: Some(1),
                timed_out: false,
                cancelled: false,
                promoted: None,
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
                false,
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
            self.state = Some(Session {
                commands,
                _delivery: delivery,
                identity,
                control_identity,
                shell_pid,
                stdout: child.stdout.take().unwrap(),
                stderr: child.stderr.take().unwrap(),
                child,
                control,
            });
        }
        let session = self.state.as_mut().unwrap();
        let size = u32::try_from(command.len()).map_err(|_| error("Bash command is too large"))?;
        let mut record = size.to_ne_bytes().to_vec();
        record.extend_from_slice(command.as_bytes());
        let mut pending = record.as_slice();
        let started = Instant::now();
        let mut status = Vec::new();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut timed_out = false;
        let mut cancelled = false;
        let code = loop {
            drain(&mut session.stdout, &mut stdout);
            drain(&mut session.stderr, &mut stderr);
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
                Ok(1) if byte[0] == b'\n' => break String::from_utf8_lossy(&status).parse().ok(),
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
            cancelled = cancel.is_set();
            timed_out = started.elapsed() >= Duration::from_secs(boundary.timeout_seconds());
            if cancelled || timed_out {
                self.lost = true;
                break None;
            }
            thread::sleep(Duration::from_millis(1));
        };
        drain(&mut session.stdout, &mut stdout);
        drain(&mut session.stderr, &mut stderr);
        let stdout = String::from_utf8_lossy(&stdout).into_owned();
        let mut stderr = String::from_utf8_lossy(&stderr).into_owned();
        if self.lost {
            stderr.push_str("\npersistent shell lost command readiness; subsequent Bash calls are unavailable\n");
            self.state.take();
        }
        Ok(Outcome {
            enforcement: boundary.enforcement(),
            code,
            timed_out,
            cancelled,
            promoted: None,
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
