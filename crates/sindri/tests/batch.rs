use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use sindri_core::bash::BWRAP;
use tempfile::TempDir;

const ANTHROPIC: &str =
    include_str!("../../sindri-core/tests/fixtures/providers/anthropic_stream.sse");

const COPILOT_CHAT: &str =
    include_str!("../../sindri-core/tests/fixtures/providers/copilot_chat_stream.sse");

const COPILOT_RESPONSES: &str =
    include_str!("../../sindri-core/tests/fixtures/providers/openai_responses_stream.sse");

const COPILOT_ANSWER: &str = "Hello from Copilot";

const SESSION: &str = "tid=recorded_copilot_session";

const BAD_REQUEST: &str = r#"{"error":{"message":"unknown model","type":"invalid_request_error"}}"#;

const ANSWER: &str = "Hello world";

#[derive(Clone, Copy)]
struct Reply {
    status: u16,
    content_type: &'static str,
    body: &'static str,
}

impl Reply {
    fn stream(body: &'static str) -> Reply {
        Reply {
            status: 200,
            content_type: "text/event-stream",
            body,
        }
    }

    fn refusal(status: u16, body: &'static str) -> Reply {
        Reply {
            status,
            content_type: "application/json",
            body,
        }
    }
}

struct Wire {
    port: u16,
    seen: Arc<Mutex<Vec<String>>>,
    arrived: Receiver<()>,
    _replies: Vec<Reply>,
}

impl Wire {
    fn answering(replies: Vec<Reply>) -> Wire {
        Wire::start(replies, None)
    }

    fn holding(replies: Vec<Reply>) -> (Wire, Sender<()>) {
        let (release, gate) = channel();
        (Wire::start(replies, Some(gate)), release)
    }

    fn start(replies: Vec<Reply>, gate: Option<Receiver<()>>) -> Wire {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("a bound address").port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (arrived, arrivals) = channel();
        let log = Arc::clone(&seen);
        let keeping = replies.clone();
        std::thread::spawn(move || {
            for (index, stream) in listener.incoming().enumerate() {
                let Ok(mut stream) = stream else { break };
                let request = read_request(&mut stream);
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(request);
                let _ = arrived.send(());
                if let Some(gate) = &gate {
                    let _ = gate.recv_timeout(Duration::from_secs(10));
                }
                let reply = replies[index.min(replies.len().saturating_sub(1))];
                let _ = write_reply(&mut stream, reply);
            }
        });
        Wire {
            port,
            seen,
            arrived: arrivals,
            _replies: keeping,
        }
    }

    fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn wait_for_request(&self) {
        self.arrived
            .recv_timeout(Duration::from_secs(10))
            .expect("a request should reach the wire");
    }

    fn requests(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

fn read_request(stream: &mut TcpStream) -> String {
    let mut request = Vec::new();
    let mut buffer = [0u8; 1024];
    while split(&request).is_none() {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => return String::from_utf8_lossy(&request).into_owned(),
            Ok(read) => request.extend_from_slice(&buffer[..read]),
        }
    }
    let (head, mut body) = split(&request).expect("a head, once the blank line is read");
    let promised = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())?
        })
        .unwrap_or(0);
    while body < promised {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                request.extend_from_slice(&buffer[..read]);
                body += read;
            }
        }
    }
    String::from_utf8_lossy(&request).into_owned()
}

fn split(request: &[u8]) -> Option<(String, usize)> {
    let end = request
        .windows(4)
        .position(|window| window == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&request[..end]).into_owned();
    Some((head, request.len() - (end + 4)))
}

fn write_reply(stream: &mut TcpStream, reply: Reply) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {} OK\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        reply.status,
        reply.content_type,
        reply.body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(reply.body.as_bytes())?;
    stream.flush()
}

struct Ground {
    /// Held so the directories outlive the paths that name them.
    _root: TempDir,
    workspace: PathBuf,
    state: PathBuf,
    config: PathBuf,
}

impl Ground {
    fn new() -> Ground {
        let root = tempfile::tempdir().expect("a temp ground");
        let workspace = root.path().join("workspace");
        let state = root.path().join("state");
        let config = root.path().join("config");
        for path in [&workspace, &state, &config] {
            std::fs::create_dir_all(path).expect("a directory");
        }
        Ground {
            _root: root,
            workspace,
            state,
            config,
        }
    }

    fn launch(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sindri"));
        command
            .env_clear()
            .env("PATH", path())
            .env("XDG_CONFIG_HOME", &self.config)
            .env("XDG_STATE_HOME", &self.state)
            .env("HOME", &self.config)
            .current_dir(&self.workspace);
        if sandbox_refusal().is_some() {
            command.arg("--yolo-unsafe");
        }
        command
    }

    fn command(&self) -> Command {
        let mut command = self.launch();
        command
            .env("SINDRI_PROVIDER", "anthropic")
            .env("SINDRI_MODEL", "claude-sonnet-4-6")
            .env("ANTHROPIC_API_KEY", "sk-ant-the-recorded-one");
        command
    }

    fn enforcement(&self) -> &'static str {
        match sandbox_refusal() {
            None => "bubblewrap",
            Some(_) => "unsafe",
        }
    }

    fn asking(&self, wire: &Wire, prompt: &str) -> Command {
        let mut command = self.command();
        command
            .env("SINDRI_BASE_URL", wire.base_url())
            .args(["-b", prompt]);
        command
    }

    fn sessions(&self) -> Vec<PathBuf> {
        let root = self.state.join("sindri").join("sessions");
        let mut found: Vec<PathBuf> = std::fs::read_dir(root)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .collect()
            })
            .unwrap_or_default();
        found.sort();
        found
    }

    fn signed_in(&self) -> &Ground {
        let directory = self.config.join("sindri").join("auth");
        std::fs::create_dir_all(&directory).expect("the auth directory");
        let record = format!(
            r#"{{"token":"{SESSION}","expires_at":4000000000,"endpoints":{{"api":"https://api.githubcopilot.com"}}}}"#
        );
        let path = directory.join("copilot.json");
        std::fs::write(&path, record).expect("the sign-in record");
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600))
            .expect("an owner-only record");
        self
    }

    fn copilot(&self, wire: &Wire, prompt: &str) -> Command {
        let mut command = self.launch();
        command
            .env("SINDRI_PROVIDER", "copilot")
            .env("SINDRI_MODEL", "gpt-4o")
            .env("SINDRI_BASE_URL", wire.base_url())
            .args(["-b", prompt]);
        command
    }

    fn session(&self) -> PathBuf {
        let sessions = self.sessions();
        assert_eq!(sessions.len(), 1, "every run records exactly one session");
        sessions[0].clone()
    }
}

fn path() -> String {
    std::env::var("PATH").expect("this machine has a PATH")
}

fn sandbox_refusal() -> Option<&'static str> {
    static REFUSAL: OnceLock<Option<String>> = OnceLock::new();
    REFUSAL
        .get_or_init(|| {
            let refusal = probe();
            if let Some(problem) = &refusal {
                let line = format!(
                    "skip batch: this machine cannot confine a command ({problem})\n  \
                     every run here boots with --yolo-unsafe, so batch mode's contract is \
                     proved unconfined and the sandbox tier is what this run leaves uncovered\n"
                );
                let _ = std::io::stderr().write_all(line.as_bytes());
            }
            refusal
        })
        .as_deref()
}

/// The checks `scripts/sandbox-probe.sh` makes, in its order, with the network in the argv as
/// boot's own invocation has it.
fn probe() -> Option<String> {
    let version = match Command::new(BWRAP).arg("--version").output() {
        Ok(version) => version,
        Err(error) => return Some(format!("bwrap not on PATH: {error}")),
    };
    if !version.status.success() {
        return Some(format!("bwrap --version: {}", said(&version)));
    }
    let made = Command::new(BWRAP)
        .args([
            "--unshare-all",
            "--share-net",
            "--die-with-parent",
            "--ro-bind",
            "/",
            "/",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--",
            "true",
        ])
        .output();
    match made {
        Err(error) => Some(format!("bwrap could not be run: {error}")),
        Ok(made) if !made.status.success() => Some(format!(
            "bwrap cannot create an unprivileged sandbox: {}",
            said(&made)
        )),
        Ok(_) => None,
    }
}

fn said(output: &std::process::Output) -> String {
    let stderr = text(&output.stderr);
    let stderr = stderr.trim();
    match stderr.is_empty() {
        true => output.status.to_string(),
        false => stderr.to_owned(),
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The words a script pipes in, to a child that may have refused them already: a closed pipe is
/// the refusal, not a failure.
fn pipe_words(child: &mut Child, words: &[u8]) {
    let mut taken = child.stdin.take().expect("a piped stdin");
    if let Err(error) = taken.write_all(words) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::BrokenPipe,
            "the pipe takes the words: {error}"
        );
    }
}

fn lines(output: &str) -> Vec<&str> {
    output.lines().filter(|line| !line.is_empty()).collect()
}

fn object(stdout: &str) -> (serde_json::Value, &str) {
    let line = stdout
        .strip_suffix('\n')
        .expect("the object ends with one newline");
    assert!(!line.contains('\n'), "one object on one line: {stdout}");
    let value = serde_json::from_str(line).expect("the line is one JSON object");
    (value, line)
}

#[test]
fn a_prompt_is_answered_on_stdout_with_exactly_one_newline() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let output = ground
        .asking(&wire, "triage this")
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(0), "an answer");
    assert_eq!(
        text(&output.stdout),
        format!("{ANSWER}\n"),
        "the answer and exactly one newline, and nothing else"
    );
    assert!(
        !text(&output.stderr).contains(ANSWER),
        "chatter goes to stderr and the answer never does: {}",
        text(&output.stderr)
    );
    assert!(
        ground.session().join("session.json").exists(),
        "a run records the session it was"
    );
}

#[test]
fn a_batch_run_writes_no_recall_beside_the_session_it_records() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let output = ground
        .asking(&wire, "triage this")
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(0), "an answer");
    assert!(
        ground.session().join("session.json").exists(),
        "the run records the session it was"
    );
    assert!(
        !ground.state.join("sindri").join("recall.jsonl").exists(),
        "a launch with no composer has no draft to hand words back to, so it writes no recall"
    );
}

#[test]
fn a_batch_run_asks_one_prompt_and_carries_nothing_from_before_it() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    ground
        .asking(&wire, "triage this")
        .output()
        .expect("the binary should run");

    let asked = wire.requests();
    assert_eq!(asked.len(), 1, "one prompt is one request: {asked:?}");
    let (_, body) = asked[0]
        .split_once("\r\n\r\n")
        .expect("the request's head and its body");
    let body: serde_json::Value = serde_json::from_str(body).expect("a wire's body is JSON");
    assert_eq!(
        body["messages"].as_array().map(Vec::len),
        Some(1),
        "and the one message in it is the prompt: {}",
        asked[0]
    );
}

#[test]
fn a_run_that_answered_records_its_turn_and_why_it_stopped() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    ground
        .asking(&wire, "triage this")
        .output()
        .expect("the binary should run");

    let session = std::fs::read_to_string(ground.session().join("session.json"))
        .expect("the session document");
    let document: serde_json::Value = serde_json::from_str(&session).expect("a JSON document");
    assert_eq!(document["stopped"], "final", "{session}");
    assert_eq!(document["turns"], 1, "{session}");
    assert_eq!(
        document["usage"]["input"], 11,
        "the tokens the wire reported are the tokens the record keeps: {session}"
    );

    let transcript =
        std::fs::read_to_string(ground.session().join("transcript.jsonl")).expect("the transcript");
    let entries: Vec<serde_json::Value> = transcript
        .lines()
        .map(|line| serde_json::from_str(line).expect("an entry"))
        .collect();
    let kinds: Vec<&str> = entries
        .iter()
        .map(|entry| entry["kind"].as_str().expect("a kind"))
        .collect();
    assert_eq!(
        kinds,
        ["prompt", "turn", "reasoning", "assistant", "stop"],
        "what was asked, the turn and the thought behind it, the answer, then why the run \
         stopped: {transcript}"
    );
    let thought = entries
        .iter()
        .find(|entry| entry["kind"] == "reasoning")
        .unwrap_or_else(|| panic!("the reasoning the wire streamed is kept: {transcript}"));
    assert_eq!(
        thought["text"], "Let me think.",
        "as the words the wire streamed, and nothing else: {transcript}"
    );
}

#[test]
fn a_run_records_the_prompt_it_was_asked() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    ground
        .asking(&wire, "triage this")
        .output()
        .expect("the binary should run");

    let transcript =
        std::fs::read_to_string(ground.session().join("transcript.jsonl")).expect("the transcript");
    let first: serde_json::Value = serde_json::from_str(
        transcript
            .lines()
            .next()
            .unwrap_or_else(|| panic!("a recorded run writes something: {transcript}")),
    )
    .expect("an entry");
    assert_eq!(
        first,
        serde_json::json!({"kind": "prompt", "text": "triage this"}),
        "the words the reader asked are the record's own first fact: {transcript}"
    );
}

const MASK: &str = "«redacted»";

#[test]
fn a_secret_in_the_prompt_is_masked_in_the_record_and_where_it_is_shown() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);
    let key = "sk-ant-the-recorded-one";

    ground
        .asking(&wire, &format!("use {key} to call the wire"))
        .output()
        .expect("the binary should run");

    let transcript =
        std::fs::read_to_string(ground.session().join("transcript.jsonl")).expect("the transcript");
    assert!(
        !transcript.contains(key),
        "the record is a window that cannot carry a secret: {transcript}"
    );
    assert!(
        transcript.contains(&format!("use {MASK} to call the wire")),
        "and the words it does carry are masked whole: {transcript}"
    );

    let shown = ground
        .launch()
        .args(["sessions", "show"])
        .output()
        .expect("the binary should run");
    assert_eq!(shown.status.code(), Some(0));
    let said = text(&shown.stdout);
    assert!(
        said.contains(&format!("use {MASK} to call the wire")),
        "and showing the run back says the same: {said}"
    );
    assert!(
        !said.contains(key),
        "with nothing of the secret in it: {said}"
    );
}

#[test]
fn a_run_records_the_thinking_its_ask_sends() {
    for (launched, thinks) in [(Some("true"), true), (Some("false"), false), (None, false)] {
        let ground = Ground::new();
        let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);
        let mut command = ground.asking(&wire, "say hello");
        if let Some(value) = launched {
            command.env("SINDRI_THINKING", value);
        }

        let output = command.output().expect("the binary should run");
        assert_eq!(
            output.status.code(),
            Some(0),
            "SINDRI_THINKING={launched:?}: {}",
            text(&output.stderr)
        );

        let written = std::fs::read_to_string(ground.session().join("session.json"))
            .expect("the session document");
        let document: serde_json::Value = serde_json::from_str(&written).expect("a JSON document");
        assert_eq!(
            document["thinking"],
            serde_json::json!(thinks),
            "a run launched with {launched:?} says whether it thinks rather than leaving \
             the field out: {written}"
        );
        assert_eq!(
            wire.requests()[0].contains(r#""thinking""#),
            thinks,
            "and the value recorded is the value its ask sends: {:?}",
            wire.requests()[0]
        );
    }
}

#[test]
fn a_piped_stdin_is_context_that_follows_the_prompt() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let mut child = ground
        .asking(&wire, "triage this")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary should start");
    child
        .stdin
        .take()
        .expect("a piped stdin")
        .write_all(b"three things went wrong\n")
        .expect("the piped context");
    let output = child.wait_with_output().expect("the binary should finish");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let body = &wire.requests()[0];
    let prompt = body
        .find("triage this")
        .unwrap_or_else(|| panic!("the prompt is what was asked: {body}"));
    let context = body
        .find("three things went wrong")
        .unwrap_or_else(|| panic!("the pipe is context, and it was read: {body}"));
    assert!(
        prompt < context,
        "the piped context is appended after the prompt, not before it: {body}"
    );
}

#[test]
fn with_no_prompt_the_pipe_is_the_prompt() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let mut child = ground
        .command()
        .env("SINDRI_BASE_URL", wire.base_url())
        .arg("-b")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary should start");
    child
        .stdin
        .take()
        .expect("a piped stdin")
        .write_all(b"what failed overnight\n")
        .expect("the piped prompt");
    let output = child.wait_with_output().expect("the binary should finish");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), format!("{ANSWER}\n"));
    assert!(
        wire.requests()[0].contains("what failed overnight"),
        "the pipe is the prompt when no prompt was given: {}",
        wire.requests()[0]
    );
}

#[test]
fn a_batch_run_with_no_prompt_at_all_is_a_usage_error() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let output = ground
        .command()
        .env("SINDRI_BASE_URL", wire.base_url())
        .arg("-b")
        .stdin(Stdio::null())
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(2), "a usage error");
    assert!(
        output.stdout.is_empty(),
        "a refused launch writes nothing to stdout: {}",
        text(&output.stdout)
    );
    assert!(
        text(&output.stderr).contains("prompt"),
        "the refusal says what is missing: {}",
        text(&output.stderr)
    );
}

#[test]
fn a_prompt_of_nothing_at_all_is_a_usage_error() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let output = ground
        .command()
        .env("SINDRI_BASE_URL", wire.base_url())
        .args(["-b", "   "])
        .stdin(Stdio::null())
        .output()
        .expect("the binary should run");

    assert_eq!(
        output.status.code(),
        Some(2),
        "whitespace is not a prompt: {}",
        text(&output.stderr)
    );
    assert!(
        wire.requests().is_empty(),
        "nothing was asked of a wire that had nothing to ask"
    );
}

#[test]
fn a_pipe_is_words_to_ask_and_never_a_credential() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let mut child = ground
        .command()
        .env_remove("ANTHROPIC_API_KEY")
        .env("SINDRI_BASE_URL", wire.base_url())
        .args(["-b", "triage this"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary should start");
    pipe_words(&mut child, b"sk-ant-a-prompt-that-looks-like-a-key\n");
    let output = child.wait_with_output().expect("the binary should finish");

    let err = text(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(2),
        "a run with no key is refused rather than fed the pipe: {err}"
    );
    assert!(
        err.contains("api_key"),
        "and the refusal names the key that is missing: {err}"
    );
    assert!(
        !ground.config.join("sindri").join("config.toml").exists(),
        "the pipe was not written down as a credential"
    );
    assert!(output.stdout.is_empty(), "and nothing reached stdout");
}

#[test]
fn a_pipe_without_a_batch_flag_is_refused() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let mut child = ground
        .command()
        .env("SINDRI_BASE_URL", wire.base_url())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary should start");
    pipe_words(&mut child, b"triage this\n");
    let output = child.wait_with_output().expect("the binary should finish");

    assert_eq!(output.status.code(), Some(2), "a pipe needs -b");
    assert!(
        output.stdout.is_empty(),
        "and nothing reaches stdout: {}",
        text(&output.stdout)
    );
    assert!(
        wire.requests().is_empty(),
        "nothing was asked of a wire in a launch that was refused"
    );
}

#[test]
fn a_launch_with_no_prompt_accepts_json_and_verbose_and_writes_nothing_to_stdout() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let output = ground
        .command()
        .env("SINDRI_BASE_URL", wire.base_url())
        .args(["--format", "json", "-v"])
        .stdin(Stdio::null())
        .output()
        .expect("the binary should run");

    assert_eq!(
        output.status.code(),
        Some(2),
        "off a terminal a launch with no prompt is a refusal"
    );
    assert!(
        output.stdout.is_empty(),
        "and an object a launch cannot claim is never written: {}",
        text(&output.stdout)
    );
}

#[test]
fn a_json_run_prints_one_compact_object_and_nothing_else() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let output = ground
        .asking(&wire, "triage this")
        .args(["--format", "json"])
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    let (value, line) = object(&stdout);
    assert_eq!(value["answer"], ANSWER, "{line}");
    assert_eq!(value["stopped"], "final", "{line}");
    assert_eq!(value["turns"], 1, "{line}");
    assert_eq!(value["model"], "claude-sonnet-4-6", "{line}");
    assert_eq!(
        value["enforcement"],
        ground.enforcement(),
        "the object names the posture the run took, and this run took the one it was \
         handed: {line}"
    );
    assert_eq!(value["usage"]["input"], 11, "{line}");
    assert_eq!(
        value["session"],
        ground
            .session()
            .file_name()
            .expect("the GUID names the directory")
            .to_string_lossy()
            .as_ref(),
        "the session field is the directory a script joins on: {line}"
    );
    assert!(
        !text(&output.stderr).contains("answer"),
        "the object is stdout's alone: {}",
        text(&output.stderr)
    );
}

#[test]
fn verbose_puts_the_run_on_stderr_and_ends_with_the_session_guid() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let output = ground
        .asking(&wire, "triage this")
        .arg("-v")
        .output()
        .expect("the binary should run");

    let err = text(&output.stderr);
    let written = lines(&err);
    assert!(
        written.len() > 1,
        "the run is on stderr, line by line: {err}"
    );
    let guid = ground
        .session()
        .file_name()
        .expect("the GUID names the directory")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        written.last().copied(),
        Some(guid.as_str()),
        "the last line of -v is the session GUID: {err}"
    );
    assert!(
        err.contains("claude-sonnet-4-6"),
        "and the run it was, named as the config named it: {err}"
    );
    assert_eq!(
        text(&output.stdout),
        format!("{ANSWER}\n"),
        "-v changes stderr and never stdout"
    );
}

#[test]
fn a_wire_that_refuses_exits_one_and_writes_nothing_to_stdout() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::refusal(400, BAD_REQUEST)]);

    let output = ground
        .asking(&wire, "triage this")
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(1), "a model or provider error");
    assert!(
        output.stdout.is_empty(),
        "a failed run writes nothing at all to stdout: {}",
        text(&output.stdout)
    );
    assert!(
        text(&output.stderr).contains("unknown model"),
        "the wire's own words reach stderr: {}",
        text(&output.stderr)
    );
}

#[test]
fn a_json_run_that_failed_reports_why_and_leaves_the_answer_out() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::refusal(400, BAD_REQUEST)]);

    let output = ground
        .asking(&wire, "triage this")
        .args(["--format", "json"])
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(1));
    let stdout = text(&output.stdout);
    let (value, line) = object(&stdout);
    assert_eq!(value["stopped"], "error", "{line}");
    assert!(
        value.get("answer").is_none() && !line.contains("null"),
        "a field the run knows nothing about is left out, never null: {line}"
    );
}

#[test]
fn a_session_that_cannot_be_created_is_a_setup_failure() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);
    let blocked = ground._root.path().join("not-a-directory");
    std::fs::write(&blocked, b"").expect("a file where a directory would go");

    let output = ground
        .asking(&wire, "triage this")
        .env("XDG_STATE_HOME", &blocked)
        .output()
        .expect("the binary should run");

    assert_eq!(
        output.status.code(),
        Some(3),
        "a sandbox or setup failure: {}",
        text(&output.stderr)
    );
    assert!(output.stdout.is_empty(), "and nothing on stdout");
}

#[test]
fn a_turn_cap_that_leaves_no_turn_exits_one_hundred() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let output = ground
        .asking(&wire, "triage this")
        .env("SINDRI_MAX_TURNS", "0")
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(100), "the turn cap");
    assert!(
        output.stdout.is_empty(),
        "the cap is not an answer, so nothing is printed as one: {}",
        text(&output.stdout)
    );
    assert!(
        wire.requests().is_empty(),
        "and no request was made, because no turn was started"
    );
}

#[test]
fn a_run_that_reached_its_cap_says_the_cap_it_reached_on_its_one_line() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let output = ground
        .asking(&wire, "triage this")
        .env("SINDRI_MAX_TURNS", "0")
        .output()
        .expect("the binary should run");

    assert!(
        text(&output.stderr).contains("sindri: the run reached its cap of 0 turns"),
        "the stop states the cap it reached, so no front end words it: {}",
        text(&output.stderr)
    );
}

#[test]
fn a_command_budget_of_no_time_exits_one_hundred_and_one() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);

    let output = ground
        .asking(&wire, "triage this")
        .env("SINDRI_COMMAND_BUDGET_MS", "0")
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(101), "a spent budget");
    assert!(output.stdout.is_empty(), "{}", text(&output.stdout));
}

#[test]
fn a_signal_stops_the_run_with_nothing_on_stdout() {
    let ground = Ground::new();
    let (wire, release) = Wire::holding(vec![Reply::stream(ANTHROPIC)]);

    let child = ground
        .asking(&wire, "triage this")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary should start");

    wire.wait_for_request();
    signal(&child);
    std::thread::sleep(Duration::from_millis(100));
    let _ = release.send(());
    let output = child.wait_with_output().expect("the binary should finish");

    assert_eq!(
        output.status.code(),
        Some(130),
        "a cancellation with nothing on stdout: {}",
        text(&output.stderr)
    );
    assert!(output.stdout.is_empty(), "{}", text(&output.stdout));

    let document = std::fs::read_to_string(ground.session().join("session.json"))
        .expect("the session document");
    assert!(
        document.contains(r#""stopped": "cancelled""#),
        "the record's stop reason is the user's word: {document}"
    );

    let directory = ground.session();
    let guid = directory
        .file_name()
        .expect("a session directory is named by its GUID")
        .to_string_lossy()
        .into_owned();
    let read_back = Command::new(env!("CARGO_BIN_EXE_sindri"))
        .env_clear()
        .env("XDG_STATE_HOME", &ground.state)
        .env("HOME", &ground.config)
        .args(["sessions", "show", &guid])
        .output()
        .expect("the binary should run");
    assert_eq!(
        read_back.status.code(),
        Some(0),
        "the cancelled session reads back: {}",
        text(&read_back.stderr)
    );
    assert!(
        text(&read_back.stdout).contains("cancelled"),
        "and says the user's word stopped it: {}",
        text(&read_back.stdout)
    );
}

fn signal(child: &Child) {
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("`kill` should run");
    assert!(status.success(), "the signal should be delivered");
}

#[test]
fn a_signed_in_copilot_answers_a_prompt_on_the_chat_route() {
    let ground = Ground::new();
    ground.signed_in();
    let wire = Wire::answering(vec![Reply::stream(COPILOT_CHAT)]);

    let output = ground
        .copilot(&wire, "say hello")
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), format!("{COPILOT_ANSWER}\n"));

    let request = &wire.requests()[0];
    assert!(
        request.starts_with("POST /chat/completions "),
        "a name that asks for no other route is served by Chat Completions: {request}"
    );
    let head = request.to_lowercase();
    assert!(
        head.contains(&format!("authorization: bearer {}", SESSION.to_lowercase())),
        "the session the store holds is what the wire is asked with: {request}"
    );
    for name in ["editor-version", "copilot-integration-id", "user-agent"] {
        assert!(
            head.contains(name),
            "the editor identity rig stamps rides along: {request}"
        );
    }

    let document = std::fs::read_to_string(ground.session().join("session.json"))
        .expect("the session document");
    assert!(
        document.contains(r#""route": "chat""#),
        "the route the run answered on is kept, so a mystery is debuggable: {document}"
    );
    assert!(
        document.contains(r#""provider": "copilot""#),
        "and the wire it answered on: {document}"
    );
}

#[test]
fn a_named_route_takes_a_signed_in_copilot_to_the_other_endpoint() {
    let ground = Ground::new();
    ground.signed_in();
    let wire = Wire::answering(vec![Reply::stream(COPILOT_RESPONSES)]);

    let output = ground
        .copilot(&wire, "say hello")
        .args(["--route", "responses"])
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let request = &wire.requests()[0];
    assert!(
        request.starts_with("POST /responses "),
        "the route a person named is the route the run takes: {request}"
    );
    let document = std::fs::read_to_string(ground.session().join("session.json"))
        .expect("the session document");
    assert!(
        document.contains(r#""route": "responses""#),
        "and the record says which endpoint answered it: {document}"
    );
}

#[test]
fn a_copilot_session_reaches_no_window_a_run_writes() {
    let ground = Ground::new();
    ground.signed_in();
    let wire = Wire::answering(vec![Reply::stream(COPILOT_CHAT)]);

    let output = ground
        .copilot(&wire, "say hello")
        .args(["--format", "json"])
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    let (report, line) = object(&stdout);
    assert_eq!(
        report["usage"]["input"],
        serde_json::json!(12),
        "the usage the wire reported is in the object: {line}"
    );

    let session = ground.session();
    let record = std::fs::read_to_string(session.join("session.json")).expect("the document");
    let transcript =
        std::fs::read_to_string(session.join("transcript.jsonl")).expect("the transcript");
    for (window, written) in [
        ("stdout", line.to_owned()),
        ("stderr", text(&output.stderr)),
        ("session.json", record),
        ("transcript.jsonl", transcript),
    ] {
        assert!(
            !written.contains(SESSION),
            "a copilot session is a secret and never rides {window}: {written}"
        );
    }
}

#[test]
fn a_copilot_run_with_no_sign_in_names_the_command_that_signs_in() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(COPILOT_CHAT)]);

    let output = ground
        .copilot(&wire, "say hello")
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(1), "a provider error");
    assert!(output.stdout.is_empty(), "{}", text(&output.stdout));
    assert!(
        text(&output.stderr).contains("sindri auth login copilot"),
        "the failure names the one command that fixes it: {}",
        text(&output.stderr)
    );
    assert!(
        wire.requests().is_empty(),
        "and nothing was sent without a session: {:?}",
        wire.requests()
    );
}

const TOOL_USE: &str =
    include_str!("../../sindri-core/tests/fixtures/providers/anthropic_tool_use.sse");

#[test]
fn a_reply_that_asks_for_the_files_in_the_folder_runs_bash_and_answers_with_what_it_printed() {
    let ground = Ground::new();
    std::fs::write(ground.workspace.join("note.txt"), "hello").expect("a file to list");
    let wire = Wire::answering(vec![Reply::stream(TOOL_USE), Reply::stream(ANTHROPIC)]);

    let output = ground
        .asking(&wire, "List files in this folder")
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(0), "an answer, not a stop");
    assert_eq!(
        text(&output.stdout),
        format!("{ANSWER}\n"),
        "the answer is the words of the turn that followed the call"
    );

    let asked = wire.requests();
    assert_eq!(
        asked.len(),
        2,
        "the run asks again with what the call printed"
    );
    assert!(
        asked[0].contains("\"name\":\"bash\""),
        "the wire is told the run's `bash` tool: {}",
        asked[0]
    );

    let transcript =
        std::fs::read_to_string(ground.session().join("transcript.jsonl")).expect("the transcript");
    let kinds: Vec<String> = transcript
        .lines()
        .map(|line| {
            let entry: serde_json::Value = serde_json::from_str(line).expect("an entry");
            entry["kind"].as_str().expect("a kind").to_owned()
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "prompt",
            "turn",
            "call",
            "result",
            "assistant",
            "turn",
            "reasoning",
            "assistant",
            "stop"
        ],
        "the call and what came of it are facts of the turn they ran in, and the thought the \
         second turn was thought through is a fact of its own: {transcript}"
    );
    assert!(
        transcript.contains("note.txt"),
        "the file the command printed is what the record keeps: {transcript}"
    );
    assert!(
        asked[1].contains("note.txt") && asked[1].contains("tool_use_id"),
        "and the wire is told it against the call that asked: {}",
        asked[1]
    );
}

const REACH_OUT: &str = "if (exec 3<>/dev/tcp/1.1.1.1/80) 2>/dev/null; then printf 'reached\\n'; else printf 'blocked\\n'; fi";

#[test]
fn a_launch_asked_for_network_isolation_commands_no_network_and_its_child_launch_inherits_it() {
    if let Some(reason) = sandbox_refusal() {
        eprintln!("NOT VERIFIED: network isolation prerequisite: {reason}");
        return;
    }
    let ground = Ground::new();
    let directory = ground.config.join("sindri");
    std::fs::create_dir_all(&directory).expect("the config directory");
    std::fs::write(directory.join("config.toml"), "network_isolation = true\n")
        .expect("a config asking for isolation");
    let child = format!(
        "env -i PATH=\"$PATH\" SINDRI_LAUNCH=\"$SINDRI_LAUNCH\" \"$SINDRI_EXECUTABLE\" \
         -b 'isolated child brief' --format json </dev/null >\"$TMPDIR/child.json\" \
         2>\"$TMPDIR/child.err\"; printf 'child-exit=%s\\n' \"$?\"; \
         cp -R \"$TMPDIR/children/sindri/sessions\" {}",
        ground.workspace.join("child-sessions").display()
    );
    let parent = format!("printf 'parent:'; {REACH_OUT}; {child}");
    let wire = Wire::answering(vec![bash_reply(&parent), Reply::stream(ANTHROPIC)]);

    let output = ground
        .asking(&wire, "Reach out from here and start a launch of your own")
        .env("SINDRI_TIMEOUT", "60")
        .env("SINDRI_COMMAND_BUDGET_MS", "120000")
        .output()
        .expect("the binary should run");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let transcript =
        std::fs::read_to_string(ground.session().join("transcript.jsonl")).expect("the transcript");
    assert!(
        transcript.contains("parent:blocked"),
        "a command inside an isolated launch reaches no host: {transcript}"
    );
    let asked = wire.requests();
    assert_eq!(
        asked.len(),
        2,
        "only the parent's own requests reach the wire: the child launch asks from inside the \
         sandbox's network, where no route leaves: {}",
        asked.len()
    );
    assert!(
        asked[0].contains("Commands run with no network"),
        "the wire is told commands have no network: {}",
        asked[0]
    );
    assert!(
        transcript.contains("child-exit=") && !transcript.contains("child-exit=0"),
        "the child launch ran and stayed inside the sandbox's network: {transcript}"
    );

    let own = std::fs::read_to_string(ground.session().join("session.json"))
        .expect("the parent's own document");
    let own: serde_json::Value = serde_json::from_str(&own).expect("the parent's own document");
    assert_eq!(
        own["enforcement"],
        serde_json::json!("bubblewrap"),
        "the parent launch confined its commands too: {own}"
    );
    assert_eq!(
        own["network"],
        serde_json::json!("isolated"),
        "the parent's own record says network isolated: {own}"
    );
    let children = std::fs::read_dir(ground.workspace.join("child-sessions"))
        .expect("the child launch recorded a session of its own")
        .map(|entry| entry.expect("a child session").path())
        .collect::<Vec<_>>();
    assert_eq!(children.len(), 1, "the child launch records one session");
    let child_document = std::fs::read_to_string(children[0].join("session.json"))
        .expect("the child's own document");
    let child_document: serde_json::Value =
        serde_json::from_str(&child_document).expect("the child's own document");
    assert_eq!(
        child_document["enforcement"],
        serde_json::json!("bubblewrap"),
        "the child launch confined itself too: {child_document}"
    );
    assert_eq!(
        child_document["network"],
        serde_json::json!("isolated"),
        "the child launch inherits the isolation, and its own record says so: {child_document}"
    );
}

fn bash_reply(command: &str) -> Reply {
    bash_arguments_reply(serde_json::json!({"command": command}))
}

fn bash_arguments_reply(arguments: serde_json::Value) -> Reply {
    let input = arguments.to_string();
    let body = TOOL_USE.replace(
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"command\\\":\"}}\n\nevent: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\" \\\"ls\\\"}\"}}",
        &format!("data: {}", serde_json::json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":input}})),
    );
    assert_ne!(body, TOOL_USE);
    Reply::stream(Box::leak(body.into_boxed_str()))
}

#[test]
fn a_child_refuses_an_agent_writable_launch_substitution() {
    let ground = Ground::new();
    let forged = ground.workspace.join("launch.json");
    std::fs::write(&forged, r#"{"config":{},"boundary":{"writable":{"paths":[]},"timeout_seconds":10,"command_budget_ms":1000,"output_budget_bytes":1000,"enforcement":"unsafe"},"workspace":"/","environment":{}}"#).unwrap();
    let output = ground
        .command()
        .env("SINDRI_LAUNCH", &forged)
        .args(["-b", "child brief"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        text(&output.stderr).contains("untrusted inherited launch"),
        "{}",
        text(&output.stderr)
    );
    assert!(output.stdout.is_empty());
}

#[test]
fn bash_launches_a_fresh_child_with_effective_settings_and_authorized_edits() {
    single_child(false);
}

#[test]
fn nested_sandbox_child_preserves_the_writable_boundary() {
    if let Some(reason) = sandbox_refusal() {
        eprintln!("NOT VERIFIED: nested sandbox prerequisite: {reason}");
        return;
    }
    single_child(true);
}

fn single_child(sandboxed: bool) {
    let ground = Ground::new();
    let recipe = group_recipe("'child-only-brief'").replace(
        "env -i",
        "env -i HOME=/nonexistent XDG_STATE_HOME=/nonexistent SINDRI_MODEL=conflicting SINDRI_MAX_TURNS=1",
    );
    let mut runner = format!(
        "cat > \"$TMPDIR/runner.sh\" <<'RUNNER'\n{recipe}\nRUNNER\nbash \"$TMPDIR/runner.sh\"; cp -R \"$TMPDIR/children/sindri/sessions\" child-sessions"
    );
    runner = format!(
        "test \"$(stat -Lc %a \"$SINDRI_LAUNCH\")\" = 600 || exit 8; if printf '{{}}' > \"$SINDRI_LAUNCH\" 2>/dev/null; then exit 9; fi; {runner}"
    );
    let outside = ground._root.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    if sandboxed {
        runner = format!(
            "printf '{{}}' > \"$TMPDIR/forged-launch.json\"; SINDRI_LAUNCH=\"$TMPDIR/forged-launch.json\" \"$SINDRI_EXECUTABLE\" -b tampered >\"$TMPDIR/tampered.out\" 2>\"$TMPDIR/tampered.err\"; test $? -ne 0 || exit 10; grep -q 'untrusted inherited launch' \"$TMPDIR/tampered.err\" || exit 11; {runner}"
        );
        runner = format!("cd {}; {runner}", outside.display());
        runner = runner.replace(
            "cp -R",
            &format!("cd {}; cp -R", ground.workspace.display()),
        );
    }

    if !sandboxed {
        runner = format!("cd {}; {runner}", outside.display());
        runner = runner.replace(
            "cp -R",
            &format!("cd {}; cp -R", ground.workspace.display()),
        );
    }

    let artifact = ground.workspace.join("shared-deliverable.txt");
    let child_command = if sandboxed {
        format!(
            "printf authorized > {}; printf shared > {}; if printf forbidden > denied.txt 2>/dev/null; then exit 9; fi",
            ground.workspace.join("child-edit.txt").display(),
            artifact.display()
        )
    } else {
        format!(
            "printf authorized > {}; printf relative > relative.txt",
            ground.workspace.join("child-edit.txt").display()
        )
    };
    let repo_skill = ground.workspace.join(".agents/skills/local-check");
    std::fs::create_dir_all(&repo_skill).unwrap();
    std::fs::write(
        repo_skill.join("SKILL.md"),
        "---\nname: local-check\ndescription: local check\n---\n# Local check\nparent-loaded-marker\n",
    )
    .unwrap();
    let skill_body = TOOL_USE
        .replace("\"name\":\"bash\"", "\"name\":\"skill\"")
        .replace("command", "name")
        .replace("ls", "local-check");
    let wire = Wire::answering(vec![
        Reply::stream(Box::leak(skill_body.into_boxed_str())),
        bash_reply(&runner),
        bash_reply(&child_command),
        Reply::stream(ANTHROPIC),
        Reply::stream(ANTHROPIC),
    ]);
    let mut command = ground.asking(&wire, "parent-private-history");
    if !sandboxed && sandbox_refusal().is_none() {
        command.arg("--yolo-unsafe");
    }
    let output = command
        .env("SINDRI_MAX_TURNS", "7")
        .env("SINDRI_TIMEOUT", "40")
        .env("SINDRI_COMMAND_BUDGET_MS", "60000")
        .env("SINDRI_OUTPUT_BUDGET_BYTES", "99999")
        .args([
            "--api-key",
            "cli-child-secret",
            "--context-window",
            "200000",
            "--format",
            "json",
        ])
        .output()
        .expect("parent launch");
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(
        std::fs::read_to_string(ground.workspace.join("child-edit.txt")).expect("child edit"),
        "authorized"
    );
    assert!(!outside.join("denied.txt").exists());
    let requests = wire.requests();
    assert_eq!(
        requests.len(),
        5,
        "{}",
        std::fs::read_to_string(ground.session().join("transcript.jsonl")).unwrap()
    );
    assert!(requests[2].contains("child-only-brief"));
    assert!(!requests[2].contains("parent-private-history"));
    assert!(requests[2].contains("cli-child-secret"));
    assert!(requests[2].contains("local-check"));
    assert!(requests[1].contains("parent-loaded-marker"));
    assert!(!requests[2].contains("parent-loaded-marker"));
    let children = std::fs::read_dir(ground.workspace.join("child-sessions"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(children.len(), 1);
    assert_ne!(children[0].file_name(), ground.session().file_name());
    let child_document = std::fs::read_to_string(children[0].join("session.json")).unwrap();
    assert!(child_document.contains("claude-sonnet-4-6"));
    assert!(!child_document.contains("cli-child-secret"));
    let document: serde_json::Value = serde_json::from_str(&child_document).unwrap();
    assert_eq!(document["workspace"], outside.to_str().unwrap());
    if !sandboxed {
        assert_eq!(
            std::fs::read_to_string(outside.join("relative.txt")).unwrap(),
            "relative"
        );
    }
    assert_eq!(document["policy"]["timeout_seconds"], 40);
    assert_eq!(document["policy"]["command_budget_ms"], 60000);
    assert_eq!(document["policy"]["output_budget_bytes"], 99999);
    assert_eq!(document["dials"]["max_turns"], 7);
    assert_eq!(
        document["enforcement"],
        if sandboxed { "bubblewrap" } else { "unsafe" }
    );
    let child_transcript = std::fs::read_to_string(children[0].join("transcript.jsonl")).unwrap();
    assert!(child_transcript.contains("child-only-brief"));
    assert!(!child_transcript.contains("parent-private-history"));
    let transcript =
        std::fs::read_to_string(ground.session().join("transcript.jsonl")).expect("parent record");
    assert!(transcript.contains("brief=0 exit=0"), "{transcript}");
    assert!(transcript.contains("Hello world"));
    assert!(!transcript.contains("cli-child-secret"));
    assert!(!text(&output.stdout).contains("cli-child-secret"));
    assert!(!text(&output.stderr).contains("cli-child-secret"));
    assert!(
        ground
            .session()
            .join("tmp")
            .read_dir()
            .unwrap()
            .next()
            .is_none()
    );
}

#[test]
fn a_bash_child_inherits_copilot_signing_and_cli_route_without_secret_argv() {
    let ground = Ground::new();
    ground.signed_in();
    let runner = r#"env -i PATH="$PATH" SINDRI_LAUNCH="$SINDRI_LAUNCH" "$SINDRI_EXECUTABLE" -b 'signed-child' --format json </dev/null >"$TMPDIR/signed.json" 2>"$TMPDIR/signed.stderr"; printf 'child-exit=%s\n' "$?"; cat "$TMPDIR/signed.json""#;
    let tool = serde_json::json!({"id":"call_child","type":"function","function":{"name":"bash","arguments":serde_json::json!({"command":runner}).to_string()}});
    let stream = format!(
        "data: {}\n\ndata: [DONE]\n\n",
        serde_json::json!({"id":"chatcmpl-parent","object":"chat.completion.chunk","created":0,"model":"gpt-4o","choices":[{"index":0,"delta":{"role":"assistant","tool_calls":[{"index":0,"id":tool["id"],"type":"function","function":tool["function"]}]},"finish_reason":"tool_calls"}]})
    );
    let wire = Wire::answering(vec![
        Reply::stream(Box::leak(stream.into_boxed_str())),
        Reply::stream(COPILOT_CHAT),
        Reply::stream(COPILOT_CHAT),
    ]);
    let output = ground
        .copilot(&wire, "parent-signing")
        .args(["--route", "chat", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let requests = wire.requests();
    assert_eq!(
        requests.len(),
        3,
        "{}",
        std::fs::read_to_string(ground.session().join("transcript.jsonl")).unwrap()
    );
    assert!(requests[1].contains("signed-child"));
    assert!(requests[1].contains("/chat/completions"));
    assert!(requests[1].contains(SESSION));
    let transcript = std::fs::read_to_string(ground.session().join("transcript.jsonl")).unwrap();
    assert!(transcript.contains("child-exit=0"), "{transcript}");
    assert!(!transcript.contains(SESSION));
    assert!(!text(&output.stdout).contains(SESSION));
    assert!(!text(&output.stderr).contains(SESSION));
}

#[test]
fn parallel_briefs_share_accessible_deliverables_and_collect_complete_sparse_answers() {
    parallel_briefs(false);
}

#[test]
fn nested_sandbox_parallel_briefs_collect_complete_answers() {
    if let Some(reason) = sandbox_refusal() {
        eprintln!("NOT VERIFIED: nested sandbox prerequisite: {reason}");
        return;
    }
    parallel_briefs(true);
}

fn parallel_briefs(sandboxed: bool) {
    let ground = Ground::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let recipe = group_recipe("'parallel-alpha' 'parallel-beta'");
    let runner = format!(
        "cat > \"$TMPDIR/runner.sh\" <<'RUNNER'\n{recipe}\nRUNNER\nbash \"$TMPDIR/runner.sh\"; cp -R \"$TMPDIR/children/sindri/sessions\" child-sessions; cp -R \"$TMPDIR\"/subagents.* collected"
    );
    let (sent, received) = channel();
    let expected = (0..300)
        .map(|i| format!("verified detail {i:03}\n"))
        .collect::<String>();
    let answer = expected.clone();
    std::thread::spawn(move || {
        let (mut parent, _) = listener.accept().unwrap();
        read_request(&mut parent);
        write_reply(&mut parent, bash_reply(&runner)).unwrap();
        let mut children = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_request(&mut stream);
            children.push((stream, request));
        }
        for (mut stream, request) in children {
            let body: serde_json::Value =
                serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
            let prompt = body["messages"][0]["content"][0]["text"].as_str().unwrap();
            let directory = prompt
                .split("Shared artifact directory: ")
                .nth(1)
                .expect("shared directory in brief")
                .lines()
                .next()
                .unwrap();
            let id = if prompt.contains("parallel-alpha") {
                "alpha"
            } else {
                "beta"
            };
            let command = format!(
                "printf 'bulky {id}' > '{directory}/{id}.txt'; printf 'edit {id}' > {id}.txt; printf intermediate-chatter"
            );
            write_reply(&mut stream, bash_reply(&command)).unwrap();
        }
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            read_request(&mut stream);
            let encoded = serde_json::to_string(&answer).unwrap();
            let body = ANTHROPIC
                .replace("\"text\":\"Hello \"", &format!("\"text\":{encoded}"))
                .replace("\"text\":\"world\"", "\"text\":\"\"");
            write_reply(&mut stream, Reply::stream(Box::leak(body.into_boxed_str()))).unwrap();
        }
        let (mut stream, _) = listener.accept().unwrap();
        let request = read_request(&mut stream);
        sent.send(request).unwrap();
        write_reply(&mut stream, Reply::stream(ANTHROPIC)).unwrap();
    });
    let mut command = ground.command();
    if !sandboxed && sandbox_refusal().is_none() {
        command.arg("--yolo-unsafe");
    }
    let output = command
        .env("SINDRI_BASE_URL", format!("http://127.0.0.1:{port}"))
        .env("SINDRI_TIMEOUT", "15")
        .env("SINDRI_OUTPUT_BUDGET_BYTES", "99999")
        .args(["-b", "private-parent-context", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let request = received
        .recv_timeout(Duration::from_secs(2))
        .expect("parallel group completed");
    let body: serde_json::Value =
        serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    let results = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|message| message["content"].as_array().into_iter().flatten())
        .flat_map(|block| block["content"].as_array().into_iter().flatten())
        .filter_map(|block| block["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(results.contains("brief=0 exit=0"), "{results}");
    assert!(results.contains("brief=1 exit=0"), "{results}");
    assert_eq!(
        results.matches(&expected).count(),
        2,
        "complete answers: {results}"
    );
    assert!(!results.contains("intermediate-chatter"));
    for id in ["alpha", "beta"] {
        assert_eq!(
            std::fs::read_to_string(ground.workspace.join(format!("{id}.txt"))).unwrap(),
            format!("edit {id}")
        );
        assert_eq!(
            std::fs::read_to_string(ground.workspace.join(format!("collected/{id}.txt"))).unwrap(),
            format!("bulky {id}")
        );
    }
    let sessions = std::fs::read_dir(ground.workspace.join("child-sessions"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(sessions.len(), 2);
    assert_ne!(sessions[0], sessions[1]);
    for session in sessions {
        assert_ne!(session.file_name(), ground.session().file_name());
        let transcript = std::fs::read_to_string(session.join("transcript.jsonl")).unwrap();
        assert!(!transcript.contains("private-parent-context"));
    }
    for i in 0..2 {
        let json: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(ground.workspace.join(format!("collected/{i}.json"))).unwrap(),
        )
        .unwrap();
        assert_eq!(json["answer"], expected);
        assert!(
            ground
                .workspace
                .join(format!("collected/{i}.stderr"))
                .exists()
        );
    }
}

fn group_recipe(briefs: &str) -> String {
    let skill = include_str!("../../sindri-core/skills/subagents/SKILL.md");
    let recipe = skill
        .split("```bash\n")
        .nth(1)
        .unwrap()
        .split("```")
        .next()
        .unwrap();
    let start = recipe.find("briefs=(").unwrap();
    let end = start + recipe[start..].find("\npids=()").unwrap();
    format!("{}briefs=({briefs}){}", &recipe[..start], &recipe[end..])
}

#[test]
fn collection_classifies_failures_without_losing_successful_siblings() {
    let ground = Ground::new();
    let wrapper = ground.workspace.join("child-wrapper");
    std::fs::write(&wrapper, format!(r#"#!/bin/bash
case "$2" in
  missing*) exit 0 ;;
  invalid*) printf '{{broken'; exit 0 ;;
  shape*) printf '{{"stopped":"final","answer":42}}'; exit 0 ;;
  many*) printf '{{"stopped":"final","answer":"false-success"}}\n{{"stopped":"final","answer":"false-success"}}'; exit 0 ;;
  setup*) SINDRI_LAUNCH=/nonexistent exec '{}' "$@" ;;
  max_turns*|budget*|cancelled*|error*) stop=${{2%%$'\n'*}}; printf '{{"stopped":"%s","answer":"partial-not-final"}}' "$stop"; exit 100 ;;
  badexit*) printf '{{"stopped":"final","answer":"false-success"}}'; exit 3 ;;
  *) exec '{}' "$@" ;;
esac
"#, env!("CARGO_BIN_EXE_sindri"), env!("CARGO_BIN_EXE_sindri"))).unwrap();
    std::fs::set_permissions(
        &wrapper,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let recipe = group_recipe(
        "'missing' 'invalid' 'shape' 'many' 'setup' 'max_turns' 'budget' 'cancelled' 'error' 'badexit' 'success'",
    );
    let runner = format!(
        "export SINDRI_EXECUTABLE={}; cat > \"$TMPDIR/runner.sh\" <<'RUNNER'\n{recipe}\nRUNNER\nbash \"$TMPDIR/runner.sh\"; cp -R \"$TMPDIR\"/subagents.* collected",
        wrapper.display()
    );
    let wire = Wire::answering(vec![bash_reply(&runner), Reply::stream(ANTHROPIC)]);
    let output = ground.asking(&wire, "parent").output().unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let transcript = std::fs::read_to_string(ground.session().join("transcript.jsonl")).unwrap();
    let entries = transcript
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .collect::<Vec<_>>();
    let transcript = entries
        .iter()
        .filter(|entry| entry["kind"] == "result")
        .map(|entry| entry["text"].as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    for status in [
        "missing_json",
        "invalid_json",
        "setup_or_refusal",
        "non_final:max_turns",
        "non_final:budget",
        "non_final:cancelled",
        "non_final:error",
        "exit_failure",
        "success",
    ] {
        assert!(
            transcript.contains(&format!("status={status}")),
            "{status}: {transcript}"
        );
    }
    assert!(!transcript.contains("partial-not-final"));
    assert!(!transcript.contains("false-success"));
    assert!(transcript.contains("brief=10 exit=0"));
    assert!(transcript.contains(ANSWER));
    for i in 0..11 {
        assert!(
            ground
                .workspace
                .join(format!("collected/{i}.json"))
                .exists()
        );
        assert!(
            ground
                .workspace
                .join(format!("collected/{i}.stderr"))
                .exists()
        );
    }
}

#[test]
fn timeout_stops_parallel_children_and_their_nested_bash_processes() {
    child_lifecycle(false, false);
}

#[test]
fn cancellation_stops_parallel_children_and_their_nested_bash_processes() {
    child_lifecycle(false, true);
}

#[test]
fn nested_sandbox_timeout_stops_parallel_children() {
    if let Some(reason) = sandbox_refusal() {
        eprintln!("NOT VERIFIED: nested sandbox prerequisite: {reason}");
        return;
    }
    child_lifecycle(true, false);
}

#[test]
fn nested_sandbox_cancellation_stops_parallel_children() {
    if let Some(reason) = sandbox_refusal() {
        eprintln!("NOT VERIFIED: nested sandbox prerequisite: {reason}");
        return;
    }
    child_lifecycle(true, true);
}

fn child_lifecycle(sandboxed: bool, cancelled: bool) {
    let ground = Ground::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let recipe = group_recipe("'lifecycle-alpha' 'lifecycle-beta'");
    let runner = format!(
        "cat > \"$TMPDIR/runner.sh\" <<'RUNNER'\n{recipe}\nRUNNER\nbash \"$TMPDIR/runner.sh\""
    );
    let workspace = ground.workspace.clone();
    let timeout = Duration::from_secs(10);
    let survivor_delay = timeout + Duration::from_secs(2);
    let (sent, received) = channel();
    std::thread::spawn(move || {
        let (mut parent, _) = listener.accept().unwrap();
        read_request(&mut parent);
        write_reply(&mut parent, bash_reply(&runner)).unwrap();
        let mut children = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_request(&mut stream);
            children.push((stream, request));
        }
        for (mut stream, request) in children {
            let id = if request.contains("lifecycle-alpha") {
                "alpha"
            } else {
                "beta"
            };
            let command = format!(
                "printf ready > '{}/{id}.ready'; sleep {}; printf survivor > '{}/{id}.survivor'",
                workspace.display(),
                survivor_delay.as_secs(),
                workspace.display()
            );
            write_reply(&mut stream, bash_reply(&command)).unwrap();
        }
        let (mut stream, _) = listener.accept().unwrap();
        let request = read_request(&mut stream);
        sent.send(request).unwrap();
        let _ = write_reply(&mut stream, Reply::stream(ANTHROPIC));
    });
    let mut command = ground.command();
    if !sandboxed && sandbox_refusal().is_none() {
        command.arg("--yolo-unsafe");
    }
    let child = command
        .env("SINDRI_BASE_URL", format!("http://127.0.0.1:{port}"))
        .env("SINDRI_TIMEOUT", timeout.as_secs().to_string())
        .args(["-b", "lifecycle-parent"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + timeout + Duration::from_secs(5);
    while !["alpha", "beta"]
        .iter()
        .all(|id| ground.workspace.join(format!("{id}.ready")).exists())
    {
        assert!(
            std::time::Instant::now() < deadline,
            "both nested bash calls must start"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let running = std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|entry| {
            let bytes = std::fs::read(entry.path().join("cmdline")).ok()?;
            let command = String::from_utf8_lossy(&bytes);
            (command.starts_with(env!("CARGO_BIN_EXE_sindri"))
                && (command.contains("lifecycle-alpha") || command.contains("lifecycle-beta"))
                && command.contains(ground._root.path().to_str().unwrap()))
            .then(|| entry.path())
        })
        .collect::<Vec<_>>();
    assert!(
        running.len() >= 2,
        "both actual child processes are observable"
    );
    if cancelled {
        signal(&child);
    }
    let output = child.wait_with_output().unwrap();
    if cancelled {
        assert_eq!(output.status.code(), Some(130), "{}", text(&output.stderr));
    } else {
        assert!(output.status.success(), "{}", text(&output.stderr));
        let request = received.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(request.contains("timeout"), "{request}");
    }
    std::thread::sleep(survivor_delay + Duration::from_secs(1));
    for process in running {
        if let Ok(stat) = std::fs::read_to_string(process.join("stat")) {
            let state = stat
                .rsplit_once(") ")
                .unwrap()
                .1
                .split_whitespace()
                .next()
                .unwrap();
            assert!(state == "Z" || state == "X", "child survived: {stat}");
        }
    }
    for id in ["alpha", "beta"] {
        assert!(
            !ground.workspace.join(format!("{id}.survivor")).exists(),
            "{id} kept executing after the parent tool ended"
        );
    }
}

#[test]
fn a_real_child_provider_failure_keeps_the_successful_sibling_answer() {
    let ground = Ground::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let recipe = group_recipe("'refused-child' 'successful-child'");
    let runner = format!(
        "cat > \"$TMPDIR/runner.sh\" <<'RUNNER'\n{recipe}\nRUNNER\nbash \"$TMPDIR/runner.sh\""
    );
    let (sent, received) = channel();
    std::thread::spawn(move || {
        let (mut parent, _) = listener.accept().unwrap();
        read_request(&mut parent);
        write_reply(&mut parent, bash_reply(&runner)).unwrap();
        let mut children = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_request(&mut stream);
            children.push((stream, request));
        }
        for (mut stream, request) in children {
            let reply = if request.contains("refused-child") {
                Reply::refusal(400, BAD_REQUEST)
            } else {
                Reply::stream(ANTHROPIC)
            };
            write_reply(&mut stream, reply).unwrap();
        }
        let (mut stream, _) = listener.accept().unwrap();
        sent.send(read_request(&mut stream)).unwrap();
        write_reply(&mut stream, Reply::stream(ANTHROPIC)).unwrap();
    });
    let output = ground
        .command()
        .env("SINDRI_BASE_URL", format!("http://127.0.0.1:{port}"))
        .args(["-b", "mixed-parent"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let request = received.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(request.contains("brief=0 exit=1"), "{request}");
    assert!(request.contains("status=non_final:error"), "{request}");
    assert!(request.contains("brief=1 exit=0"), "{request}");
    assert!(request.contains("status=success"), "{request}");
    assert!(request.contains(ANSWER));
    assert!(!request.contains("unknown model"));
}

#[test]
fn batch_rejects_removed_background_argument_and_allows_model_recovery() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![
        bash_arguments_reply(serde_json::json!({
            "command": "touch started",
            "background": true
        })),
        Reply::stream(ANTHROPIC),
    ]);
    let output = ground.asking(&wire, "start a server").output().unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(!ground.workspace.join("started").exists());
    assert_eq!(wire.requests().len(), 2);
    let transcript = std::fs::read_to_string(ground.session().join("transcript.jsonl")).unwrap();
    assert!(transcript.contains("no longer supported"));
}

#[test]
fn batch_timeout_kills_work_instead_of_promoting_it() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![
        bash_reply("echo $$ > leader; sleep 30 & echo $! > descendant; wait"),
        Reply::stream(ANTHROPIC),
    ]);
    let started = std::time::Instant::now();
    let mut command = ground.asking(&wire, "run slow work");
    if sandbox_refusal().is_none() {
        command.arg("--yolo-unsafe");
    }
    let output = command
        .env("SINDRI_TIMEOUT", "1")
        .args(["--format", "json"])
        .output()
        .expect("a real batch launch");
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(started.elapsed() < Duration::from_secs(15));
    let transcript = std::fs::read_to_string(ground.session().join("transcript.jsonl")).unwrap();
    assert!(transcript.contains("timed_out"), "{transcript}");
    assert!(!transcript.contains("\"exit\":\"promoted\""));
    assert!(!ground.session().join("jobs").exists());
    for name in ["leader", "descendant"] {
        let pid = std::fs::read_to_string(ground.workspace.join(name)).unwrap();
        let status = Command::new("kill")
            .args(["-0", pid.trim()])
            .status()
            .unwrap();
        assert!(!status.success(), "{name} must not outlive the batch call");
    }
}

#[test]
fn ordinary_batch_json_keeps_its_exact_byte_contract() {
    let ground = Ground::new();
    let wire = Wire::answering(vec![Reply::stream(ANTHROPIC)]);
    let output = ground
        .asking(&wire, "answer without tools")
        .args(["--format", "json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let stdout = text(&output.stdout);
    let (value, _) = object(&stdout);
    let expected = format!(
        "{{\"answer\":\"Hello world\",\"session\":\"{}\",\"turns\":1,\"stopped\":\"final\",\"model\":\"claude-sonnet-4-6\",\"duration_ms\":{},\"tool_calls\":0,\"usage\":{},\"enforcement\":\"{}\",\"command_ms\":0,\"output_bytes\":0}}\n",
        ground.session().file_name().unwrap().to_string_lossy(),
        value["duration_ms"],
        format_args!(
            "{{\"input\":11,\"output\":7,\"total\":18,\"request_ms\":{}}}",
            value["usage"]["request_ms"]
        ),
        ground.enforcement(),
    );
    assert_eq!(stdout, expected);
}

#[test]
fn batch_calls_share_one_shell_and_shutdown_reaps_its_background_child() {
    batch_shutdown_reaps_child(false, false);
}

#[test]
fn unsafe_batch_shutdown_reaps_detached_disowned_work() {
    batch_shutdown_reaps_child(true, true);
}

#[test]
fn sandbox_batch_shutdown_reaps_detached_disowned_work() {
    if sandbox_refusal().is_some() {
        eprintln!("SKIP: bubblewrap namespaces unavailable");
        return;
    }
    batch_shutdown_reaps_child(false, true);
}

fn batch_shutdown_reaps_child(unsafe_mode: bool, detached: bool) {
    let ground = Ground::new();
    let token = format!("sindri-cleanup-{}", ground.workspace.display());
    let start = format!(
        "value=retained; saved=$$; {}bash -c 'exec -a \"$0\" /bin/sleep 30' '{}' >/dev/null 2>&1 & {}",
        if detached { "setsid " } else { "" },
        token,
        if detached { "disown; " } else { "" },
    );
    let (wire, release) = Wire::holding(vec![
        bash_reply(&start),
        bash_reply("test $$ = $saved && test $value = retained && printf shell-retained"),
        Reply::stream(ANTHROPIC),
    ]);
    let mut command = ground.asking(&wire, "keep state");
    if unsafe_mode && sandbox_refusal().is_none() {
        command.arg("--yolo-unsafe");
    }
    let mut batch = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wire.wait_for_request();
    release.send(()).unwrap();
    wire.wait_for_request();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let pid = loop {
        let found = std::fs::read_dir("/proc")
            .unwrap()
            .filter_map(Result::ok)
            .find_map(|entry| {
                let pid = entry.file_name().to_string_lossy().parse::<u32>().ok()?;
                let argv = std::fs::read(entry.path().join("cmdline")).ok()?;
                (argv.split(|&byte| byte == 0).next() == Some(token.as_bytes())).then_some(pid)
            });
        if let Some(pid) = found {
            break pid;
        }
        if std::time::Instant::now() >= deadline {
            let _ = batch.kill();
            let _ = batch.wait();
            panic!("background child did not become ready");
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    release.send(()).unwrap();
    wire.wait_for_request();
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while batch.try_wait().unwrap().is_none() {
        if std::time::Instant::now() >= deadline {
            let _ = batch.kill();
            let _ = batch.wait();
            panic!("batch shutdown exceeded five seconds");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let output = batch.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let requests = wire.requests();
    assert_eq!(requests.len(), 3);
    assert!(requests[2].contains("shell-retained"));
    assert!(
        !std::path::Path::new(&format!("/proc/{pid}")).exists(),
        "host process {pid} survived batch shutdown"
    );
}
