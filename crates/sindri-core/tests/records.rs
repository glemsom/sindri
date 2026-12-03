use std::io::{BufRead, BufReader};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use sindri_core::config::Config;
use sindri_core::policy::{Boundary, Enforcement};
use sindri_core::provider::Route;
use sindri_core::records::{
    self, Entry, Facts, Record, Status, Told, Usage, read_transcript, timestamp,
};
use sindri_core::redact::{MASK, SecretSet};
use sindri_core::run::{Acted, Budget, Call, Exit, Limits, State, Stop, Turn};
use sindri_core::session::Session;
use sindri_core::wire::Wire;
use tempfile::TempDir;

struct Ground {
    _root: TempDir,
    workspace: PathBuf,
    state: PathBuf,
    limits: Limits,
    secrets: SecretSet,
}

impl Ground {
    fn new() -> Ground {
        let root = tempfile::tempdir().expect("a temp ground");
        let workspace = root.path().join("workspace");
        let state = root.path().join("state");
        for path in [&workspace, &state] {
            std::fs::create_dir_all(path).expect("a directory");
        }
        Ground {
            _root: root,
            workspace,
            state,
            limits: Limits::default(),
            secrets: SecretSet::default(),
        }
    }

    fn holding(mut self, secret: &str) -> Ground {
        self.secrets = SecretSet::of([secret]);
        self
    }

    fn session(&self) -> Session {
        Session::create(&self.state).expect("a session")
    }

    fn boundary(&self) -> Boundary {
        Boundary::from_config(&Config::default(), &self.workspace, Enforcement::Unsafe)
            .expect("the boundary holds")
    }

    fn facts<'a>(&'a self, boundary: &'a Boundary) -> Facts<'a> {
        Facts {
            wire: Wire::Anthropic,
            model: "claude-sonnet-4",
            route: None,
            thinking: false,
            boundary,
            limits: &self.limits,
            workspace: &self.workspace,
            secrets: &self.secrets,
        }
    }

    fn record(&self, session: &Session) -> Record {
        let boundary = self.boundary();
        Record::open(session, self.facts(&boundary)).expect("a record")
    }
}

fn json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|error| {
        panic!("cannot read {}: {error}", path.display());
    });
    serde_json::from_str(&text).unwrap_or_else(|error| {
        panic!("{} is not JSON: {error}\n{text}", path.display());
    })
}

#[test]
fn a_new_session_document_says_running_and_names_its_guid() {
    let ground = Ground::new();
    let session = ground.session();
    let record = ground.record(&session);
    drop(record);

    let document = json(&session.directory().join("session.json"));
    assert_eq!(
        document["session"],
        json!(session.guid()),
        "the GUID the directory is named by is the document's `session`"
    );
    assert_eq!(
        document["stopped"],
        json!("running"),
        "a run that has not stopped says so"
    );
    assert_eq!(document["turns"], json!(0), "no turn has started yet");
    assert!(
        document.get("end").is_none(),
        "no end is written before a stop reason lands: {document}"
    );

    assert_eq!(document["provider"], json!("anthropic"));
    assert_eq!(document["model"], json!("claude-sonnet-4"));
    assert_eq!(document["enforcement"], json!("unsafe"));
    assert_eq!(
        document["network"],
        json!("shared"),
        "an unsafe launch's record claims no isolation"
    );
    assert_eq!(
        document["workspace"],
        json!(ground.workspace.display().to_string()),
        "the workspace is the one directory the run stands in"
    );
    assert_eq!(
        document["dials"]["max_turns"],
        json!(ground.limits.max_turns())
    );
    assert_eq!(
        document["policy"]["timeout_seconds"],
        json!(ground.boundary().timeout_seconds()),
        "the policy block is the boundary in force, read off the boundary"
    );
    assert!(
        document["policy"]["description"]
            .as_str()
            .is_some_and(|text| text
                .contains("Run commands sequentially in one launch-owned persistent Bash.")),
        "the policy handed to the model is the description the model was given: {document}"
    );
    assert!(
        document["start"]
            .as_str()
            .is_some_and(|text| text.len() == 20 && text.ends_with('Z')),
        "the start is an RFC 3339 instant in UTC: {document}"
    );
}

#[test]
fn a_session_document_states_its_network_directly_after_its_enforcement() {
    let ground = Ground::new();
    let session = ground.session();
    let isolating = Config {
        network_isolation: Some(true),
        ..Config::default()
    };
    let boundary = Boundary::from_config(&isolating, &ground.workspace, Enforcement::Bubblewrap)
        .expect("the boundary holds");
    let record = Record::open(&session, ground.facts(&boundary)).expect("a record");
    drop(record);

    let path = session.directory().join("session.json");
    let text = std::fs::read_to_string(&path).expect("the document");
    let lines: Vec<&str> = text.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.trim() == "\"enforcement\": \"bubblewrap\",")
        .unwrap_or_else(|| panic!("the document states its enforcement: {text}"));
    assert_eq!(
        lines[at + 1].trim(),
        "\"network\": \"isolated\",",
        "the network word lands directly after the enforcement word: {text}"
    );

    let document = json(&path);
    assert_eq!(
        document["policy"]["network"],
        json!("isolated"),
        "and the policy block beside it states the same boundary: {document}"
    );
}

#[test]
fn a_session_document_says_which_route_answered_it() {
    let ground = Ground::new();
    let session = ground.session();
    let boundary = ground.boundary();
    let facts = Facts {
        wire: Wire::Copilot,
        model: "gpt-4o",
        route: Some(Route::Chat),
        thinking: false,
        boundary: &boundary,
        limits: &ground.limits,
        workspace: &ground.workspace,
        secrets: &ground.secrets,
    };
    let record = Record::open(&session, facts).expect("a record");
    drop(record);

    let document = json(&session.directory().join("session.json"));
    assert_eq!(
        document["route"],
        json!("chat"),
        "the endpoint the wire answered on is kept, so a mystery is debuggable: {document}"
    );
}

#[test]
fn a_document_of_a_wire_with_one_endpoint_names_no_route() {
    let ground = Ground::new();
    let session = ground.session();
    let record = ground.record(&session);
    drop(record);

    let document = json(&session.directory().join("session.json"));
    assert!(
        document.get("route").is_none(),
        "a field the run knows nothing about is left out, never null: {document}"
    );
}

#[test]
fn a_session_document_says_whether_the_model_thinks() {
    let ground = Ground::new();
    let boundary = ground.boundary();
    let thinking = ground.session();
    let facts = Facts {
        thinking: true,
        ..ground.facts(&boundary)
    };
    drop(Record::open(&thinking, facts).expect("a record"));

    let document = json(&thinking.directory().join("session.json"));
    assert_eq!(
        document["thinking"],
        json!(true),
        "a run launched with thinking says the model will think: {document}"
    );

    let plain = ground.session();
    drop(Record::open(&plain, ground.facts(&boundary)).expect("a record"));

    let document = json(&plain.directory().join("session.json"));
    assert_eq!(
        document["thinking"],
        json!(false),
        "a run launched without it says so rather than leaving the field out: {document}"
    );
}

#[test]
fn the_thinking_field_lands_after_the_route_because_later_fields_only_append() {
    let ground = Ground::new();
    let session = ground.session();
    let boundary = ground.boundary();
    let facts = Facts {
        wire: Wire::Copilot,
        model: "gpt-4o",
        route: Some(Route::Chat),
        thinking: true,
        ..ground.facts(&boundary)
    };
    drop(Record::open(&session, facts).expect("a record"));

    let written =
        std::fs::read_to_string(session.directory().join("session.json")).expect("the document");
    let route = written.find("\"route\"").expect("the route is written");
    let thinking = written.find("\"thinking\"").expect("thinking is written");
    assert!(
        route < thinking,
        "later fields only append, so thinking follows the route: {written}"
    );
}

#[test]
fn a_timestamp_is_rfc3339_in_utc_by_the_date_command() {
    for seconds in [0u64, 1_000_000_000, 1_717_000_000, 4_102_444_800] {
        let instant = UNIX_EPOCH + Duration::from_secs(seconds);
        let truth = Command::new("date")
            .args(["-u", "-d", &format!("@{seconds}"), "+%Y-%m-%dT%H:%M:%SZ"])
            .output()
            .expect("date should run");
        let said = String::from_utf8(truth.stdout).expect("date prints UTF-8");
        assert_eq!(
            timestamp(instant),
            said.trim_end(),
            "{seconds} is not the instant date calls it"
        );
    }
    assert_eq!(
        timestamp(SystemTime::UNIX_EPOCH),
        "1970-01-01T00:00:00Z",
        "the epoch is the epoch"
    );
    let before = UNIX_EPOCH - Duration::from_secs(1);
    let truth = Command::new("date")
        .args(["-u", "-d", "@-1", "+%Y-%m-%dT%H:%M:%SZ"])
        .output()
        .expect("date should run");
    assert_eq!(
        timestamp(before),
        String::from_utf8(truth.stdout)
            .expect("date prints UTF-8")
            .trim_end(),
        "an instant before the epoch is still the instant date calls it"
    );
}

fn push(path: &Path, line: &str) {
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap_or_else(|error| panic!("cannot open {}: {error}", path.display()));
    writeln!(file, "{line}").unwrap_or_else(|error| panic!("cannot append: {error}"));
}

fn lines(path: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|error| {
        panic!("cannot read {}: {error}", path.display());
    });
    text.lines()
        .map(|line| serde_json::from_str(line).expect("every line is JSON"))
        .collect()
}

#[test]
fn the_prompt_the_run_was_asked_is_the_first_entry_of_its_transcript() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);

    record.asked("triage this").expect("a prompt is recorded");
    record
        .wrote(&Turn::answered(1, "triage this", "one file."))
        .expect("a turn is written whole");

    let written = lines(&session.directory().join("transcript.jsonl"));
    assert_eq!(
        written,
        vec![
            json!({"kind": "prompt", "text": "triage this"}),
            json!({"kind": "turn", "turn": 1}),
            json!({"kind": "assistant", "turn": 1, "text": "one file."}),
        ],
        "what was asked is written before what came back: {written:?}"
    );

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    assert_eq!(
        transcript.entries().first(),
        Some(&Entry::Prompt {
            text: SecretSet::default().redact("triage this"),
        }),
        "and it reads back as the reader's own words"
    );
    assert_eq!(transcript.skipped(), 0, "nothing was skipped");
}

#[test]
fn a_record_keeps_the_entries_it_writes_in_its_transcript() {
    let ground = Ground::new().holding("hunter2");
    let session = ground.session();
    let mut record = ground.record(&session);

    record
        .asked("the key is hunter2, so triage this")
        .expect("a prompt is recorded");
    record
        .wrote(&Turn::answered(
            1,
            "the key is hunter2, so triage this",
            "one file.",
        ))
        .expect("a turn is written whole");
    record
        .stopped(&State::Stopped(Stop::Final))
        .expect("the stop is recorded");

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    assert_eq!(
        serde_json::to_value(record.transcript()).expect("a transcript is JSON"),
        serde_json::to_value(transcript.entries()).expect("a transcript is JSON"),
        "the entries a record keeps are the ones it wrote"
    );
    let Some(Entry::Prompt { text }) = record.transcript().first() else {
        panic!(
            "the entries open with the prompt the run was asked: {:?}",
            record.transcript()
        );
    };
    assert_eq!(
        text.to_string(),
        format!("the key is {MASK}, so triage this"),
        "and the words it keeps are masked as every other fact is"
    );
}

#[test]
fn every_turn_written_moves_the_turn_count_the_document_keeps() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);

    record
        .wrote(&Turn::answered(1, "triage this", "one file."))
        .expect("a turn is written whole");
    record
        .wrote(&Turn::answered(2, "and the rest?", "two files."))
        .expect("a turn is written whole");

    let written = lines(&session.directory().join("transcript.jsonl"));
    assert_eq!(
        written,
        vec![
            json!({"kind": "turn", "turn": 1}),
            json!({"kind": "assistant", "turn": 1, "text": "one file."}),
            json!({"kind": "turn", "turn": 2}),
            json!({"kind": "assistant", "turn": 2, "text": "two files."}),
        ],
        "each turn is written under its own number, in the order the run took them: {written:?}"
    );
    assert_eq!(
        json(&session.directory().join("session.json"))["turns"],
        json!(2),
        "the document counts the turns the transcript holds"
    );

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    assert_eq!(
        transcript.entries(),
        [
            Entry::Turn {
                turn: 1,
                usage: Usage::default()
            },
            Entry::Assistant {
                turn: 1,
                text: SecretSet::default().redact("one file."),
            },
            Entry::Turn {
                turn: 2,
                usage: Usage::default()
            },
            Entry::Assistant {
                turn: 2,
                text: SecretSet::default().redact("two files."),
            },
        ]
    );
    assert_eq!(transcript.skipped(), 0, "nothing was skipped");
}

#[test]
fn a_turn_writes_the_usage_it_was_charged_and_reads_back_with_it() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    let spent = Usage {
        input: Some(48_200),
        output: Some(3_100),
        ..Usage::default()
    };
    let mut turn = Turn::answered(1, "triage this", "one file.");
    turn.usage = spent;

    record.wrote(&turn).expect("a turn is written whole");

    let written = lines(&session.directory().join("transcript.jsonl"));
    assert_eq!(
        written,
        vec![
            json!({
                "kind": "turn",
                "turn": 1,
                "usage": {"input": 48_200, "output": 3_100},
            }),
            json!({"kind": "assistant", "turn": 1, "text": "one file."}),
        ],
        "a turn's own spend is written on the entry the drawing leaves out: {written:?}"
    );
    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    assert_eq!(
        transcript.entries()[0],
        Entry::Turn {
            turn: 1,
            usage: spent
        },
        "and the spend survives the read"
    );
}

#[test]
fn a_session_with_no_transcript_yet_reads_as_no_entries() {
    let ground = Ground::new();
    let session = ground.session();

    let transcript = read_transcript(session.directory()).expect("an empty transcript reads");
    assert!(transcript.entries().is_empty(), "nothing has happened yet");
    assert_eq!(transcript.skipped(), 0);
}

#[test]
fn a_tool_call_and_its_result_are_two_entries_of_their_own_facts() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    let call = Call::new("toolu_1", "bash", r#"{"command": "ls"}"#);

    record
        .wrote(&Turn {
            calls: vec![call.clone()],
            results: vec![Acted {
                original_text: None,
                text: String::from("exit 0\na.txt\n"),
                bytes: 6,
                elapsed: Duration::from_millis(12),
                exit: Exit::Code(0),
            }],
            ..Turn::answered(1, "triage this", "")
        })
        .expect("a turn is written whole");

    assert_eq!(
        lines(&session.directory().join("transcript.jsonl")),
        vec![
            json!({"kind": "turn", "turn": 1}),
            json!({
                "kind": "call",
                "turn": 1,
                "id": "toolu_1",
                "name": "bash",
                "arguments": r#"{"command": "ls"}"#,
            }),
            json!({
                "kind": "result",
                "turn": 1,
                "id": "toolu_1",
                "name": "bash",
                "text": "exit 0\na.txt\n",
                "bytes": 6,
                "elapsed_ms": 12,
                "exit": {"code": 0},
            }),
            json!({"kind": "assistant", "turn": 1, "text": ""}),
        ],
        "a call and what it did are facts, in the order they happened"
    );
}

#[test]
fn a_result_writes_the_verdict_its_call_settled_with() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    let call = Call::new("toolu_1", "bash", r#"{"command": "ls"}"#);

    for (turn, exit) in [
        (1, Exit::Code(0)),
        (2, Exit::Code(1)),
        (3, Exit::TimedOut),
        (4, Exit::Cancelled),
    ] {
        record
            .wrote(&Turn {
                calls: vec![call.clone()],
                results: vec![Acted {
                    original_text: None,
                    text: String::from("exit 0\n"),
                    bytes: 7,
                    elapsed: Duration::from_millis(2),
                    exit,
                }],
                ..Turn::answered(turn, "triage this", "")
            })
            .expect("a turn is written whole");
    }

    let written = std::fs::read_to_string(session.directory().join("transcript.jsonl"))
        .expect("the transcript");
    let verdicts: Vec<Value> = written
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("every line is JSON"))
        .filter(|entry| entry["kind"] == json!("result"))
        .map(|entry| entry["exit"].clone())
        .collect();
    assert_eq!(
        verdicts,
        vec![
            json!({"code": 0}),
            json!({"code": 1}),
            json!("timed_out"),
            json!("cancelled"),
        ],
        "four states are four values: {written}"
    );
    assert!(
        !written.contains("null"),
        "a field with nothing in it is left out rather than written as `null`: {written}"
    );
}

#[test]
fn a_result_line_written_before_the_verdict_existed_still_reads() {
    let ground = Ground::new();
    let session = ground.session();
    let directory = session.directory();
    std::fs::write(
        directory.join("transcript.jsonl"),
        "{\"kind\": \"result\", \"turn\": 1, \"name\": \"bash\", \"text\": \"exit 0\\n\", \"bytes\": 7, \"elapsed_ms\": 2}\n",
    )
    .expect("an older transcript");

    let transcript = read_transcript(directory).expect("an older transcript reads");

    assert_eq!(transcript.skipped(), 0, "the line is an entry, not a skip");
    assert_eq!(
        transcript.entries(),
        [Entry::Result {
            turn: 1,
            id: None,
            name: SecretSet::default().redact("bash"),
            text: SecretSet::default().redact("exit 0\n"),
            bytes: 7,
            elapsed_ms: 2,
            exit: None,
        }],
        "a result nobody recorded a verdict for says nothing it does not know"
    );
}

#[test]
fn an_identity_an_entry_holds_none_of_is_written_as_nothing_at_all() {
    let secrets = SecretSet::default();
    let entries = [
        Entry::Call {
            turn: 1,
            id: None,
            name: secrets.redact("bash"),
            arguments: secrets.redact(r#"{"command": "ls"}"#),
        },
        Entry::Result {
            turn: 1,
            id: None,
            name: secrets.redact("bash"),
            text: secrets.redact("exit 0\n"),
            bytes: 7,
            elapsed_ms: 2,
            exit: Some(Exit::Code(0)),
        },
    ];

    for entry in &entries {
        let line = serde_json::to_string(entry).expect("an entry is written");
        assert!(
            !line.contains("id"),
            "a field with nothing in it is left out rather than written as `null`: {line}"
        );
    }
}

#[test]
fn a_line_written_before_calls_held_an_identity_still_reads_as_an_entry() {
    let ground = Ground::new();
    let session = ground.session();
    let older = [
        json!({"kind": "turn", "turn": 1}),
        json!({"kind": "call", "turn": 1, "name": "bash", "arguments": r#"{"command": "ls"}"#}),
        json!({
            "kind": "result",
            "turn": 1,
            "name": "bash",
            "text": "exit 0\n",
            "bytes": 7,
            "elapsed_ms": 2,
            "exit": {"code": 0},
        }),
    ]
    .map(|line| line.to_string())
    .join("\n");
    std::fs::write(
        session.directory().join("transcript.jsonl"),
        format!("{older}\n"),
    )
    .expect("a transcript written before this change");

    let transcript = read_transcript(session.directory()).expect("an older transcript reads");

    assert_eq!(
        transcript.skipped(),
        0,
        "every line is an entry, not a skip"
    );
    assert_eq!(
        transcript.entries(),
        [
            Entry::Turn {
                turn: 1,
                usage: Usage::default()
            },
            Entry::Call {
                turn: 1,
                id: None,
                name: SecretSet::default().redact("bash"),
                arguments: SecretSet::default().redact(r#"{"command": "ls"}"#),
            },
            Entry::Result {
                turn: 1,
                id: None,
                name: SecretSet::default().redact("bash"),
                text: SecretSet::default().redact("exit 0\n"),
                bytes: 7,
                elapsed_ms: 2,
                exit: Some(Exit::Code(0)),
            },
        ],
        "a call and a result written before either held an identity read holding none"
    );
}

#[test]
fn a_call_and_the_entry_its_result_is_written_as_carry_the_identity_the_wire_gave_it() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    let call = Call::new("toolu_7", "bash", r#"{"command": "ls"}"#);

    record
        .wrote(&Turn {
            calls: vec![call.clone()],
            results: vec![Acted {
                original_text: None,
                text: String::from("exit 0\na.txt\n"),
                bytes: 6,
                elapsed: Duration::from_millis(12),
                exit: Exit::Code(0),
            }],
            ..Turn::answered(1, "triage this", "")
        })
        .expect("a turn is written whole");

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    let entries = transcript.entries();
    let (Entry::Call { id: called, .. }, Entry::Result { id: answered, .. }) =
        (&entries[1], &entries[2])
    else {
        panic!("the call and the result stand under the turn: {entries:?}");
    };
    assert_eq!(
        called,
        &Some(SecretSet::default().redact("toolu_7")),
        "the entry the call is written as carries the identity the wire gave it: {entries:?}"
    );
    assert_eq!(
        answered, called,
        "and so does the entry its result is written as, so the two name one call: {entries:?}"
    );
}

#[test]
fn a_turn_of_two_calls_writes_each_result_beside_the_call_it_answers() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    let first = Call::new("toolu_1", "bash", r#"{"command": "ls a"}"#);
    let second = Call::new("toolu_2", "bash", r#"{"command": "ls b"}"#);

    record
        .wrote(&Turn {
            calls: vec![first.clone(), second.clone()],
            results: ["a.txt\n", "b.txt\n"]
                .map(|text| Acted {
                    original_text: None,
                    text: String::from(text),
                    bytes: 6,
                    elapsed: Duration::from_millis(2),
                    exit: Exit::Code(0),
                })
                .to_vec(),
            ..Turn::answered(1, "triage this", "")
        })
        .expect("a turn is written whole");

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    let entries = transcript.entries();
    let (
        Entry::Call { id: called, .. },
        Entry::Result {
            id: answered, text, ..
        },
        Entry::Call { id: afterwards, .. },
        Entry::Result {
            id: answered_after,
            text: text_after,
            ..
        },
    ) = (&entries[1], &entries[2], &entries[3], &entries[4])
    else {
        panic!("a turn of two calls writes each call and its result in the order both were made");
    };

    assert_eq!(
        answered, called,
        "the entry the first result is written as names the call it answers"
    );
    assert_eq!(
        answered_after, afterwards,
        "and so does the second, though the two calls name one tool"
    );
    assert_ne!(
        called, afterwards,
        "two calls of one turn hold two identities, so no result has to be guessed at"
    );
    assert_eq!(
        (text.to_string(), text_after.to_string()),
        (String::from("a.txt\n"), String::from("b.txt\n")),
        "and the output written beside each call is that call's own, never the one next to it"
    );
}

#[test]
fn the_assistant_entry_lands_when_the_turn_ends() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    let call = Call::new("toolu_1", "bash", r#"{"command": "ls"}"#);

    record
        .wrote(&Turn {
            calls: vec![call.clone()],
            results: vec![Acted {
                original_text: None,
                text: String::from("a.txt\n"),
                bytes: 6,
                elapsed: Duration::from_millis(2),
                exit: Exit::Code(0),
            }],
            ..Turn::answered(1, "triage this", "one file.")
        })
        .expect("a turn is written whole");
    record
        .wrote(&Turn::answered(2, "and the rest?", "nothing else."))
        .expect("a turn is written whole");

    let written = lines(&session.directory().join("transcript.jsonl"));
    assert_eq!(
        written.last(),
        Some(&json!({"kind": "assistant", "turn": 2, "text": "nothing else."})),
        "the turn ends with what the assistant said: {written:?}"
    );
    assert_eq!(
        written
            .iter()
            .filter(|entry| entry["kind"] == json!("assistant"))
            .count(),
        2,
        "one assistant entry per turn: {written:?}"
    );
}

#[test]
fn a_turn_written_and_read_back_shows_every_entry_kind_a_turn_can_produce() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    let listing = Call::new("toolu_1", "bash", r#"{"command": "ls a"}"#);
    let counting = Call::new("toolu_2", "bash", r#"{"command": "wc -l b"}"#);

    record
        .wrote(&Turn {
            completions: Vec::new(),
            assistant: Default::default(),
            turn: 1,
            prompt: String::from("triage this"),
            text: String::from("two files."),
            calls: vec![listing.clone(), counting.clone()],
            results: vec![
                Acted {
                    original_text: None,
                    text: String::from("a.txt\n"),
                    bytes: 6,
                    elapsed: Duration::from_millis(2),
                    exit: Exit::Code(0),
                },
                Acted {
                    original_text: None,
                    text: String::from("12 b.txt\n"),
                    bytes: 9,
                    elapsed: Duration::from_millis(3),
                    exit: Exit::Code(1),
                },
            ],
            reasoning: Some(String::from("list both before answering")),
            responses: None,
            usage: Usage::default(),
        })
        .expect("a turn is written whole");

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    let secrets = SecretSet::default();
    assert_eq!(
        transcript.entries(),
        [
            Entry::Turn {
                turn: 1,
                usage: Usage::default()
            },
            Entry::Call {
                turn: 1,
                id: Some(secrets.redact("toolu_1")),
                name: secrets.redact("bash"),
                arguments: secrets.redact(r#"{"command": "ls a"}"#),
            },
            Entry::Result {
                turn: 1,
                id: Some(secrets.redact("toolu_1")),
                name: secrets.redact("bash"),
                text: secrets.redact("a.txt\n"),
                bytes: 6,
                elapsed_ms: 2,
                exit: Some(Exit::Code(0)),
            },
            Entry::Call {
                turn: 1,
                id: Some(secrets.redact("toolu_2")),
                name: secrets.redact("bash"),
                arguments: secrets.redact(r#"{"command": "wc -l b"}"#),
            },
            Entry::Result {
                turn: 1,
                id: Some(secrets.redact("toolu_2")),
                name: secrets.redact("bash"),
                text: secrets.redact("12 b.txt\n"),
                bytes: 9,
                elapsed_ms: 3,
                exit: Some(Exit::Code(1)),
            },
            Entry::Reasoning {
                turn: 1,
                text: secrets.redact("list both before answering"),
            },
            Entry::Assistant {
                turn: 1,
                text: secrets.redact("two files."),
            },
        ],
        "a turn is written whole: its number, each call beside what it answered, the thought \
         behind it, and the answer last"
    );
    assert_eq!(transcript.skipped(), 0, "nothing was skipped");
}

#[test]
fn the_session_numbers_a_turn_after_the_turns_the_prompts_before_it_counted() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);

    record
        .wrote(&Turn::answered(1, "triage this", "one file."))
        .expect("a turn is written whole");
    record.began().expect("a second prompt joins the session");
    record
        .wrote(&Turn::answered(1, "and the rest?", "two files."))
        .expect("a turn is written whole");

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    let numbers: Vec<u32> = transcript
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            Entry::Turn { turn, .. } | Entry::Assistant { turn, .. } => Some(*turn),
            _ => None,
        })
        .collect();
    assert_eq!(
        numbers,
        [1, 1, 2, 2],
        "a second prompt's turn is numbered against the session's count, not against its own \
         run: {:?}",
        transcript.entries()
    );
    assert_eq!(
        json(&session.directory().join("session.json"))["turns"],
        json!(2),
        "and the document counts the turns both prompts ended"
    );
}

#[test]
fn a_turn_that_reasoned_nothing_writes_no_reasoning_entry() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);

    for (turn, reasoning) in [(1, None), (2, Some(String::new()))] {
        record
            .wrote(&Turn {
                reasoning,
                ..Turn::answered(turn, "triage this", "one file.")
            })
            .expect("a turn is written whole");
    }

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    assert!(
        !transcript
            .entries()
            .iter()
            .any(|entry| matches!(entry, Entry::Reasoning { .. })),
        "a turn whose model reasoned nothing has no thought to write, whether it reported none at \
         all or reported none in words: {:?}",
        transcript.entries()
    );
    assert_eq!(
        transcript.entries().len(),
        4,
        "each turn and the answer it got, and nothing between them: {:?}",
        transcript.entries()
    );
}

#[test]
fn a_turns_thought_is_written_masked_and_its_answer_after_it() {
    let ground = Ground::new().holding("hunter2");
    let session = ground.session();
    let mut record = ground.record(&session);

    record
        .wrote(&Turn {
            reasoning: Some(String::from(
                "the key is hunter2, so read the file before answering",
            )),
            ..Turn::answered(
                1,
                "the key is hunter2, so triage this",
                "the key is hunter2",
            )
        })
        .expect("a turn is written whole");

    let path = session.directory().join("transcript.jsonl");
    let written = lines(&path);
    assert_eq!(
        written,
        vec![
            json!({"kind": "turn", "turn": 1}),
            json!({
                "kind": "reasoning",
                "turn": 1,
                "text": format!("the key is {MASK}, so read the file before answering"),
            }),
            json!({"kind": "assistant", "turn": 1, "text": format!("the key is {MASK}")}),
        ],
        "a thought stands between the turn and its answer, masked as every other fact is: \
         {written:?}"
    );
    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    assert_eq!(
        transcript.entries()[1],
        Entry::Reasoning {
            turn: 1,
            text: SecretSet::default().redact(format!(
                "the key is {MASK}, so read the file before answering"
            )),
        },
        "and it reads back as the thought of that turn: {:?}",
        transcript.entries()
    );
    assert_eq!(transcript.skipped(), 0, "nothing was skipped");
}

#[test]
fn a_call_the_run_never_answered_is_written_as_the_call_it_was() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    let listed = Call::new("toolu_1", "bash", r#"{"command": "ls a"}"#);
    let killed = Call::new("toolu_2", "bash", r#"{"command": "ls b"}"#);

    record
        .wrote(&Turn {
            calls: vec![listed.clone(), killed.clone()],
            results: vec![Acted {
                original_text: None,
                text: String::from("a.txt\n"),
                bytes: 6,
                elapsed: Duration::from_millis(2),
                exit: Exit::Code(0),
            }],
            ..Turn::answered(1, "triage this", "one file.")
        })
        .expect("a turn is written whole");

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    let secrets = SecretSet::default();
    assert_eq!(
        transcript.entries(),
        [
            Entry::Turn {
                turn: 1,
                usage: Usage::default()
            },
            Entry::Call {
                turn: 1,
                id: Some(secrets.redact("toolu_1")),
                name: secrets.redact("bash"),
                arguments: secrets.redact(r#"{"command": "ls a"}"#),
            },
            Entry::Result {
                turn: 1,
                id: Some(secrets.redact("toolu_1")),
                name: secrets.redact("bash"),
                text: secrets.redact("a.txt\n"),
                bytes: 6,
                elapsed_ms: 2,
                exit: Some(Exit::Code(0)),
            },
            Entry::Call {
                turn: 1,
                id: Some(secrets.redact("toolu_2")),
                name: secrets.redact("bash"),
                arguments: secrets.redact(r#"{"command": "ls b"}"#),
            },
            Entry::Assistant {
                turn: 1,
                text: secrets.redact("one file."),
            },
        ],
        "a second call whose tool never answered is a fact of the turn, and no result is \
         invented for it"
    );
}

#[test]
fn no_line_of_the_record_carries_a_secret() {
    let ground = Ground::new().holding("hunter2");
    let session = ground.session();
    let mut record = ground.record(&session);
    let call = Call::new("toolu_1", "bash", r#"{"command": "echo hunter2"}"#);

    record
        .asked("the key is hunter2, so triage this")
        .expect("a prompt is recorded");
    record
        .wrote(&Turn {
            calls: vec![call.clone()],
            results: vec![Acted {
                original_text: None,
                text: String::from("hunter2\n"),
                bytes: 8,
                elapsed: Duration::from_millis(1),
                exit: Exit::Code(0),
            }],
            reasoning: Some(String::from("the key is hunter2, so read the file")),
            responses: None,
            ..Turn::answered(
                1,
                "the key is hunter2, so triage this",
                "the key is hunter2",
            )
        })
        .expect("a turn is written whole");

    let path = session.directory().join("transcript.jsonl");
    let written = std::fs::read_to_string(&path).expect("the transcript");
    assert!(
        !written.contains("hunter2"),
        "the record is a window that cannot carry a secret: {written}"
    );
    assert!(
        written.matches(MASK).count() >= 4,
        "the prompt, the arguments, the output and the answer are all masked: {written}"
    );
}

#[test]
fn a_stop_reason_lands_in_the_document_and_ends_the_run() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    let started = json(&session.directory().join("session.json"))["start"]
        .as_str()
        .expect("a start")
        .to_owned();

    record
        .stopped(&State::Stopped(Stop::Final))
        .expect("a stop reason is recorded");

    let document = json(&session.directory().join("session.json"));
    assert_eq!(document["stopped"], json!("final"));
    let ended = document["end"].as_str().expect("an end");
    assert!(
        ended >= started.as_str(),
        "the end does not come before the start: {started} .. {ended}"
    );
    assert_eq!(
        record.document().stopped.word(),
        "final",
        "the document in hand says what the file says"
    );
    assert_eq!(
        record.guid(),
        session.guid(),
        "the GUID the record hands out is the one the directory is named by, for `-v`"
    );
}

#[test]
fn every_stop_reason_writes_its_own_word_and_nothing_else() {
    let ground = Ground::new();
    let stops: [State; 5] = [
        State::Stopped(Stop::Final),
        State::Stopped(Stop::MaxTurns(Some(3))),
        State::Stopped(Stop::Budget(Budget::Clock)),
        State::Stopped(Stop::Cancelled),
        State::Stopped(Stop::Error(SecretSet::default().redact("the wire refused"))),
    ];

    for state in stops {
        let session = ground.session();
        let mut record = ground.record(&session);
        record.stopped(&state).expect("a stop reason is recorded");
        assert_eq!(
            json(&session.directory().join("session.json"))["stopped"],
            json!(state.word()),
            "the document says the word the rule says"
        );
    }
}

#[test]
fn a_stop_read_back_from_a_record_words_no_cap_it_never_recorded() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    record
        .stopped(&State::Stopped(Stop::MaxTurns(Some(3))))
        .expect("a stop reason is recorded");

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    let Some(Entry::Stop { stop }) = transcript.entries().last() else {
        panic!(
            "the record ends on the stop it was given: {:?}",
            transcript.entries()
        );
    };
    assert_eq!(
        stop.sentence().as_deref(),
        Some("the run reached its cap"),
        "the cap the run reached is no fact of the record, so a stop read back names none"
    );
    assert_eq!(
        (stop.word(), stop.exit_code()),
        ("max_turns", 100),
        "and the word it is spelled by and the exit it leaves are the same either way"
    );
}

#[test]
fn a_stop_appends_one_entry_after_everything_the_run_did() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    record
        .wrote(&Turn::answered(1, "triage this", "one file."))
        .expect("a turn is written whole");

    record
        .stopped(&State::Stopped(Stop::Final))
        .expect("a stop reason is recorded");

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    assert_eq!(
        transcript.entries().last(),
        Some(&Entry::Stop { stop: Stop::Final }),
        "the stop is the last line of the transcript: {:?}",
        transcript.entries()
    );
    assert_eq!(
        transcript.entries().len(),
        3,
        "and it is one line, added to the two the run already wrote"
    );
}

#[test]
fn every_stop_reason_appends_its_own_word_to_the_transcript() {
    let ground = Ground::new();
    let stops: [(State, &str); 5] = [
        (
            State::Stopped(Stop::Final),
            r#"{"kind":"stop","stop":"final"}"#,
        ),
        (
            State::Stopped(Stop::MaxTurns(Some(3))),
            r#"{"kind":"stop","stop":"max_turns"}"#,
        ),
        (
            State::Stopped(Stop::Budget(Budget::Clock)),
            r#"{"kind":"stop","stop":{"budget":"clock"}}"#,
        ),
        (
            State::Stopped(Stop::Budget(Budget::Output)),
            r#"{"kind":"stop","stop":{"budget":"output"}}"#,
        ),
        (
            State::Stopped(Stop::Cancelled),
            r#"{"kind":"stop","stop":"cancelled"}"#,
        ),
    ];

    for (state, line) in stops {
        let session = ground.session();
        let mut record = ground.record(&session);
        record.stopped(&state).expect("a stop reason is recorded");

        let written = std::fs::read_to_string(session.directory().join("transcript.jsonl"))
            .expect("the transcript");
        assert_eq!(
            written.trim_end(),
            line,
            "the stop is its own word and nothing else: {written}"
        );

        let transcript = read_transcript(session.directory()).expect("the transcript reads");
        let word = match transcript.entries() {
            [Entry::Stop { stop }] => stop.word(),
            other => panic!("the transcript is one stop and nothing else: {other:?}"),
        };
        assert_eq!(word, state.word(), "and it reads back as the same word");
    }
}

#[test]
fn an_error_stop_carries_one_line_of_the_runs_words_masked_by_the_records_secrets() {
    let ground = Ground::new().holding("hunter2");
    let session = ground.session();
    let mut record = ground.record(&session);
    let refused = Stop::Error(SecretSet::default().redact("the wire refused hunter2"));

    record
        .stopped(&State::Stopped(refused))
        .expect("a stop reason is recorded");

    let written = std::fs::read_to_string(session.directory().join("transcript.jsonl"))
        .expect("the transcript");
    assert!(
        !written.contains("hunter2"),
        "the record is a window that cannot carry a secret: {written}"
    );
    assert_eq!(
        written.trim_end(),
        format!(r#"{{"kind":"stop","stop":{{"error":"the wire refused {MASK}"}}}}"#),
        "one line of the run's own words, and nothing else: {written}"
    );
}

#[test]
fn a_final_or_cancelled_stop_is_its_word_and_carries_no_detail() {
    let ground = Ground::new();

    for stop in [Stop::Final, Stop::Cancelled] {
        let session = ground.session();
        let mut record = ground.record(&session);
        record
            .stopped(&State::Stopped(stop.clone()))
            .expect("a stop reason is recorded");

        let written = std::fs::read_to_string(session.directory().join("transcript.jsonl"))
            .expect("the transcript");
        assert_eq!(
            written.trim_end(),
            format!(r#"{{"kind":"stop","stop":"{}"}}"#, stop.word()),
            "the stop is its word and nothing else: {written}"
        );
    }
}

#[test]
fn a_running_state_appends_no_stop_to_the_transcript() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    record
        .wrote(&Turn::answered(1, "triage this", "one file."))
        .expect("a turn is written whole");

    record
        .stopped(&State::Running)
        .expect("a running state appends nothing");

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    assert_eq!(
        transcript.entries(),
        [
            Entry::Turn {
                turn: 1,
                usage: Usage::default()
            },
            Entry::Assistant {
                turn: 1,
                text: SecretSet::default().redact("one file."),
            },
        ],
        "only the turn the run took is written, and no stop follows it"
    );
}

#[test]
fn a_run_joining_the_record_says_a_run_is_in_flight_again_and_owns_no_end() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    record
        .wrote(&Turn::answered(1, "triage this", "one file."))
        .expect("a turn is written whole");
    record
        .stopped(&State::Stopped(Stop::Final))
        .expect("the run stops");
    let settled = json(&session.directory().join("session.json"));

    record.began().expect("a second run joins the session");

    let document = json(&session.directory().join("session.json"));
    assert_eq!(
        document["stopped"],
        json!("running"),
        "the session holds a run again, so it is not a session that ended: {document}"
    );
    assert!(
        document.get("end").is_none(),
        "and the end the run before reached is not the end of this one: {document}"
    );
    assert_eq!(document["start"], settled["start"], "a session begins once");
    assert_eq!(
        document["turns"],
        json!(1),
        "the turns the session already ended are kept, not started again"
    );
}

#[test]
fn a_running_run_that_is_asked_to_stop_is_not_given_an_end() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);

    record
        .stopped(&State::Running)
        .expect("a running state writes nothing new");

    let document = json(&session.directory().join("session.json"));
    assert_eq!(document["stopped"], json!("running"));
    assert!(document.get("end").is_none(), "{document}");
}

#[test]
fn the_usage_of_every_ask_is_summed_and_what_nobody_reported_is_left_out() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);

    for ask in [
        Usage {
            input: Some(10),
            output: Some(5),
            total: Some(15),
            cached_input: None,
            reasoning: None,
            ..Usage::default()
        },
        Usage {
            input: Some(1),
            output: Some(2),
            total: Some(3),
            cached_input: Some(7),
            reasoning: None,
            ..Usage::default()
        },
        Usage::default(),
    ] {
        record.charged(&ask).expect("an ask is charged");
    }

    assert_eq!(
        json(&session.directory().join("session.json"))["usage"],
        json!({"input": 11, "output": 7, "total": 18, "cached_input": 7}),
        "the run's usage is the sum of its asks, and a token nobody reported is absent"
    );
}

#[test]
fn a_status_document_is_one_line_of_the_runs_own_words() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);

    record
        .told(Told::Asking { turn: 3 })
        .expect("a status document is written");
    record
        .told(Told::Stopped {
            turn: 3,
            stop: Stop::Final,
        })
        .expect("a status document is written");

    let written = lines(&session.directory().join("status.json"));
    assert_eq!(
        written,
        vec![
            json!({
                "phase": "working",
                "message": "asking the model",
                "turn": 3,
                "workspace": ground.workspace.file_name().expect("a name").to_string_lossy(),
            }),
            json!({
                "phase": "done",
                "message": "answered",
                "turn": 3,
                "workspace": ground.workspace.file_name().expect("a name").to_string_lossy(),
            }),
        ],
        "the status documents are the run's own words, one per line, in order"
    );
}

#[test]
fn each_of_the_five_states_says_its_own_coarse_line() {
    let told = [
        (Told::Idle, "idle", "waiting for a prompt"),
        (Told::Asking { turn: 4 }, "working", "asking the model"),
        (
            Told::Waiting { turn: 4 },
            "blocked",
            "waiting for a command",
        ),
        (
            Told::Stopped {
                turn: 4,
                stop: Stop::Final,
            },
            "done",
            "answered",
        ),
        (
            Told::Stopped {
                turn: 4,
                stop: Stop::Error(SecretSet::default().redact("the wire said no")),
            },
            "error",
            "failed",
        ),
    ];

    for (told, phase, line) in told {
        let status = Status::new(told.clone(), Path::new("/work/sindri"));
        assert_eq!(status.phase().word(), phase, "the state of {told:?}");
        assert_eq!(status.message().to_string(), line, "the line of {told:?}");
        assert_eq!(status.workspace(), "sindri", "and the workspace's name");
    }
}

#[test]
fn a_status_line_never_carries_a_word_the_run_was_handed() {
    let refused = "the model refused: temperature 9000 is outside [0, 1]";
    let told = Told::Stopped {
        turn: 2,
        stop: Stop::Error(SecretSet::default().redact(refused)),
    };

    let status = Status::new(told, Path::new("/work/sindri"));
    let written = String::from_utf8(status.json()).expect("a document is UTF-8");

    assert_eq!(status.message().to_string(), "failed");
    assert!(
        !written.contains("temperature"),
        "no word of the run's own reaches the status line: {written}"
    );
}

#[test]
fn every_turn_a_status_names_is_the_turn_it_was_told_at() {
    assert_eq!(Told::Idle.turn(), 0);
    assert_eq!(Told::Asking { turn: 7 }.turn(), 7);
    assert_eq!(Told::Waiting { turn: 7 }.turn(), 7);
    assert_eq!(
        Told::Stopped {
            turn: 7,
            stop: Stop::Cancelled
        }
        .turn(),
        7
    );
}

#[test]
fn a_kind_this_build_does_not_know_is_skipped_and_the_rest_loads() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    let path = session.directory().join("transcript.jsonl");

    record
        .wrote(&Turn::answered(1, "triage this", "one file."))
        .expect("a turn is written whole");
    push(
        &path,
        r#"{"kind": "thinking", "turn": 1, "thought": "a newer build wrote this"}"#,
    );
    push(&path, r#"{"kind": "turn", "turn": "#);
    record
        .wrote(&Turn::answered(2, "and the rest?", "two files."))
        .expect("a turn is written whole");

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    assert_eq!(
        transcript.entries(),
        [
            Entry::Turn {
                turn: 1,
                usage: Usage::default()
            },
            Entry::Assistant {
                turn: 1,
                text: SecretSet::default().redact("one file."),
            },
            Entry::Turn {
                turn: 2,
                usage: Usage::default()
            },
            Entry::Assistant {
                turn: 2,
                text: SecretSet::default().redact("two files."),
            },
        ],
        "an unknown kind and a torn line cost their own lines and nothing else"
    );
    assert_eq!(
        transcript.skipped(),
        2,
        "both were skipped, and neither panicked"
    );
}

#[test]
fn a_known_kind_ignores_fields_this_build_has_never_heard_of() {
    let ground = Ground::new();
    let session = ground.session();
    let path = session.directory().join("transcript.jsonl");

    push(
        &path,
        r#"{"kind": "turn", "turn": 7, "colour": "blue", "nested": {"a": [1, 2]}}"#,
    );

    let transcript = read_transcript(session.directory()).expect("the transcript reads");
    assert_eq!(
        transcript.entries(),
        [Entry::Turn {
            turn: 7,
            usage: Usage::default()
        }],
        "a field this build does not know is ignored, not refused"
    );
    assert_eq!(transcript.skipped(), 0);
}

fn git(directory: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .env("HOME", directory)
        .env("XDG_CONFIG_HOME", directory)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_NAME", "sindri")
        .env("GIT_AUTHOR_EMAIL", "sindri@example.invalid")
        .env("GIT_COMMITTER_NAME", "sindri")
        .env("GIT_COMMITTER_EMAIL", "sindri@example.invalid")
        .output()
        .expect("git should run");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("git prints UTF-8")
}

#[test]
fn finishing_empties_the_temp_and_keeps_the_record() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    record
        .wrote(&Turn::answered(1, "triage this", "one file."))
        .expect("a turn is written whole");
    let scratch = session.temp().join("left-behind.txt");
    std::fs::write(&scratch, "scratch\n").expect("a file in the session temp");

    record.finish().expect("the session ends");

    assert!(
        !scratch.exists(),
        "the session temp is scratch for the life of the session and nothing after it"
    );
    assert!(
        session.temp().is_dir() && session.spill_dir().is_dir(),
        "the temp directory and spill are kept"
    );
    assert_eq!(
        json(&session.directory().join("session.json"))["turns"],
        json!(1),
        "the record is untouched by the end of the session"
    );
}

#[test]
fn the_document_names_the_branch_and_commit_the_workspace_stands_on() {
    let ground = Ground::new();
    git(&ground.workspace, &["init", "--quiet", "-b", "the-branch"]);
    std::fs::write(ground.workspace.join("a.txt"), "one file\n").expect("a file");
    git(&ground.workspace, &["add", "a.txt"]);
    git(
        &ground.workspace,
        &["commit", "--quiet", "-m", "one commit"],
    );
    let head = git(&ground.workspace, &["rev-parse", "HEAD"]);

    let session = ground.session();
    let record = ground.record(&session);
    drop(record);

    let document = json(&session.directory().join("session.json"));
    assert_eq!(document["branch"], json!("the-branch"));
    assert_eq!(
        document["commit"],
        json!(head.trim()),
        "the commit is the one the workspace stood on, whole"
    );
}

#[test]
fn the_branch_a_workspace_stands_on_is_read_before_any_run_has_a_record() {
    let ground = Ground::new();
    git(&ground.workspace, &["init", "--quiet", "-b", "the-branch"]);
    std::fs::write(ground.workspace.join("a.txt"), "one file\n").expect("a file");
    git(&ground.workspace, &["add", "a.txt"]);
    git(
        &ground.workspace,
        &["commit", "--quiet", "-m", "one commit"],
    );
    assert_eq!(
        records::branch(&ground.workspace).as_deref(),
        Some("the-branch"),
        "the launch reads the branch off the repository, and no session has to exist for it"
    );

    git(&ground.workspace, &["checkout", "--quiet", "--detach"]);
    assert_eq!(
        records::branch(&ground.workspace),
        None,
        "a detached head stands on no branch, and a reader is told nothing rather than `HEAD`"
    );
}

#[test]
fn a_workspace_that_is_no_checkout_says_so_rather_than_guessing() {
    let ground = Ground::new();
    let session = ground.session();
    let record = ground.record(&session);
    drop(record);

    let document = json(&session.directory().join("session.json"));
    assert!(
        document.get("branch").is_none() && document.get("commit").is_none(),
        "a field the run knows nothing about is left out, never null: {document}"
    );
}

#[test]
#[ignore = "spawned by a_killed_run_still_reads, which kills it"]
fn child_writes_entries_until_it_is_killed() {
    let Ok(state) = std::env::var("SINDRI_RECORDS_CHILD") else {
        return;
    };
    let state = PathBuf::from(state);
    let workspace = state.join("workspace");
    std::fs::create_dir_all(&workspace).expect("a workspace");
    let session = Session::create(&state).expect("a session");
    let boundary = Boundary::from_config(&Config::default(), &workspace, Enforcement::Unsafe)
        .expect("the boundary holds");
    let limits = Limits::default();
    let secrets = SecretSet::default();
    let mut record = Record::open(
        &session,
        Facts {
            wire: Wire::Anthropic,
            model: "a-model-the-wire-serves",
            route: None,
            thinking: false,
            boundary: &boundary,
            limits: &limits,
            workspace: &workspace,
            secrets: &secrets,
        },
    )
    .expect("a record");
    let call = Call::new("toolu_1", "bash", r#"{"command": "echo hello"}"#);
    let acted = Acted {
        original_text: None,
        text: String::from("exit 0\nhello\n"),
        bytes: 12,
        elapsed: Duration::from_millis(3),
        exit: Exit::Code(0),
    };

    println!("guid {}", session.guid());
    println!("dir {}", session.directory().display());
    for turn in 1..=1_000u32 {
        record
            .wrote(&Turn {
                calls: vec![call.clone()],
                results: vec![acted.clone()],
                ..Turn::answered(turn, "hi", "hello.")
            })
            .expect("a turn is written whole");
        record
            .charged(&Usage {
                input: Some(11),
                output: Some(4),
                total: Some(15),
                cached_input: None,
                reasoning: None,
                ..Usage::default()
            })
            .expect("an ask is charged");
        println!("turn {turn}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_killed_run_still_reads() {
    let ground = Ground::new();
    let mut child = Command::new(std::env::current_exe().expect("the test binary"))
        .args([
            "--exact",
            "child_writes_entries_until_it_is_killed",
            "--ignored",
            "--nocapture",
        ])
        .env("SINDRI_RECORDS_CHILD", &ground.state)
        .env("XDG_STATE_HOME", &ground.state)
        .env("HOME", ground._root.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("the child runs");

    // The child marks its own lines: the test harness prints lines on the same stream.
    let said = BufReader::new(child.stdout.take().expect("the child's stdout"));
    let (mut guid, mut directory, mut last) = (String::new(), PathBuf::new(), 0);
    for line in said.lines() {
        let line = line.expect("a line");
        let (marker, rest) = line.split_once(' ').unwrap_or(("", ""));
        match marker {
            "guid" => guid = rest.to_owned(),
            "dir" => directory = PathBuf::from(rest),
            "turn" => {
                last = rest.parse().expect("a turn number");
                if last == 5 {
                    break;
                }
            }
            _ => {}
        }
    }
    assert!(last >= 5, "the child wrote five turns before it was killed");
    child.kill().expect("the child is killed");
    let status = child.wait().expect("the child is reaped");
    assert_eq!(
        status.signal(),
        Some(9),
        "the child died of SIGKILL and of nothing else: {status:?}"
    );

    let transcript = read_transcript(&directory).expect("the killed run's transcript reads");
    assert_eq!(
        transcript.skipped(),
        0,
        "every line the killed run left is a whole entry"
    );
    let entries = transcript.entries();
    let expected = |turn: u32| {
        vec![
            Entry::Turn {
                turn,
                usage: Usage::default(),
            },
            Entry::Call {
                turn,
                id: Some(SecretSet::default().redact("toolu_1")),
                name: SecretSet::default().redact("bash"),
                arguments: SecretSet::default().redact(r#"{"command": "echo hello"}"#),
            },
            Entry::Result {
                turn,
                id: Some(SecretSet::default().redact("toolu_1")),
                name: SecretSet::default().redact("bash"),
                text: SecretSet::default().redact("exit 0\nhello\n"),
                bytes: 12,
                elapsed_ms: 3,
                exit: Some(Exit::Code(0)),
            },
            Entry::Assistant {
                turn,
                text: SecretSet::default().redact("hello."),
            },
        ]
    };
    for turn in 1..=last {
        let base = (turn as usize - 1) * 4;
        assert!(
            entries.len() >= base + 4,
            "turn {turn} was written before the kill and is not whole in the transcript: {entries:?}"
        );
        assert_eq!(
            &entries[base..base + 4],
            expected(turn).as_slice(),
            "every entry up to the last turn boundary must be there"
        );
    }
    let in_flight = expected(last + 1);
    assert!(
        entries.len() - last as usize * 4 <= 4,
        "a kill costs the in-flight turn and nothing more: {entries:?}"
    );
    for (written, wanted) in entries[last as usize * 4..].iter().zip(&in_flight) {
        assert_eq!(
            written, wanted,
            "the in-flight turn is written in order, one entry at a time"
        );
    }

    let document = json(&directory.join("session.json"));
    assert_eq!(
        document["session"],
        json!(guid),
        "the GUID the child printed is the document's `session`"
    );
    assert_eq!(
        document["stopped"],
        json!("running"),
        "a killed run did not stop; it was left"
    );
    assert!(
        document["turns"].as_u64().is_some_and(|turns| turns >= 5),
        "the document counts the turns that started: {document}"
    );
    assert!(
        document["usage"]["input"]
            .as_u64()
            .is_some_and(|input| input >= 55),
        "the document's usage was rewritten as the run went too: {document}"
    );
    assert!(document.get("end").is_none(), "{document}");
}

#[test]
fn published_status_carries_running_and_settled_jobs() {
    let ground = Ground::new();
    let session = ground.session();
    let mut record = ground.record(&session);
    let job = session.directory().join("jobs/1");
    std::fs::create_dir_all(&job).unwrap();
    std::fs::write(job.join("cmd"), "sleep 1").unwrap();
    record.told(Told::Idle).unwrap();
    let statuses = records::read_status(session.directory()).unwrap();
    let running: Value = serde_json::from_slice(&statuses.last().unwrap().json()).unwrap();
    assert_eq!(running["jobs"][0]["state"], "running");
    assert_eq!(running["jobs"][0]["command"], "sleep 1");
    std::thread::sleep(Duration::from_millis(25));
    records::refresh_jobs(session.directory()).unwrap();
    let statuses = records::read_status(session.directory()).unwrap();
    let live: Value = serde_json::from_slice(&statuses.last().unwrap().json()).unwrap();
    assert!(live["jobs"][0]["elapsed_ms"].as_u64().unwrap() >= 25);
    std::fs::write(
        job.join("status"),
        r#"{"exit":7,"elapsed_ms":1250,"promoted":true,"signal":null}"#,
    )
    .unwrap();
    records::refresh_jobs(session.directory()).unwrap();
    let statuses = records::read_status(session.directory()).unwrap();
    let ended: Value = serde_json::from_slice(&statuses.last().unwrap().json()).unwrap();
    assert_eq!(ended["jobs"][0]["state"], "finished");
    assert_eq!(ended["jobs"][0]["exit"], 7);
    assert_eq!(ended["jobs"][0]["elapsed_ms"], 1250);
}

#[test]
fn malformed_terminal_job_status_is_not_reported_as_a_finished_job() {
    let ground = Ground::new();
    let session = ground.session();
    let job = session.directory().join("jobs/1");
    std::fs::create_dir_all(&job).unwrap();
    std::fs::write(job.join("cmd"), "sleep 1").unwrap();
    std::fs::write(
        job.join("status"),
        r#"{"exit":"bad","elapsed_ms":"bad","promoted":true,"signal":null}"#,
    )
    .unwrap();
    assert!(records::job_facts(session.directory()).is_empty());
}
