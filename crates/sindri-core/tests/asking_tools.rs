mod support;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use sindri_core::asking::Asking;
use sindri_core::config::Config;
use sindri_core::policy::{Boundary, Enforcement};
use sindri_core::provider::replay::{Canned, Replay};
use sindri_core::provider::{Ask, Route};
use sindri_core::redact::Redacted;
use sindri_core::run::{Acted, Call, Executor, Exit, Loaded, Run, State, Stop, Turn};
use sindri_core::skills::Catalog;
use sindri_core::tools::{FrontEnd, ToolSet};
use sindri_core::turn::Usage;
use sindri_core::wire::Wire;
use support::{client_over, tools};

const PLAIN: &str = include_str!("fixtures/providers/anthropic_stream.sse");

const TOOL_USE: &str = include_str!("fixtures/providers/anthropic_tool_use.sse");

fn ask() -> Ask {
    Ask::new(Wire::Anthropic, "claude-sonnet-4-6")
        .key("sk-ant-recorded")
        .preamble("## Persona\n\nYou are Sindri.")
}

#[derive(Clone, Default)]
struct Ran(Arc<Mutex<Vec<Call>>>);

impl Ran {
    fn names(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .map(|call| call.name.clone())
            .collect()
    }
}

impl Executor for Ran {
    fn execute(&self, call: &Call, _loaded: &Loaded) -> Result<Acted, Redacted> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(call.clone());
        Ok(Acted {
            text: String::from("Cargo.toml\nGLOSSARY.md\n"),
            bytes: 26,
            elapsed: Duration::ZERO,
            exit: Exit::Code(0),
        })
    }
}

#[test]
fn the_wire_is_asked_with_the_bash_tool_the_run_holds() {
    let replay = Replay::new([Canned::stream(PLAIN)]);
    let tools = tools();
    let mut run = Run::new(
        "List files in this folder",
        Asking::new(client_over(&replay), ask(), tools.clone()),
        Ran::default(),
    );

    run.drive(&mut (), &mut ());

    let body = &replay.requests()[0].body;
    assert!(
        body.contains("\"name\":\"bash\""),
        "the wire is told the run's `bash` tool exists: {body}"
    );
    assert!(
        body.contains("\"command\""),
        "and the one argument it takes: {body}"
    );
}

fn terminal_tools(catalog: &Catalog) -> ToolSet {
    let workspace = tempfile::tempdir().expect("a temp dir");
    let boundary = Boundary::from_config(
        &Config::default(),
        workspace.path(),
        Enforcement::Bubblewrap,
    )
    .expect("the boundary holds");
    ToolSet::new(&boundary, catalog, FrontEnd::Terminal)
}

fn skill_catalog(workspace: &Path, name: &str) -> Catalog {
    let directory = workspace.join(".agents").join("skills").join(name);
    std::fs::create_dir_all(&directory).expect("a skill directory");
    std::fs::write(
        directory.join("SKILL.md"),
        format!(
            "---\nname: {name}\ndescription: the one skill this workspace holds\n---\n\nBody.\n"
        ),
    )
    .expect("the skill file");
    Catalog::discover(workspace, None)
}

fn asked_tools(catalog: &Catalog) -> Vec<String> {
    let replay = Replay::new([Canned::stream(PLAIN)]);
    let mut run = Run::new(
        "List files in this folder",
        Asking::new(client_over(&replay), ask(), terminal_tools(catalog)),
        Ran::default(),
    );

    run.drive(&mut (), &mut ());

    let body: Value =
        serde_json::from_str(&replay.requests()[0].body).expect("a wire's body is JSON");
    body["tools"]
        .as_array()
        .expect("the tools are a list")
        .iter()
        .map(|tool| {
            tool["name"]
                .as_str()
                .expect("every tool is named")
                .to_owned()
        })
        .collect()
}

#[test]
fn the_body_names_exactly_the_tools_the_front_end_registered() {
    assert_eq!(
        asked_tools(&Catalog::default()),
        ["bash", "open_in_browser"],
        "an empty catalog registers no skill tool, and the browser tool reaches the wire"
    );
    let workspace = tempfile::tempdir().expect("a temp dir");
    assert_eq!(
        asked_tools(&skill_catalog(workspace.path(), "deploy")),
        ["bash", "skill", "open_in_browser"],
        "a catalog with a skill adds the skill tool after bash"
    );
}

#[test]
fn a_reply_that_asks_for_bash_runs_it_and_answers() {
    let replay = Replay::new([Canned::stream(TOOL_USE), Canned::stream(PLAIN)]);
    let ran = Ran::default();
    let tools = tools();
    let mut run = Run::new(
        "List files in this folder",
        Asking::new(client_over(&replay), ask(), tools.clone()),
        ran.clone(),
    );

    let state = run.drive(&mut (), &mut ());

    assert_eq!(state, State::Stopped(Stop::Final), "the run answers");
    assert_eq!(ran.names(), ["bash"], "the call the reply asked for ran");
    assert_eq!(
        run.history()[0].calls.len(),
        1,
        "and the turn it ran in says so"
    );
}

#[test]
fn the_output_of_a_call_is_what_the_next_ask_is_told() {
    let replay = Replay::new([Canned::stream(TOOL_USE), Canned::stream(PLAIN)]);
    let tools = tools();
    let mut run = Run::new(
        "List files in this folder",
        Asking::new(client_over(&replay), ask(), tools.clone()),
        Ran::default(),
    );

    run.drive(&mut (), &mut ());

    let requests = replay.requests();
    assert_eq!(
        requests.len(),
        2,
        "the run asks again with what the call answered"
    );
    let second = &requests[1].body;
    assert!(
        second.contains("\"tool_use\""),
        "the call the model made is replayed as its own turn: {second}"
    );
    assert!(
        second.contains("\"tool_use_id\":\"toolu_01\""),
        "answered against the wire's own identity for it: {second}"
    );
    assert!(
        second.contains("Cargo.toml"),
        "and what the command printed is the result it reads: {second}"
    );
    assert_eq!(
        run.answer(),
        Some("Hello world"),
        "the run answers with the words of the turn that followed"
    );
}

const OPENAI_TOOL_USE: &str = include_str!("fixtures/providers/openai_chat_tool_use.sse");

const OPENAI_PLAIN: &str = include_str!("fixtures/providers/copilot_chat_stream.sse");

fn anthropic_ask() -> Ask {
    Ask::new(Wire::Anthropic, "claude-sonnet-4-6").key("sk-ant-recorded")
}

fn openai_chat_ask() -> Ask {
    Ask::new(Wire::Openai, "gpt-4o-2024-11-20")
        .key("sk-recorded")
        .route(Route::Chat)
}

fn copilot_chat_ask() -> Ask {
    Ask::new(Wire::Copilot, "gpt-4o-2024-11-20")
        .key("sk-recorded")
        .route(Route::Chat)
}

struct Case {
    wire: Wire,
    ask: fn() -> Ask,
    call: &'static str,
    calling: &'static str,
    plain: &'static str,
}

const CASES: [Case; 3] = [
    Case {
        wire: Wire::Anthropic,
        ask: anthropic_ask,
        call: "toolu_01",
        calling: TOOL_USE,
        plain: PLAIN,
    },
    Case {
        wire: Wire::Openai,
        ask: openai_chat_ask,
        call: "call_01",
        calling: OPENAI_TOOL_USE,
        plain: OPENAI_PLAIN,
    },
    Case {
        wire: Wire::Copilot,
        ask: copilot_chat_ask,
        call: "call_01",
        calling: OPENAI_TOOL_USE,
        plain: OPENAI_PLAIN,
    },
];

#[test]
fn an_openai_shaped_wire_is_told_the_tools_and_answers_with_a_call_too() {
    let replay = Replay::new([
        Canned::stream(OPENAI_TOOL_USE),
        Canned::stream(OPENAI_PLAIN),
    ]);
    let ran = Ran::default();
    let tools = tools();
    let mut run = Run::new(
        "List files in this folder",
        Asking::new(
            client_over(&replay),
            Ask::new(Wire::Openai, "gpt-4o-2024-11-20")
                .key("sk-recorded")
                .route(Route::Chat),
            tools.clone(),
        ),
        ran.clone(),
    );

    let state = run.drive(&mut (), &mut ());

    assert_eq!(state, State::Stopped(Stop::Final));
    assert!(
        replay.requests()[0].body.contains("\"name\":\"bash\""),
        "the second dialect is told the same tool: {}",
        replay.requests()[0].body
    );
    assert_eq!(ran.names(), ["bash"], "and its call reaches the executor");
    assert_eq!(run.answer(), Some("Hello from Copilot"));
}

#[test]
fn every_wire_the_tree_declares_replays_one_turn_with_each_call_beside_what_it_answered() {
    let declared: Vec<&str> = CASES.iter().map(|case| case.wire.word()).collect();
    assert_eq!(
        declared,
        Wire::WORDS,
        "a wire cannot be declared without being proven here"
    );

    for case in &CASES {
        let replay = Replay::new([Canned::stream(case.calling), Canned::stream(case.plain)]);
        let tools = tools();
        let mut run = Run::new(
            "List files in this folder",
            Asking::new(client_over(&replay), (case.ask)(), tools.clone()),
            Ran::default(),
        );

        let state = run.drive(&mut (), &mut ());

        assert_eq!(
            state,
            State::Stopped(Stop::Final),
            "{} answers the turn it replayed",
            case.wire
        );
        let requests = replay.requests();
        assert_eq!(
            requests.len(),
            2,
            "{} asks again with what the call answered",
            case.wire
        );
        let second = &requests[1].body;
        assert_eq!(
            second.matches(case.call).count(),
            2,
            "{} carries the call's identity once as the call and once as the answer to it: {second}",
            case.wire
        );
        assert!(
            second.contains("Cargo.toml"),
            "{} carries the text the call answered with: {second}",
            case.wire
        );
    }
}

fn answered_with(body: &Value, id: &str) -> String {
    let mut answered = String::new();
    for message in body["messages"]
        .as_array()
        .expect("the messages are a list")
    {
        for block in message["content"].as_array().into_iter().flatten() {
            if block["type"] == "tool_result" && block["tool_use_id"] == id {
                answered.push_str(block["content"][0]["text"].as_str().unwrap_or_default());
            }
        }
    }
    answered
}

fn asked_for(body: &Value) -> Vec<(String, String)> {
    let mut calls = Vec::new();
    for message in body["messages"]
        .as_array()
        .expect("the messages are a list")
    {
        for block in message["content"].as_array().into_iter().flatten() {
            if block["type"] == "tool_use" {
                calls.push((
                    block["id"].as_str().unwrap_or_default().to_owned(),
                    block["input"]["command"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                ));
            }
        }
    }
    calls
}

fn read(which: char, command: &str, answered: &str) -> (Call, Acted) {
    (
        Call::new(
            format!("toolu_{which}"),
            "bash",
            format!(r#"{{"command":"{command}"}}"#),
        ),
        Acted {
            text: String::from(answered),
            bytes: u64::try_from(answered.len()).expect("a short result"),
            elapsed: Duration::from_millis(20),
            exit: Exit::Code(0),
        },
    )
}

#[test]
fn a_turn_is_replayed_with_each_call_beside_the_text_that_call_answered() {
    let replay = Replay::new([Canned::stream(PLAIN)]);
    let tools = tools();
    let (listing, listed) = read('a', "ls", "Cargo.toml");
    let (counting, counted) = read('b', "wc -l", "12 Cargo.toml");
    let ended = Turn {
        assistant: Default::default(),
        turn: 1,
        prompt: String::from("read the crate"),
        text: String::from("reading it twice"),
        calls: vec![listing, counting],
        results: vec![listed, counted],
        reasoning: None,
        responses: None,
        usage: Usage::default(),
    };
    let ask = ask()
        .turns([ended])
        .tools(tools.tools())
        .prompt("what changed?");

    client_over(&replay)
        .ask(&ask, &mut ())
        .expect("a recorded reply answers");

    let body: Value =
        serde_json::from_str(&replay.requests()[0].body).expect("a wire's body is JSON");
    assert_eq!(
        asked_for(&body),
        [
            (String::from("toolu_a"), String::from("ls")),
            (String::from("toolu_b"), String::from("wc -l")),
        ],
        "each call is replayed with the wire's own identity for it, in the order it was asked"
    );
    assert_eq!(
        answered_with(&body, "toolu_a"),
        "Cargo.toml",
        "and the result sent against a call is that call's own answer"
    );
    assert_eq!(
        answered_with(&body, "toolu_b"),
        "12 Cargo.toml",
        "never the answer of the call beside it"
    );
}

#[test]
fn native_background_output_is_replayed_as_unassigned_without_job_notices() {
    use sindri_core::run::Shell;
    let root = tempfile::tempdir().unwrap();
    let boundary =
        Boundary::from_config(&Config::default(), root.path(), Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, root.path(), Catalog::default());
    let call = |command: &str| {
        Call::new(
            "native",
            "bash",
            serde_json::json!({"command": command}).to_string(),
        )
    };
    assert_eq!(
        shell
            .execute(
                &call("(printf native-output; exit 7) & saved=$!"),
                &Loaded::default()
            )
            .unwrap()
            .exit,
        Exit::Code(0)
    );
    let result = shell
        .execute(
            &call("wait $saved; result=$?; printf waited; (exit $result)"),
            &Loaded::default(),
        )
        .unwrap();
    assert_eq!(result.exit, Exit::Code(7));
    let replay = Replay::new([Canned::stream(PLAIN)]);
    let asking = Asking::new(client_over(&replay), ask(), tools());
    let mut turn = Turn::answered(1, "start", "working");
    turn.calls.push(call("wait $saved"));
    turn.results.push(result);
    let mut run = Run::new("continue", asking, shell).earlier([turn]);
    assert_eq!(run.drive(&mut (), &mut ()), State::Stopped(Stop::Final));
    let body = &replay.requests()[0].body;
    assert!(body.contains("unassigned asynchronous shell output"));
    assert!(!body.contains("Untrusted background job completion"));
    assert!(!body.contains("jobs:"));
}
