use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How long a reader gets to see the end of its pipe once the program has ended: a grandchild left
/// holding it cannot hold the call open.
const GRACE: Duration = Duration::from_millis(250);

pub const JOURNAL_STREAM_CAP: usize = 4 * 1024 * 1024;

#[derive(Default)]
struct Sink {
    bytes: Vec<u8>,
    journal: Option<(std::fs::File, usize)>,
    tail: Option<std::path::PathBuf>,
    recent: Vec<u8>,
}

impl Sink {
    fn append(&mut self, bytes: &[u8]) {
        if let Some(path) = &self.tail {
            self.recent.extend_from_slice(bytes);
            let excess = self.recent.len().saturating_sub(1024);
            self.recent.drain(..excess);
            let temporary = path.with_extension("tmp");
            if std::fs::write(&temporary, &self.recent).is_ok() {
                let _ = std::fs::rename(temporary, path);
            }
        }
        if let Some((file, written)) = &mut self.journal {
            let count = bytes.len().min(JOURNAL_STREAM_CAP.saturating_sub(*written));
            if file.write_all(&bytes[..count]).is_ok() {
                *written += count;
            }
        } else {
            self.bytes.extend_from_slice(bytes);
        }
    }
}

pub struct Stream {
    sink: Arc<Mutex<Sink>>,
    keeping: Arc<AtomicBool>,
    reader: JoinHandle<()>,
}

impl Stream {
    pub fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> Stream {
        let sink = Arc::new(Mutex::new(Sink::default()));
        let collected = Arc::clone(&sink);
        let keeping = Arc::new(AtomicBool::new(true));
        let held = Arc::clone(&keeping);
        let reader = thread::spawn(move || {
            let Some(mut pipe) = pipe else {
                return;
            };
            let mut chunk = [0u8; 8 * 1024];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => return,
                    Ok(read) => {
                        if held.load(Ordering::Relaxed) {
                            collected
                                .lock()
                                .expect("the sink is not poisoned")
                                .append(&chunk[..read]);
                        }
                    }
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => return,
                }
            }
        });
        Stream {
            sink,
            keeping,
            reader,
        }
    }

    /// Stops keeping what is still to come: the stream goes on being read, so the program writing
    /// it never blocks on a full pipe, and a program that outlives its call cannot grow the sink.
    pub fn forget(&self) {
        self.keeping.store(false, Ordering::Relaxed);
    }

    pub fn journal(&self, path: &Path) -> std::io::Result<u64> {
        let mut sink = self.sink.lock().expect("the sink is not poisoned");
        let mut file = std::fs::File::create(path)?;
        let count = sink.bytes.len().min(JOURNAL_STREAM_CAP);
        file.write_all(&sink.bytes[..count])?;
        if path.file_name().is_some_and(|name| name == "out") {
            let tail = path.with_file_name("tail");
            sink.recent = sink.bytes[sink.bytes.len().saturating_sub(1024)..].to_vec();
            std::fs::write(&tail, &sink.recent)?;
            sink.tail = Some(tail);
        }
        sink.bytes.clear();
        sink.journal = Some((file, count));
        Ok(count as u64)
    }

    pub fn finished(&self) -> bool {
        self.reader.is_finished()
    }

    pub fn collected(self) -> Vec<u8> {
        self.forget();
        self.sink
            .lock()
            .expect("the sink is not poisoned")
            .bytes
            .clone()
    }

    pub fn finish(self) -> Vec<u8> {
        let deadline = Instant::now() + GRACE;
        while !self.reader.is_finished() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        self.sink
            .lock()
            .expect("the sink is not poisoned")
            .bytes
            .clone()
    }
}

pub fn first_line(said: &[u8]) -> String {
    let text = String::from_utf8_lossy(said);
    let whole = match text.rfind('\n') {
        Some(end) => &text[..=end],
        None => &text,
    };
    whole
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests;
