use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sindri_core::config::Config;
use sindri_core::open::{Ground, Handover, Opener, Opening};
use sindri_core::policy::{
    Boundary, DEFAULT_COMMAND_BUDGET_MS, DEFAULT_OUTPUT_BUDGET_BYTES, Enforcement,
};
use sindri_core::provider::{Deltas, Failure, Usage};
use sindri_core::records::Told;
use sindri_core::redact::{Redacted, SecretSet};
use sindri_core::run::{
    Acted, Budget, Call, Cancel, Executor, Exit, Limits, Load, Loaded, Reply, Request, Responder,
    Run, Settled, Shell, State, Stop, Turn, Witness,
};
use sindri_core::skills::Catalog;
use sindri_core::tools::{FrontEnd, ToolSet};
use sindri_core::wire::Wire;

#[derive(Debug, Default)]
struct Transcript {
    text: String,
}

impl Deltas for Transcript {
    fn text(&mut self, fragment: &str) {
        self.text.push_str(fragment);
    }

    fn reasoning(&mut self, _fragment: &str) {}
}

struct Scripted {
    replies: Mutex<VecDeque<Reply>>,
    seen: Arc<Mutex<Vec<Request>>>,
}

impl Scripted {
    fn answering(replies: impl IntoIterator<Item = Reply>) -> Scripted {
        Scripted {
            replies: Mutex::new(replies.into_iter().collect()),
            seen: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn log(&self) -> Arc<Mutex<Vec<Request>>> {
        Arc::clone(&self.seen)
    }
}

impl Responder for Scripted {
    fn respond(&self, request: &Request, deltas: &mut dyn Deltas) -> Result<Reply, Failure> {
        self.seen
            .lock()
            .expect("the log is not poisoned")
            .push(request.clone());
        let mut replies = self.replies.lock().expect("the script is not poisoned");
        let reply = match replies.len() {
            0 => return Err(Failure::unconfigured(Wire::Openai)),
            1 => replies.front().cloned(),
            _ => replies.pop_front(),
        }
        .expect("a reply is scripted");
        deltas.text(&reply.text);
        if let Some(reasoning) = &reply.reasoning {
            deltas.reasoning(reasoning);
        }
        Ok(reply)
    }
}

fn command(line: &str) -> Call {
    Call::new("toolu_1", "bash", format!(r#"{{"command":"{line}"}}"#))
}

fn loopy() -> Reply {
    Reply::asking("more", [command("true")])
}

fn spent(input: Option<u64>, output: Option<u64>) -> Usage {
    Usage {
        input,
        output,
        ..Usage::default()
    }
}

struct Tools {
    elapsed: Duration,
    bytes: u64,
    broken: bool,
    during: Option<Box<dyn Fn() + Send + Sync>>,
    seen: Arc<Mutex<Vec<Call>>>,
}

impl Tools {
    fn cheap() -> Tools {
        Tools::costing(Duration::ZERO, 0)
    }

    fn costing(elapsed: Duration, bytes: u64) -> Tools {
        Tools {
            elapsed,
            bytes,
            broken: false,
            during: None,
            seen: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn broken() -> Tools {
        Tools {
            broken: true,
            ..Tools::cheap()
        }
    }

    fn during(mut self, during: impl Fn() + Send + Sync + 'static) -> Tools {
        self.during = Some(Box::new(during));
        self
    }

    fn ledger(&self) -> Arc<Mutex<Vec<Call>>> {
        Arc::clone(&self.seen)
    }
}

fn calls(ledger: &Arc<Mutex<Vec<Call>>>) -> Vec<Call> {
    ledger.lock().expect("the log is not poisoned").clone()
}

impl Executor for Tools {
    fn execute(&self, call: &Call, _loaded: &Loaded) -> Result<Acted, Redacted> {
        self.seen
            .lock()
            .expect("the log is not poisoned")
            .push(call.clone());
        if let Some(during) = &self.during {
            during();
        }
        if self.broken {
            return Err(SecretSet::default().redact("the command could not be run"));
        }
        Ok(Acted {
            original_text: None,
            text: String::from("exit 0\n"),
            bytes: self.bytes,
            elapsed: self.elapsed,
            exit: Exit::Code(0),
        })
    }
}

fn requests(log: &Arc<Mutex<Vec<Request>>>) -> Vec<Request> {
    log.lock().expect("the log is not poisoned").clone()
}

#[derive(Default)]
struct Watching {
    began: usize,
    ended: Vec<u32>,
    told: Vec<Told>,
    settled: Vec<(State, Turn, Usage)>,
}

impl Witness for Watching {
    fn began(&mut self) {
        self.began += 1;
    }

    fn ended(&mut self, ended: &Turn) {
        self.ended.push(ended.turn);
    }

    fn told(&mut self, told: Told) {
        self.told.push(told);
    }

    fn settled(&mut self, settled: &Settled<'_>) {
        self.settled
            .push((settled.state.clone(), settled.kept.clone(), *settled.spent));
    }
}

fn told_turns(watching: &Watching) -> (Vec<u32>, Vec<u32>) {
    let mut asking = Vec::new();
    let mut waiting = Vec::new();
    for told in &watching.told {
        match told {
            Told::Asking { turn } => asking.push(*turn),
            Told::Waiting { turn } => waiting.push(*turn),
            Told::Idle | Told::Compacted { .. } | Told::Stopped { .. } => {}
        }
    }
    (asking, waiting)
}

#[test]
fn a_turn_that_asks_for_a_command_tells_the_run_it_is_waiting_before_that_command_runs() {
    let mut run = Run::new(
        "count the files",
        Scripted::answering([
            Reply::asking("running it", [command("true")]),
            Reply::answer("none of them"),
        ]),
        Tools::cheap(),
    );
    let mut watching = Watching::default();

    run.drive(&mut Transcript::default(), &mut watching);

    assert_eq!(
        watching.told,
        [
            Told::Asking { turn: 1 },
            Told::Waiting { turn: 1 },
            Told::Asking { turn: 2 },
            Told::Stopped {
                turn: 2,
                stop: Stop::Final,
            },
        ],
        "the run says each phase it is in beside the turn it is on, and the stop last"
    );
}

#[test]
fn a_run_that_answers_straight_away_is_told_it_asked_once_and_then_stopped() {
    let mut run = Run::new(
        "say hi",
        Scripted::answering([Reply::answer("hello")]),
        Tools::cheap(),
    );
    let mut watching = Watching::default();

    run.drive(&mut Transcript::default(), &mut watching);

    assert_eq!(
        watching.told,
        [
            Told::Asking { turn: 1 },
            Told::Stopped {
                turn: 1,
                stop: Stop::Final,
            },
        ],
        "a run that asked nothing on the way is told it asked and stopped, and no turn more"
    );
}

#[test]
fn a_run_of_three_asking_turns_tells_the_runs_own_turns_never_renumbered() {
    let mut run = Run::new(
        "count the files",
        Scripted::answering([
            Reply::asking("one", [command("true")]),
            Reply::asking("two", [command("true")]),
            Reply::asking("three", [command("true")]),
        ]),
        Tools::cheap(),
    )
    .limits(Limits::new(3, Duration::from_secs(60), 10_000_000));
    let mut watching = Watching::default();

    run.drive(&mut Transcript::default(), &mut watching);

    let (asking, waiting) = told_turns(&watching);
    assert_eq!(
        asking,
        [1, 2, 3],
        "each turn is told as the run's own, counted from one"
    );
    assert_eq!(
        waiting,
        [1, 2, 3],
        "and every waiting turn is the turn that asked, renumbered by nothing"
    );
    assert_eq!(
        watching.told.last(),
        Some(&Told::Stopped {
            turn: 3,
            stop: Stop::MaxTurns(Some(3)),
        }),
        "the stop names the turn the run actually took"
    );
}

#[test]
fn the_loop_reports_each_turn_it_settled_once_and_the_state_it_settled_on() {
    let mut run = Run::new(
        "count the files",
        Scripted::answering([
            Reply::asking("running it", [command("true")]).spent(spent(Some(1_000), Some(10))),
            Reply::asking("running it again", [command("false")])
                .spent(spent(Some(1_200), Some(20))),
            Reply::answer("none of them"),
        ]),
        Tools::cheap(),
    );
    let mut watching = Watching::default();

    let state = run.drive(&mut Transcript::default(), &mut watching);

    assert_eq!(state, State::Stopped(Stop::Final));
    assert_eq!(watching.began, 1, "the loop opens the run once");
    assert_eq!(
        watching.ended,
        [1, 2, 3],
        "each turn it took is reported once, in the order it took them"
    );
    let [(state, kept, spent)] = watching.settled.as_slice() else {
        panic!("the loop settles once: {:?}", watching.settled.len());
    };
    assert_eq!(state, &State::Stopped(Stop::Final));
    assert_eq!(
        kept.text, "none of them",
        "the turn a conversation keeps is the one it ended on"
    );
    assert_eq!(
        (spent.input, spent.output),
        (Some(2_200), Some(30)),
        "what its turns spent, summed"
    );

    let again = run.drive(&mut Transcript::default(), &mut watching);

    assert_eq!(
        again,
        State::Stopped(Stop::Final),
        "a run that has stopped is driven no further"
    );
    assert_eq!(watching.began, 1, "and it is opened no second time");
    assert_eq!(
        watching.ended,
        [1, 2, 3],
        "nor does a pass that takes no turn report the one before it again"
    );
    assert_eq!(
        watching.settled.len(),
        1,
        "the loop settles once for the run it settled"
    );
}

#[test]
fn a_turn_is_one_request_and_the_calls_it_asks_for() {
    let model = Scripted::answering([Reply::asking("running it", [command("true")])]);
    let mut run = Run::new("count the files", model, Tools::cheap());

    let state = run.turn(&mut Transcript::default(), &mut ());

    assert_eq!(
        run.turns(),
        1,
        "one turn is one request, however many calls it asked for"
    );
    assert_eq!(
        state,
        State::Running,
        "a turn that asked for a call has not answered yet"
    );
}

#[test]
fn a_turn_carries_what_that_turns_ask_spent_and_not_the_total() {
    let mut run = Run::new(
        "count the files",
        Scripted::answering([
            Reply::asking("running it", [command("true")]).spent(spent(Some(1_200), Some(20))),
            Reply::answer("twelve").spent(spent(Some(1_400), Some(9))),
        ]),
        Tools::cheap(),
    );

    run.drive(&mut Transcript::default(), &mut ());

    let history = run.history();
    assert_eq!(history.len(), 2, "two asks, two turns");
    assert_eq!(
        history[1].usage.input,
        Some(1_400),
        "the second turn is the second ask's input, and never the sum of both"
    );
    assert_eq!(
        history[0].usage.input,
        Some(1_200),
        "and the first keeps its own ask's report"
    );
    assert_eq!(
        history[1].usage.output,
        Some(9),
        "the output rides the same turn, so one turn's cost is in one place"
    );
}

#[test]
fn a_turn_holds_the_prompt_the_run_was_asked() {
    let mut run = Run::new(
        "count the files",
        Scripted::answering([Reply::answer("twelve")]),
        Tools::cheap(),
    );

    run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(
        run.history()[0].prompt,
        "count the files",
        "a turn is the prompt beside the answer it got, so it keeps the reader's own \
         words and not only what came back"
    );
}

#[test]
fn a_run_keeps_the_reasoning_its_reply_brought_beside_the_turn_it_produced() {
    let mut run = Run::new(
        "why does the retry test fail?",
        Scripted::answering([Reply {
            reasoning: Some(String::from("read the retry helper first")),
            responses: None,
            ..Reply::answer("it was the retry")
        }]),
        Tools::cheap(),
    );

    run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(
        run.history()[0].reasoning.as_deref(),
        Some("read the retry helper first"),
        "the thought a turn was thought through rides the turn, so the record has it to write"
    );
    assert_eq!(
        run.kept().reasoning.as_deref(),
        Some("read the retry helper first"),
        "and the turn a conversation keeps carries it too"
    );
}

#[test]
fn an_ask_that_reported_no_input_leaves_the_size_unknown_rather_than_zero() {
    let mut run = Run::new(
        "say hi",
        Scripted::answering([
            Reply::asking("running it", [command("true")]).spent(spent(None, Some(3))),
            Reply::answer("hello"),
        ]),
        Tools::cheap(),
    );

    run.drive(&mut Transcript::default(), &mut ());

    let history = run.history();
    assert_eq!(
        history[0].usage.input, None,
        "a count nobody reported is absent, not a size of zero"
    );
    assert_eq!(
        history[0].usage.output,
        Some(3),
        "and the half that was reported is still reported"
    );
    assert_eq!(
        history[1].usage,
        Usage::default(),
        "a reply built without a spend carries nothing spent"
    );
}

#[test]
fn a_run_handed_the_turns_that_came_before_it_hands_them_to_every_request() {
    let model = Scripted::answering([Reply::answer("Glenn")]);
    let log = model.log();
    let mut run = Run::new("what is my name?", model, Tools::cheap()).earlier(vec![
        Turn::answered(1, "hi my name is Glenn", "nice to meet you, Glenn"),
        Turn::answered(2, "is it raining?", "it is raining"),
    ]);

    run.drive(&mut Transcript::default(), &mut ());

    let seen = requests(&log);
    assert_eq!(
        seen[0].prompt(),
        "what is my name?",
        "the prompt this run was started with is still its own"
    );
    let replayed: Vec<(&str, &str)> = seen[0]
        .earlier()
        .iter()
        .map(|ended| (ended.prompt.as_str(), ended.text.as_str()))
        .collect();
    assert_eq!(
        replayed,
        [
            ("hi my name is Glenn", "nice to meet you, Glenn"),
            ("is it raining?", "it is raining")
        ],
        "the turns that ended before it are handed over in the order they ended"
    );
}

#[test]
fn a_run_handed_nothing_asks_with_nothing_from_before_it() {
    let model = Scripted::answering([Reply::answer("hello")]);
    let log = model.log();
    let mut run = Run::new("say hi", model, Tools::cheap());

    run.drive(&mut Transcript::default(), &mut ());

    assert!(
        requests(&log)[0].earlier().is_empty(),
        "batch mode asks one prompt and carries nothing, exactly as it does today"
    );
}

#[test]
fn a_responder_is_handed_the_very_turn_the_run_keeps() {
    let earlier = vec![Turn::answered(
        1,
        "hi my name is Glenn",
        "nice to meet you, Glenn",
    )];
    let model = Scripted::answering([
        Reply::asking("running it", [command("true")]).spent(spent(Some(1_200), Some(20))),
        Reply::answer("it was the retry"),
    ]);
    let log = model.log();
    let mut run =
        Run::new("why does the retry test fail?", model, Tools::cheap()).earlier(earlier.clone());

    run.drive(&mut Transcript::default(), &mut ());

    let asked = Turn {
        completions: Vec::new(),
        assistant: Default::default(),
        turn: 1,
        prompt: String::from("why does the retry test fail?"),
        text: String::from("running it"),
        calls: vec![Call::new("toolu_1", "bash", r#"{"command":"true"}"#)],
        results: vec![Acted {
            original_text: None,
            text: String::from("exit 0\n"),
            bytes: 0,
            elapsed: Duration::ZERO,
            exit: Exit::Code(0),
        }],
        reasoning: None,
        responses: None,
        usage: Usage {
            input: Some(1_200),
            output: Some(20),
            ..Usage::default()
        },
    };
    let seen = requests(&log);
    assert_eq!(
        seen[1].history(),
        std::slice::from_ref(&asked),
        "the second ask is handed the first turn itself, results and spend included"
    );
    assert_eq!(
        seen[1].earlier(),
        earlier,
        "beside the turns the run joins, and no others"
    );
    assert_eq!(
        run.kept(),
        Turn::answered(2, "why does the retry test fail?", "it was the retry"),
        "and the turn a conversation keeps is that prompt beside the reply's words"
    );
}

#[test]
fn a_run_keeps_its_prompt_beside_the_answer_it_got() {
    let model = Scripted::answering([
        Reply::asking("let me read the test", [command("true")]),
        Reply::answer("it was the retry"),
    ]);
    let mut run = Run::new("why does the retry test fail?", model, Tools::cheap());

    run.drive(&mut Transcript::default(), &mut ());

    let kept = run.kept();
    assert_eq!(
        kept.prompt, "why does the retry test fail?",
        "the words this run was asked with"
    );
    assert_eq!(
        kept.text, "it was the retry",
        "beside the turn it ended on, and never the words of a turn before it"
    );
}

#[test]
fn a_run_keeps_the_very_turn_it_took() {
    let mut run = Run::new(
        "count the files",
        Scripted::answering([Reply::asking("let me list them", [command("true")])
            .spent(spent(Some(1_200), Some(20)))]),
        Tools::cheap(),
    );

    run.turn(&mut Transcript::default(), &mut ());

    let took = Turn {
        completions: Vec::new(),
        assistant: Default::default(),
        turn: 1,
        prompt: String::from("count the files"),
        text: String::from("let me list them"),
        calls: vec![Call::new("toolu_1", "bash", r#"{"command":"true"}"#)],
        results: vec![Acted {
            original_text: None,
            text: String::from("exit 0\n"),
            bytes: 0,
            elapsed: Duration::ZERO,
            exit: Exit::Code(0),
        }],
        reasoning: None,
        responses: None,
        usage: Usage {
            input: Some(1_200),
            output: Some(20),
            ..Usage::default()
        },
    };

    assert_eq!(
        run.history().last(),
        Some(&took),
        "the run kept the one turn it took"
    );
    assert_eq!(
        run.kept(),
        took,
        "and the turn a conversation keeps is that very turn, results and spend included"
    );
}

#[test]
fn a_run_stopped_on_the_turn_cap_keeps_the_words_of_the_turn_it_ended() {
    let mut run = Run::new("loop", Scripted::answering([loopy()]), Tools::cheap())
        .limits(Limits::new(2, Duration::from_secs(3_600), 8 * 1024 * 1024));

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(state.word(), "max_turns", "a stop that is not final");
    let kept = run.kept();
    assert_eq!(kept.prompt, "loop");
    assert_eq!(
        kept.text, "more",
        "the turns that ended before that stop still join the conversation"
    );
}

#[test]
fn a_run_stopped_on_an_error_keeps_the_words_of_the_turn_it_ended() {
    struct Breaks;

    impl Responder for Breaks {
        fn respond(&self, request: &Request, _deltas: &mut dyn Deltas) -> Result<Reply, Failure> {
            match request.turn() {
                1 => Ok(Reply::asking("working", [command("true")])),
                _ => Err(Failure::unconfigured(Wire::Openai)),
            }
        }
    }

    let mut run = Run::new("work", Breaks, Tools::cheap());

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(state.word(), "error");
    assert_eq!(
        run.kept().text,
        "working",
        "a run that broke still joins with the turn that ended before it broke"
    );
}

#[test]
fn a_run_stopped_on_cancellation_keeps_the_words_of_the_turn_it_ended() {
    let cancel = Cancel::new();
    let interrupting = cancel.clone();
    let mut run = Run::new(
        "work",
        Scripted::answering([Reply::asking("working", [command("one")])]),
        Tools::cheap().during(move || interrupting.now()),
    )
    .cancel(cancel);

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(state.word(), "cancelled");
    assert_eq!(
        run.kept().text,
        "working",
        "a run the reader stopped still joins with the turn that ended before it"
    );
}

#[test]
fn a_run_stopped_on_its_clock_budget_keeps_the_words_of_the_turn_it_ended() {
    let mut run = Run::new(
        "work",
        Scripted::answering([Reply::asking("working", [command("one")])]),
        Tools::costing(Duration::from_secs(40 * 60), 0),
    )
    .limits(Limits::new(
        250,
        Duration::from_secs(60 * 60),
        8 * 1024 * 1024,
    ));

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(state.word(), "budget");
    assert_eq!(
        run.kept().text,
        "working",
        "a run that spent its budget still joins with the turn that ended before it"
    );
}

#[test]
fn a_run_that_got_no_answer_keeps_the_words_it_was_asked_with_alone() {
    let mut run = Run::new(
        "read the failing test",
        Scripted::answering([Reply::answer("too late")]),
        Tools::cheap(),
    );
    run.canceller().now();

    run.drive(&mut Transcript::default(), &mut ());

    let kept = run.kept();
    assert_eq!(kept.prompt, "read the failing test");
    assert_eq!(
        kept.text, "",
        "a prompt whose answer never came keeps no words it did not get"
    );
}

#[test]
fn a_complete_answer_stops_the_run_as_final_with_exit_zero() {
    let mut run = Run::new(
        "say hi",
        Scripted::answering([Reply::answer("hello")]),
        Tools::cheap(),
    );
    let mut transcript = Transcript::default();

    let state = run.turn(&mut transcript, &mut ());

    assert_eq!(state.word(), "final");
    assert_eq!(state.stop().map(Stop::exit_code), Some(0));
    assert_eq!(run.answer(), Some("hello"));
    assert_eq!(
        transcript.text, "hello",
        "the fragments reached the sink as they landed"
    );
}

#[test]
fn the_turn_cap_defaults_to_two_hundred_and_fifty_and_exits_one_hundred() {
    let mut run = Run::new("loop", Scripted::answering([loopy()]), Tools::cheap());

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(run.turns(), 250, "the cap uses its own default");
    assert_eq!(state.word(), "max_turns");
    assert_eq!(state.stop().map(Stop::exit_code), Some(100));
    assert!(
        run.answer().is_none(),
        "a run that never answered writes nothing to stdout"
    );
}

#[test]
fn the_turn_cap_obeys_the_dial_it_is_given() {
    let mut run = Run::new("loop", Scripted::answering([loopy()]), Tools::cheap())
        .limits(Limits::new(3, Duration::from_secs(3_600), 8 * 1024 * 1024));

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(run.turns(), 3);
    assert_eq!(state.word(), "max_turns");
}

#[test]
fn a_failed_request_stops_the_run_as_error_with_exit_one() {
    let mut run = Run::new(
        "ask",
        Scripted::answering(std::iter::empty()),
        Tools::cheap(),
    );

    let state = run.turn(&mut Transcript::default(), &mut ());

    assert_eq!(state.word(), "error");
    assert_eq!(state.stop().map(Stop::exit_code), Some(1));
    let said = state
        .stop()
        .and_then(Stop::sentence)
        .expect("a failure says what failed");
    assert!(
        said.contains("needs a credential"),
        "the failure keeps its one safe line: {said}"
    );
    assert!(run.answer().is_none());
}

#[test]
fn a_tool_that_cannot_run_stops_the_run_as_error() {
    let mut run = Run::new(
        "run it",
        Scripted::answering([Reply::asking("trying", [command("true")])]),
        Tools::broken(),
    );

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(state.word(), "error");
    assert_eq!(
        state.stop().and_then(Stop::sentence).as_deref(),
        Some("the command could not be run")
    );
}

#[test]
fn a_running_run_says_running_and_the_stop_set_is_five_words() {
    let mut run = Run::new(
        "say hi",
        Scripted::answering([Reply::answer("hello")]),
        Tools::cheap(),
    );

    assert_eq!(
        run.state().word(),
        "running",
        "a record says running until a stop reason lands"
    );
    assert_eq!(run.state().stop(), None);

    run.turn(&mut Transcript::default(), &mut ());
    assert_eq!(run.state().word(), "final");

    let closed: Vec<(State, &str, u8)> = vec![
        (State::Running, "running", 0),
        (State::Stopped(Stop::Final), "final", 0),
        (State::Stopped(Stop::MaxTurns(Some(3))), "max_turns", 100),
        (State::Stopped(Stop::Budget(Budget::Clock)), "budget", 101),
        (State::Stopped(Stop::Budget(Budget::Output)), "budget", 101),
        (State::Stopped(Stop::Cancelled), "cancelled", 130),
        (
            State::Stopped(Stop::Error(SecretSet::default().redact("boom"))),
            "error",
            1,
        ),
    ];
    for (state, word, code) in &closed {
        assert_eq!(state.word(), *word);
        if let Some(stop) = state.stop() {
            assert_eq!(stop.exit_code(), *code, "{} maps to the code", stop.word());
        }
    }
    assert_eq!(
        closed
            .iter()
            .filter(|(state, ..)| state.stop().is_some())
            .map(|(state, ..)| state.word())
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        5,
        "five stop reasons, and no sixth word to reach"
    );
}

struct Complete;

impl Responder for Complete {
    fn respond(&self, _request: &Request, deltas: &mut dyn Deltas) -> Result<Reply, Failure> {
        deltas.text("an answer");
        Ok(Reply::answer("an answer"))
    }
}

unsafe extern "C" {
    fn raise(signal: i32) -> i32;
}

const SIGINT: i32 = 2;

#[test]
fn the_command_wall_clock_is_a_budget_of_the_whole_run() {
    let limits = Limits::new(250, Duration::from_secs(60 * 60), 8 * 1024 * 1024);
    let tools = Tools::costing(Duration::from_secs(40 * 60), 0);
    let ledger = tools.ledger();
    let mut run = Run::new(
        "work",
        Scripted::answering([Reply::asking("working", [command("one"), command("two")])]),
        tools,
    )
    .limits(limits);

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(state.word(), "budget");
    assert_eq!(state.stop().map(Stop::exit_code), Some(101));
    assert_eq!(
        state.stop().and_then(Stop::sentence).as_deref(),
        Some("the run spent its clock budget")
    );
    assert_eq!(run.turns(), 1, "no turn starts once the clock is spent");
    assert_eq!(
        run.spent().clock(),
        Duration::from_secs(80 * 60),
        "the second call alone was inside the budget; the two together were not"
    );
    assert_eq!(
        calls(&ledger).len(),
        2,
        "no call is run after the budget is spent"
    );
}

#[test]
fn the_output_bytes_are_a_budget_of_the_whole_run() {
    let limits = Limits::new(250, Duration::from_secs(3_600), 8 * 1024 * 1024);
    let tools = Tools::costing(Duration::ZERO, 5 * 1024 * 1024);
    let mut run = Run::new(
        "read everything",
        Scripted::answering([Reply::asking("reading", [command("one"), command("two")])]),
        tools,
    )
    .limits(limits);

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(state.word(), "budget");
    assert_eq!(state.stop().map(Stop::exit_code), Some(101));
    assert_eq!(
        state.stop().and_then(Stop::sentence).as_deref(),
        Some("the run spent its output budget")
    );
    assert_eq!(run.spent().output(), 10 * 1024 * 1024);
}

#[test]
fn two_turns_of_half_an_hour_spend_the_run_an_hour_budget() {
    let limits = Limits::new(250, Duration::from_secs(60 * 60), 8 * 1024 * 1024);
    let model = Scripted::answering([Reply::asking("working", [command("true")])]);
    let log = model.log();
    let mut run = Run::new(
        "work",
        model,
        Tools::costing(Duration::from_secs(30 * 60), 0),
    )
    .limits(limits);

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(state.word(), "budget");
    assert_eq!(run.turns(), 2, "the third turn never starts");
    assert_eq!(
        requests(&log).len(),
        2,
        "a stopped run asks the model nothing more"
    );
}

#[test]
fn cancellation_wins_over_a_budget_spent_in_the_same_turn() {
    let limits = Limits::new(250, Duration::from_secs(60 * 60), 8 * 1024 * 1024);
    let cancel = Cancel::new();
    let interrupted = cancel.clone();
    let tools = Tools::costing(Duration::from_secs(60 * 60), 0).during(move || interrupted.now());
    let ledger = tools.ledger();
    let mut run = Run::new(
        "work",
        Scripted::answering([Reply::asking("working", [command("true")])]),
        tools,
    )
    .limits(limits)
    .cancel(cancel);

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(
        run.spent().exhausted(&limits),
        Some(Budget::Clock),
        "the budget was spent in the same turn, and still lost"
    );
    assert_eq!(state.word(), "cancelled");
    assert_eq!(state.stop().map(Stop::exit_code), Some(130));
    assert_eq!(run.answer(), None, "a cancelled run writes no answer");
    assert_eq!(calls(&ledger).len(), 1, "the run stopped where it stood");
}

#[test]
fn the_budget_that_fired_first_wins_over_the_turn_cap() {
    let limits = Limits::new(1, Duration::from_secs(60 * 60), 8 * 1024 * 1024);
    let mut run = Run::new(
        "work",
        Scripted::answering([Reply::asking("working", [command("one"), command("two")])]),
        Tools::costing(Duration::from_secs(40 * 60), 0),
    )
    .limits(limits);

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(state.word(), "budget");
    assert_eq!(run.spent().exhausted(&limits), Some(Budget::Clock));
}

#[test]
fn the_turn_cap_that_fired_first_wins_over_an_unspent_budget() {
    let limits = Limits::new(2, Duration::from_secs(60 * 60), 8 * 1024 * 1024);
    let mut run = Run::new(
        "work",
        Scripted::answering([Reply::asking("working", [command("true")])]),
        Tools::costing(Duration::from_secs(10 * 60), 0),
    )
    .limits(limits);

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(state.word(), "max_turns");
    assert_eq!(run.turns(), 2);
    assert_eq!(run.spent().exhausted(&limits), None);
}

#[test]
fn clearing_the_history_forgets_the_loaded_skills() {
    let model = Scripted::answering([Reply::asking("working", [command("true")])]);
    let log = model.log();
    let mut run = Run::new("use the skill", model, Tools::cheap());

    run.turn(&mut Transcript::default(), &mut ());
    assert_eq!(run.load_skill("code-review"), Load::Loaded);
    run.clear_history();

    assert!(
        run.skills().is_empty(),
        "the set is cleared with the history"
    );
    assert!(run.history().is_empty());

    run.turn(&mut Transcript::default(), &mut ());

    let seen = requests(&log);
    assert!(seen[1].history().is_empty(), "and remembers nothing");
}

#[test]
fn clearing_the_history_forgets_the_turns_the_run_was_handed_but_not_the_prompt() {
    let model = Scripted::answering([Reply::answer("hello")]);
    let log = model.log();
    let mut run = Run::new("say hi", model, Tools::cheap()).earlier(vec![Turn::answered(
        1,
        "hi my name is Glenn",
        "nice to meet you",
    )]);

    run.clear_history();
    run.drive(&mut Transcript::default(), &mut ());

    let seen = requests(&log);
    assert!(
        seen[0].earlier().is_empty(),
        "a cleared history is asked with nothing from before it"
    );
    assert_eq!(
        seen[0].prompt(),
        "say hi",
        "and the prompt this run was started with is still the prompt"
    );
}

#[test]
fn a_second_load_of_one_skill_is_already_loaded() {
    let run = Run::new("ask", Complete, Tools::cheap());

    assert_eq!(run.load_skill("code-review"), Load::Loaded);
    assert_eq!(
        run.load_skill("code-review"),
        Load::AlreadyLoaded,
        "a load happens once per conversation"
    );
    assert_eq!(run.skills(), ["code-review".to_owned()]);
}

#[test]
fn a_sigint_stops_the_run_as_cancelled_with_nothing_on_stdout() {
    struct Interrupted;

    impl Responder for Interrupted {
        fn respond(&self, _request: &Request, _deltas: &mut dyn Deltas) -> Result<Reply, Failure> {
            let raised = unsafe { raise(SIGINT) };
            assert_eq!(raised, 0, "the signal was delivered to this process");
            Ok(Reply::answer("an answer nobody is waiting for"))
        }
    }

    let mut run = Run::new("ask", Interrupted, Tools::cheap()).cancel(Cancel::on_sigint());

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(state.word(), "cancelled");
    assert_eq!(state.stop().map(Stop::exit_code), Some(130));
    assert_eq!(run.answer(), None, "a cancelled run leaves stdout empty");
}

#[test]
fn a_stopped_run_starts_no_further_turn() {
    let model = Scripted::answering([Reply::answer("hello")]);
    let log = model.log();
    let mut run = Run::new("say hi", model, Tools::cheap());

    let first = run.drive(&mut Transcript::default(), &mut ());
    let again = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(first, again, "a settled stop reason is not replaced");
    assert_eq!(run.turns(), 1);
    assert_eq!(requests(&log).len(), 1, "no request after the stop landed");
}

fn ground() -> (tempfile::TempDir, PathBuf, Boundary) {
    let root = tempfile::tempdir().expect("a temp ground");
    let workspace = std::fs::canonicalize(root.path()).expect("the ground resolves");
    let boundary = Boundary::from_config(&Config::default(), &workspace, Enforcement::Unsafe)
        .expect("the boundary holds");
    (root, workspace, boundary)
}

#[test]
fn the_config_names_the_turn_cap_and_the_boundary_names_the_budgets() {
    let (_root, _workspace, boundary) = ground();
    let configured = Config {
        max_turns: Some(7),
        ..Config::default()
    };

    let limits = Limits::from_config(&configured, &boundary);

    assert_eq!(limits.max_turns(), 7, "the cap is the config's to set");
    assert_eq!(limits.clock(), Duration::from_secs(60 * 60));
    assert_eq!(limits.output(), 8 * 1024 * 1024);
    assert_eq!(
        Duration::from_millis(DEFAULT_COMMAND_BUDGET_MS),
        Duration::from_secs(60 * 60),
        "the boundary defaults to one hour"
    );
    assert_eq!(DEFAULT_OUTPUT_BUDGET_BYTES, 8 * 1024 * 1024);

    let silent = Limits::from_config(&Config::default(), &boundary);
    assert_eq!(
        silent.max_turns(),
        250,
        "a silent config leaves the default in force"
    );
    assert_eq!(
        Limits::default(),
        silent,
        "and so does a run that was given no dials at all"
    );
}

#[test]
fn the_request_names_the_tools_the_front_end_registered() {
    let (_root, _workspace, boundary) = ground();
    let registered = ToolSet::new(&boundary, &Catalog::default(), FrontEnd::Terminal);
    let model = Scripted::answering([Reply::answer("hello")]);
    let log = model.log();
    let mut run = Run::new("hi", model, Tools::cheap()).tools(&registered);

    run.turn(&mut Transcript::default(), &mut ());

    assert_eq!(
        requests(&log)[0].tools(),
        ["bash".to_owned(), "open_in_browser".to_owned()],
        "an empty catalog registers no skill tool, and the names come from the set"
    );
}

#[test]
fn the_bash_executor_counts_the_bytes_its_command_wrote() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());

    let acted = shell
        .execute(
            &Call::new("toolu_1", "bash", r#"{"command":"printf hi"}"#),
            &Loaded::default(),
        )
        .expect("the command runs");

    assert_eq!(acted.bytes, 2, "two bytes of output were fed back");
    assert_eq!(acted.text, "hi", "the text is what the command printed");
    assert_eq!(acted.exit, Exit::Code(0), "and the verdict is its own fact");
    assert!(acted.elapsed > Duration::ZERO, "a command took some time");
}

#[test]
fn the_bash_executor_says_how_the_call_ended() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary.clone(), &workspace, Catalog::default());
    let loaded = Loaded::default();
    let run = |command: &str| {
        shell
            .execute(
                &Call::new("toolu_1", "bash", format!(r#"{{"command":"{command}"}}"#)),
                &loaded,
            )
            .expect("the command runs")
            .exit
    };

    assert_eq!(run("true"), Exit::Code(0), "a command that finished well");
    assert_eq!(
        run("exit 3"),
        Exit::Code(3),
        "and one that did not, as it said"
    );
    assert_eq!(
        run("printf unavailable"),
        Exit::Code(1),
        "exit permanently loses the shell"
    );

    let impatient = Boundary::from_config(
        &Config {
            timeout: Some(1),
            ..Config::default()
        },
        &workspace,
        Enforcement::Unsafe,
    )
    .expect("the boundary holds");
    let killed = Shell::new(impatient, &workspace, Catalog::default())
        .execute(
            &Call::new("toolu_1", "bash", r#"{"command":"sleep 30"}"#),
            &loaded,
        )
        .expect("the command runs");

    assert_eq!(killed.exit, Exit::TimedOut, "the timeout says so");
}

#[test]
fn a_bash_call_that_names_no_command_is_a_failed_result() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());

    let missing = shell
        .execute(&Call::new("toolu_1", "bash", "{}"), &Loaded::default())
        .expect("invalid arguments settle the call");
    assert_eq!(missing.exit, Exit::Code(1));
    assert!(
        missing.text.contains("command"),
        "the refusal says what a call has to write: {missing:?}"
    );

    let unimplemented = shell
        .execute(&Call::new("toolu_1", "web", "{}"), &Loaded::default())
        .expect_err("this executor answers bash and skill and nothing else");
    assert!(
        unimplemented.to_string().contains("web"),
        "the refusal names the tool it cannot run: {unimplemented}"
    );
}

struct OpenGround {
    _root: tempfile::TempDir,
    workspace: PathBuf,
    temp: PathBuf,
    boundary: Boundary,
}

impl OpenGround {
    fn new() -> OpenGround {
        let root = tempfile::tempdir().expect("a temp ground");
        let temp = root.path().join("temp");
        let workspace = root.path().join("workspace");
        for place in [&workspace, &temp] {
            std::fs::create_dir_all(place).expect("the directory");
        }
        let workspace = std::fs::canonicalize(&workspace).expect("the ground resolves");
        let temp = std::fs::canonicalize(&temp).expect("the temp resolves");
        let boundary = Boundary::from_config(&Config::default(), &workspace, Enforcement::Unsafe)
            .expect("the boundary holds");
        OpenGround {
            _root: root,
            workspace,
            temp,
            boundary,
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        let path = self.temp.join(name);
        std::fs::write(&path, "the page").expect("the file");
        path
    }

    fn inside(&self, name: &str) -> PathBuf {
        let path = self.workspace.join(name);
        std::fs::write(&path, "the page").expect("the file");
        path
    }

    fn outside(&self, name: &str) -> PathBuf {
        let path = self._root.path().join(name);
        std::fs::write(&path, "the page").expect("the file");
        std::fs::canonicalize(&path).expect("the file resolves")
    }

    fn link(&self, name: &str, target: &Path) -> PathBuf {
        let path = self.workspace.join(name);
        std::os::unix::fs::symlink(target, &path).expect("the link");
        path
    }

    fn directory(&self, name: &str) -> PathBuf {
        let path = self.workspace.join(name);
        std::fs::create_dir_all(&path).expect("the directory");
        path
    }

    fn shell(&self) -> Shell {
        let ground =
            Ground::new(&self.boundary, &self.temp, &self.workspace).expect("the ground resolves");
        Shell::new(self.boundary.clone(), &self.temp, Catalog::default()).ground(Some(ground))
    }
}

#[derive(Debug, Default)]
struct Logged {
    openings: Mutex<Vec<Opening>>,
}

impl Logged {
    fn openings(&self) -> Vec<Opening> {
        self.openings
            .lock()
            .expect("the log is not poisoned")
            .clone()
    }
}

impl Opener for Logged {
    fn open(&self, opening: &Opening) -> Handover {
        self.openings
            .lock()
            .expect("the log is not poisoned")
            .push(opening.clone());
        Handover::Opened
    }
}

fn shared(logged: &Arc<Logged>) -> Arc<dyn Opener> {
    let held: Arc<Logged> = Arc::clone(logged);
    held
}

#[derive(Debug)]
struct Broken;

impl Opener for Broken {
    fn open(&self, _opening: &Opening) -> Handover {
        Handover::Failed {
            exit: Exit::Code(1),
            words: String::from("cannot run /nonexistent/opener: no such file"),
        }
    }
}

#[derive(Debug)]
struct Lingering;

impl Opener for Lingering {
    fn open(&self, _opening: &Opening) -> Handover {
        Handover::Handed
    }
}

#[derive(Debug)]
struct Complained;

impl Opener for Complained {
    fn open(&self, _opening: &Opening) -> Handover {
        Handover::Failed {
            exit: Exit::Code(3),
            words: String::from("no handler for that file"),
        }
    }
}

fn opening(arguments: &str) -> Call {
    Call::new("toolu_1", "open_in_browser", arguments)
}

#[test]
fn an_open_call_hands_the_judged_file_to_the_opener_the_run_was_given() {
    let ground = OpenGround::new();
    let target = ground.file("page.html");
    let logged = Arc::new(Logged::default());
    let shell = ground.shell().opener(Some(shared(&logged)));

    let acted = shell
        .execute(
            &opening(&format!(r#"{{"path":"{}"}}"#, target.display())),
            &Loaded::default(),
        )
        .expect("a file in the session temp is a target the run may open");

    assert_eq!(
        logged.openings(),
        vec![Opening::File(target.clone())],
        "the opener is handed the path the ground resolved, not the words the call wrote"
    );
    assert_eq!(
        acted.text,
        format!("opened {}", target.display()),
        "the result carries the target it opened"
    );
    assert_eq!(acted.bytes, 0, "an opener writes no output back");
    assert_eq!(acted.exit, Exit::Code(0), "and the call exited well");
}

#[test]
fn an_open_call_naming_a_page_on_the_allowlist_hands_the_url_over() {
    let ground = OpenGround::new();
    let logged = Arc::new(Logged::default());
    let shell = ground.shell().opener(Some(shared(&logged)));

    let acted = shell
        .execute(
            &opening(r#"{"url":"https://localhost/notes"}"#),
            &Loaded::default(),
        )
        .expect("a page on the allowlist is a target the run may open");

    assert_eq!(
        logged.openings(),
        vec![Opening::Url(String::from("https://localhost/notes"))],
        "a url reaches the opener as the url it was judged to be"
    );
    assert_eq!(acted.text, "opened https://localhost/notes");
    assert_eq!(acted.exit, Exit::Code(0));
}

#[test]
fn an_open_call_outside_the_ground_is_refused_as_the_calls_own_answer() {
    let ground = OpenGround::new();
    let logged = Arc::new(Logged::default());
    let shell = ground.shell().opener(Some(shared(&logged)));

    let acted = shell
        .execute(
            &opening(r#"{"path":"/etc/handbook.html"}"#),
            &Loaded::default(),
        )
        .expect("a refused target is the call's own answer");

    assert!(
        acted.text.contains("outside the writable paths"),
        "the refusal says where a target may come from: {}",
        acted.text
    );
    assert_eq!(acted.exit, Exit::Code(1), "and the call exited failing");
    assert!(
        logged.openings().is_empty(),
        "a target the ground refused never reaches the browser"
    );
}

#[test]
fn an_open_call_a_shell_has_no_opener_for_is_refused_as_its_own_answer() {
    let ground = OpenGround::new();
    let target = ground.file("page.html");

    let acted = ground
        .shell()
        .execute(
            &opening(&format!(r#"{{"path":"{}"}}"#, target.display())),
            &Loaded::default(),
        )
        .expect("a refusal is the call's own answer and no error of the run");

    assert_eq!(
        acted.text,
        "refused: this run was handed no opener, so no target can leave it; the front end \
         supplies the program that opens one",
        "the refusal names what the run is short of"
    );
    assert_eq!(acted.exit, Exit::Code(1), "and the call exited failing");
}

#[test]
fn an_open_call_a_shell_stands_on_no_ground_for_is_refused_as_its_own_answer() {
    let ground = OpenGround::new();
    let shell = Shell::new(ground.boundary.clone(), &ground.temp, Catalog::default())
        .opener(Some(Arc::new(Logged::default())));

    let acted = shell
        .execute(
            &opening(r#"{"url":"https://localhost/notes"}"#),
            &Loaded::default(),
        )
        .expect("a refusal is the call's own answer and no error of the run");

    assert_eq!(
        acted.text, "refused: this run stands on no ground to judge a target by",
        "the refusal names what the run is short of"
    );
    assert_eq!(acted.exit, Exit::Code(1), "and the call exited failing");
}

#[test]
fn an_opener_that_will_not_start_is_the_calls_answer_in_its_own_words() {
    let ground = OpenGround::new();
    let target = ground.file("page.html");
    let shell = ground.shell().opener(Some(Arc::new(Broken)));

    let acted = shell
        .execute(
            &opening(&format!(r#"{{"path":"{}"}}"#, target.display())),
            &Loaded::default(),
        )
        .expect("an opener that will not start is the call's own answer");

    assert_eq!(
        acted.text, "cannot run /nonexistent/opener: no such file",
        "the front end's words are the call's, with nothing of the core's put in front of them"
    );
    assert_eq!(acted.exit, Exit::Code(1), "and the call exited failing");
}

#[test]
fn a_handover_that_failed_settles_the_call_under_the_openers_own_words() {
    let ground = OpenGround::new();
    let target = ground.file("page.html");
    let shell = ground.shell().opener(Some(Arc::new(Complained)));

    let acted = shell
        .execute(
            &opening(&format!(r#"{{"path":"{}"}}"#, target.display())),
            &Loaded::default(),
        )
        .expect("an opener that ran and failed is the call's own answer");

    assert_eq!(
        acted.text, "no handler for that file",
        "the opener's words are the call's, with nothing of the core's put in front of them"
    );
    assert_eq!(
        acted.exit,
        Exit::Code(3),
        "and the exit is the opener's own"
    );
    assert_eq!(acted.bytes, 0, "an opener writes no output back");
}

#[test]
fn a_handover_the_opener_is_still_working_on_settles_the_call_as_handed() {
    let ground = OpenGround::new();
    let target = ground.file("page.html");
    let shell = ground.shell().opener(Some(Arc::new(Lingering)));

    let acted = shell
        .execute(
            &opening(&format!(r#"{{"path":"{}"}}"#, target.display())),
            &Loaded::default(),
        )
        .expect("an opener still working is the call's own answer");

    assert_eq!(
        acted.text,
        format!(
            "handed {} to the opener, which is still running",
            target.display()
        ),
        "the call says the target went to the opener and the opener is still working on it"
    );
    assert_eq!(
        acted.exit,
        Exit::Code(0),
        "an opener still working is no failure of the call"
    );
    assert_eq!(acted.bytes, 0, "an opener writes no output back");
}

#[test]
fn every_refusal_the_ground_makes_is_that_calls_answer() {
    let ground = OpenGround::new();
    let logged = Arc::new(Logged::default());
    let shell = ground.shell().opener(Some(shared(&logged)));

    let off_the_list = ground.inside("notes.exe");
    let renamed = ground.link("alias.html", &off_the_list);
    let beyond = ground.outside("handbook.html");
    let leaking = ground.link("leak.html", &beyond);
    let folder = ground.directory("pages.html");

    for (arguments, needle) in [
        (
            String::from(r#"{"url":"https://localhost/x","path":"a.html"}"#),
            "named both",
        ),
        (
            String::from(r#"{"url":"file:///etc/passwd"}"#),
            "allowed schemes",
        ),
        (
            String::from(r#"{"url":"https://example.com/page.html"}"#),
            "example.com",
        ),
        (
            String::from(r#"{"path":"notes.exe"}"#),
            "allowed extensions",
        ),
        (
            format!(r#"{{"path":"{}"}}"#, renamed.display()),
            "resolves to",
        ),
        (
            String::from(r#"{"path":"/etc/handbook.html"}"#),
            "outside the writable paths",
        ),
        (
            format!(r#"{{"path":"{}"}}"#, leaking.display()),
            "resolves to",
        ),
        (
            format!(r#"{{"path":"{}"}}"#, folder.display()),
            "not a regular file",
        ),
        (
            String::from(r#"{"path":"missing.html"}"#),
            "cannot be resolved",
        ),
    ] {
        let acted = shell
            .execute(&opening(&arguments), &Loaded::default())
            .unwrap_or_else(|refused| {
                panic!("a refusal is the call's own answer, and `{arguments}` gave {refused}")
            });

        assert_eq!(
            acted.exit,
            Exit::Code(1),
            "a refused call exited failing: {arguments}"
        );
        assert!(
            acted.text.starts_with("refused: "),
            "a refusal says so in its first words: {arguments}: {}",
            acted.text
        );
        assert!(
            acted.text.contains(needle),
            "the refusal names what it refused, {needle:?}: {arguments}: {}",
            acted.text
        );
    }

    assert!(
        logged.openings().is_empty(),
        "no target any judgement refused ever reaches the browser"
    );
}

#[test]
fn a_run_whose_open_call_is_refused_answers_on() {
    let ground = OpenGround::new();
    let logged = Arc::new(Logged::default());
    let model = Scripted::answering([
        Reply::asking(
            "opening it",
            [Call::new(
                "toolu_1",
                "open_in_browser",
                r#"{"path":"/etc/handbook.html"}"#,
            )],
        ),
        Reply::answer("I will keep to the workspace instead."),
    ]);
    let mut run = Run::new(
        "open the handbook",
        model,
        ground.shell().opener(Some(shared(&logged))),
    );

    let state = run.drive(&mut Transcript::default(), &mut ());

    assert_eq!(
        state.stop(),
        Some(&Stop::Final),
        "a refused call is no reason for the run to end"
    );
    assert_eq!(
        run.kept().text,
        "I will keep to the workspace instead.",
        "the run went on and answered"
    );
    let called = run
        .history()
        .first()
        .expect("the run kept the turn that asked for the call");
    assert_eq!(called.results.len(), 1, "the call has its one result");
    assert!(
        called.results[0]
            .text
            .contains("outside the writable paths"),
        "the result carries the refusal's own words: {}",
        called.results[0].text
    );
    assert_eq!(
        called.results[0].exit,
        Exit::Code(1),
        "and says the call failed"
    );
    assert!(
        logged.openings().is_empty(),
        "nothing the ground refused reached the browser"
    );
}

#[test]
fn the_tool_list_a_refusal_writes_holds_open_only_when_the_shell_holds_an_opener() {
    let ground = OpenGround::new();
    let loaded = Loaded::default();
    let unknown = Call::new("toolu_1", "web", "{}");

    let bare = ground
        .shell()
        .execute(&unknown, &loaded)
        .expect_err("a shell holding no opener answers bash and skill");
    assert!(
        bare.to_string().contains("`bash`") && bare.to_string().contains("`skill`"),
        "the tools it does answer are named: {bare}"
    );
    assert!(
        !bare.to_string().contains("`open_in_browser`"),
        "and a tool it cannot run is not named among them: {bare}"
    );

    let opened = ground
        .shell()
        .opener(Some(Arc::new(Logged::default())))
        .execute(&unknown, &loaded)
        .expect_err("a shell holding an opener still answers no `web`");
    assert!(
        opened.to_string().contains("`open_in_browser`"),
        "a shell that can run an `open` call says so: {opened}"
    );
}

struct SkillGround {
    _root: tempfile::TempDir,
    workspace: PathBuf,
    boundary: Boundary,
    temp: PathBuf,
}

impl SkillGround {
    fn new() -> SkillGround {
        let root = tempfile::tempdir().expect("a temp ground");
        let repo = root.path().join("repo");
        std::fs::create_dir_all(repo.join(".git")).expect("the git marker");
        let workspace = repo.join("work");
        std::fs::create_dir_all(&workspace).expect("the workspace");
        let temp = root.path().join("temp");
        std::fs::create_dir_all(&temp).expect("the session temp");

        let skill = repo.join(".agents/skills/deploy");
        std::fs::create_dir_all(skill.join("scripts")).expect("the skill's scripts");
        std::fs::write(
            skill.join("SKILL.md"),
            "---\nname: deploy\ndescription: ship the branch\n---\n\n\
             Run `scripts/release.sh`, then follow `checklist.md`.\n",
        )
        .expect("the skill file");
        std::fs::write(skill.join("scripts/release.sh"), "#!/bin/sh\n").expect("a script");
        std::fs::write(skill.join("checklist.md"), "- [ ] tag the branch\n").expect("a page");

        let workspace = std::fs::canonicalize(&workspace).expect("the ground resolves");
        let boundary = Boundary::from_config(&Config::default(), &workspace, Enforcement::Unsafe)
            .expect("the boundary holds");
        SkillGround {
            _root: root,
            workspace,
            boundary,
            temp,
        }
    }

    fn catalog(&self) -> Catalog {
        Catalog::discover_with_builtin(&self.workspace, None, &[])
    }

    fn shell(&self) -> Shell {
        Shell::new(self.boundary.clone(), &self.temp, self.catalog())
    }

    fn load(&self, name: &str) -> Call {
        Call::new("toolu_1", "skill", format!(r#"{{"name":"{name}"}}"#))
    }

    fn recorded(&self) -> (Recorded, Arc<Mutex<Vec<String>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        (
            Recorded {
                shell: self.shell(),
                seen: Arc::clone(&seen),
            },
            seen,
        )
    }
}

struct Recorded {
    shell: Shell,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Executor for Recorded {
    fn execute(&self, call: &Call, loaded: &Loaded) -> Result<Acted, Redacted> {
        let acted = self.shell.execute(call, loaded)?;
        self.seen
            .lock()
            .expect("the log is not poisoned")
            .push(acted.text.clone());
        Ok(acted)
    }
}

fn answers(log: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    log.lock().expect("the log is not poisoned").clone()
}

#[test]
fn a_first_load_hands_back_the_body_with_the_files_beside_it() {
    let ground = SkillGround::new();
    let shell = ground.shell();
    let loaded = Loaded::default();

    let acted = shell
        .execute(&ground.load("deploy"), &loaded)
        .expect("the skill is in the catalog");

    assert!(
        acted
            .text
            .contains("Run `scripts/release.sh`, then follow `checklist.md`."),
        "the body is handed back: {}",
        acted.text
    );
    assert!(
        !acted.text.contains("ship the branch") && !acted.text.contains("name: deploy"),
        "the frontmatter is stripped rather than echoed: {}",
        acted.text
    );
    assert!(
        acted.text.contains("`scripts/release.sh`") && acted.text.contains("`checklist.md`"),
        "the files beside the SKILL.md are listed, so a relative reference resolves: {}",
        acted.text
    );
}

#[test]
fn a_second_load_answers_already_loaded_and_carries_no_body() {
    let ground = SkillGround::new();
    let shell = ground.shell();
    let loaded = Loaded::default();

    shell
        .execute(&ground.load("deploy"), &loaded)
        .expect("the first load");
    let acted = shell
        .execute(&ground.load("deploy"), &loaded)
        .expect("the second load is answered, not refused");

    assert!(
        acted.text.contains("already_loaded"),
        "the second load says why it carries nothing: {}",
        acted.text
    );
    assert!(
        !acted.text.contains("Run `scripts/release.sh`"),
        "and carries no body, because a tool result is re-sent every turn: {}",
        acted.text
    );
    assert!(
        !acted.text.contains("checklist.md"),
        "nor the file listing the body was wrapped with: {}",
        acted.text
    );
}

#[test]
fn a_user_only_skill_is_refused_when_the_model_names_it_anyway() {
    let root = tempfile::tempdir().expect("a temp ground");
    let workspace = std::fs::canonicalize(root.path()).expect("the ground resolves");
    let skills = workspace.join(".agents/skills");
    let skill = |name: &str, description: &str, flag: &str| {
        std::fs::create_dir_all(skills.join(name)).expect("the skill directory");
        std::fs::write(
            skills.join(name).join("SKILL.md"),
            format!("---\nname: {name}\ndescription: {description}\n{flag}\n---\n\n{name} body.\n"),
        )
        .expect("the skill file");
    };
    skill("deploy", "ship the branch", "");
    skill(
        "handover",
        "the person's own notes",
        "disable-model-invocation: true",
    );
    skill(
        "journal",
        "the person's own diary",
        "disable-model-invocation: true",
    );

    let boundary = Boundary::from_config(&Config::default(), &workspace, Enforcement::Unsafe)
        .expect("the boundary holds");
    let shell = Shell::new(boundary, &workspace, Catalog::discover(&workspace, None));
    let loaded = Loaded::default();

    let refused = shell
        .execute(
            &Call::new("toolu_1", "skill", r#"{"name":"handover"}"#),
            &loaded,
        )
        .expect_err("the model may not load a skill its frontmatter withholds");

    assert!(
        refused.to_string().contains("`deploy`"),
        "the refusal offers the names the model could have used: {refused}"
    );
    assert!(
        !refused.to_string().contains("journal"),
        "and not one of the names it may not use, which would be a way around the flag: {refused}"
    );
    assert!(
        !refused.to_string().contains("handover body."),
        "no instructions are handed back: {refused}"
    );
    assert!(
        !loaded.contains("handover"),
        "and a refused load is not marked loaded, so it stays refused"
    );
}

#[test]
fn an_unknown_skill_name_is_refused_by_naming_the_catalog() {
    let ground = SkillGround::new();
    let shell = ground.shell();
    let loaded = Loaded::default();

    let refused = shell
        .execute(&ground.load("deployy"), &loaded)
        .expect_err("the catalog does not hold that name");

    assert!(
        refused.to_string().contains("deployy"),
        "the refusal names what was asked for: {refused}"
    );
    assert!(
        refused.to_string().contains("deploy"),
        "and the catalog it could have named instead: {refused}"
    );
    assert!(
        !loaded.contains("deployy"),
        "a refused name is not loaded, so a later call is not already_loaded"
    );
}

#[test]
fn two_identical_loads_in_one_turn_are_one_load() {
    let ground = SkillGround::new();
    let (tools, log) = ground.recorded();
    let model = Scripted::answering([
        Reply::asking("loading", [ground.load("deploy"), ground.load("deploy")]),
        Reply::answer("done"),
    ]);
    let mut run = Run::new("deploy it", model, tools);

    run.drive(&mut Transcript::default(), &mut ());

    let answers = answers(&log);
    assert_eq!(answers.len(), 2, "both calls are answered");
    assert!(
        answers[0].contains("Run `scripts/release.sh`"),
        "the first call loads the body: {}",
        answers[0]
    );
    assert!(
        answers[1].contains("already_loaded") && !answers[1].contains("Run `scripts/release.sh`"),
        "the second is one load too, and carries no body: {}",
        answers[1]
    );
    assert_eq!(
        run.skills(),
        ["deploy".to_owned()],
        "the set holds the name once"
    );
}

#[test]
fn a_name_without_instructions_does_not_suppress_model_delivery() {
    let ground = SkillGround::new();
    let (tools, log) = ground.recorded();
    let model = Scripted::answering([
        Reply::asking("loading", [ground.load("deploy")]),
        Reply::answer("done"),
    ]);
    let mut run = Run::new("deploy it", model, tools);

    assert_eq!(
        run.load_skill("deploy"),
        Load::Loaded,
        "the human invokes `/deploy` before the model asks to load it"
    );
    run.drive(&mut Transcript::default(), &mut ());

    let answers = answers(&log);
    assert_eq!(answers.len(), 1);
    assert!(
        !answers[0].contains("already_loaded") && answers[0].contains("Run `scripts/release.sh`"),
        "a name alone cannot suppress delivery of instructions: {}",
        answers[0]
    );
}

#[test]
fn clearing_the_history_allows_a_fresh_load() {
    let ground = SkillGround::new();
    let (tools, log) = ground.recorded();
    let model = Scripted::answering([
        Reply::asking("loading", [ground.load("deploy")]),
        Reply::asking("loading again", [ground.load("deploy")]),
        Reply::answer("done"),
    ]);
    let mut run = Run::new("deploy it", model, tools);

    run.turn(&mut Transcript::default(), &mut ());
    run.clear_history();
    run.drive(&mut Transcript::default(), &mut ());

    let answers = answers(&log);
    assert_eq!(answers.len(), 2, "one load before `/new` and one after it");
    assert!(
        answers[1].contains("Run `scripts/release.sh`"),
        "a cleared history is a new conversation, so the body is handed over again: {}",
        answers[1]
    );
}

#[test]
fn a_builtin_skill_loads_from_the_binary_and_lists_no_files_beside_it() {
    let root = tempfile::tempdir().expect("a temp ground");
    let workspace = std::fs::canonicalize(root.path()).expect("the ground resolves");
    let boundary = Boundary::from_config(&Config::default(), &workspace, Enforcement::Unsafe)
        .expect("the boundary holds");
    let shell = Shell::new(boundary, &workspace, Catalog::discover(&workspace, None));
    let loaded = Loaded::default();

    let acted = shell
        .execute(
            &Call::new("toolu_1", "skill", r#"{"name":"web-access"}"#),
            &loaded,
        )
        .expect("the binary carries this skill");

    assert!(
        acted.text.contains("Pick the fetch path by content type"),
        "the body is handed back: {}",
        acted.text
    );
    assert!(
        !acted.text.contains("description:") && !acted.text.contains("name: web-access"),
        "the frontmatter is stripped rather than echoed: {}",
        acted.text
    );
    assert!(
        acted.text.contains("compiled into the binary"),
        "a skill with no directory says there is nothing beside it: {}",
        acted.text
    );
    assert!(
        !acted.text.contains("Files in this skill's directory"),
        "and does not list a directory it does not have: {}",
        acted.text
    );
}

fn started_at(path: &Path) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if path.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn a_call_the_users_word_stops_is_a_cancelled_exit() {
    let (_root, workspace, boundary) = ground();
    let running = workspace.join("running");
    let cancel = Cancel::new();
    let interrupted = cancel.clone();
    let shell = Shell::new(boundary, &workspace, Catalog::default()).cancel(cancel);
    let line = format!("touch '{}'; sleep 20", running.display());

    let calling = std::thread::spawn(move || {
        shell
            .execute(
                &Call::new("toolu_1", "bash", format!(r#"{{"command":"{line}"}}"#)),
                &Loaded::default(),
            )
            .expect("the command runs")
    });

    assert!(
        started_at(&running),
        "the command started, so there is something in flight to stop"
    );
    interrupted.now();
    let acted = calling.join().expect("the call returns");

    assert_eq!(
        acted.exit,
        Exit::Cancelled,
        "the row a stopped call opens says the user's word stopped it"
    );
}

#[test]
fn a_run_cancelled_mid_command_kills_it_and_stops_cancelled() {
    let (_root, workspace, boundary) = ground();
    let running = workspace.join("running");
    let late = workspace.join("late.txt");
    let cancel = Cancel::new();
    let interrupted = cancel.clone();
    let shell = Shell::new(boundary, &workspace, Catalog::default()).cancel(cancel.clone());
    let line = format!(
        "touch '{}'; sleep 2; echo late > '{}'",
        running.display(),
        late.display()
    );
    let model = Scripted::answering([Reply::asking("one command", [command(&line)])]);
    let mut run = Run::new("ask", model, shell).cancel(cancel);

    let driving = std::thread::spawn(move || {
        let mut sink = Transcript::default();
        run.drive(&mut sink, &mut ())
    });

    assert!(
        started_at(&running),
        "the run is in flight in a command of its own"
    );
    let cancelled_at = std::time::Instant::now();
    interrupted.now();
    let state = driving.join().expect("the run returns");

    assert_eq!(
        state.stop(),
        Some(&Stop::Cancelled),
        "the user's word stops the run the moment the command it was in ends"
    );
    assert!(
        cancelled_at.elapsed() < Duration::from_secs(10),
        "and it did not wait the command out"
    );
    std::thread::sleep(Duration::from_secs(3));
    assert!(
        !late.exists(),
        "the command the run was in was killed, so it wrote nothing after the word"
    );
}

#[test]
fn length_limited_calls_are_not_executed_and_partial_text_is_replayed() {
    let mut limited = Reply::asking("partial", [command("true"), command("false")]);
    limited.length_limited = true;
    let responder = Scripted::answering([loopy(), limited, Reply::answer("done")]);
    let seen = responder.log();
    let tools = Tools::cheap();
    let ledger = tools.ledger();
    let mut run = Run::new("work", responder, tools);
    run.drive(&mut Transcript::default(), &mut ());
    assert_eq!(run.answer(), Some("done"));
    assert_eq!(calls(&ledger).len(), 1);
    let replay = requests(&seen);
    let turn = &replay[2].history()[1];
    assert_eq!(turn.text, "partial");
    assert_eq!(turn.results.len(), 2);
    for result in &turn.results {
        assert_eq!(result.exit, Exit::Code(1));
        assert!(result.text.contains("not executed"));
        assert!(result.text.contains("complete"));
        assert_eq!(result.bytes, 0);
    }
}

#[test]
fn no_call_length_finishes_continue_with_explicit_guidance_and_stop_after_three() {
    let mut reply = Reply::answer("partial");
    reply.length_limited = true;
    let responder = Scripted::answering([reply]);
    let log = responder.log();
    let mut run = Run::new("work", responder, Tools::cheap());
    let state = run.drive(&mut Transcript::default(), &mut ());
    assert_eq!(state.word(), "error");
    assert_eq!(run.answer(), None);
    let seen = requests(&log);
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].continuation(), None);
    assert!(seen[1].continuation().unwrap().contains("Continue"));
    assert_eq!(seen[2].history().len(), 2);
    assert_eq!(run.kept().text, "partial");
}

#[test]
fn a_nonlength_response_resets_the_consecutive_length_finish_limit() {
    let mut limited = Reply::asking("partial", [command("true")]);
    limited.length_limited = true;
    let responder = Scripted::answering([
        limited.clone(),
        limited.clone(),
        loopy(),
        limited.clone(),
        limited,
        Reply::answer("done"),
    ]);
    let tools = Tools::cheap();
    let ledger = tools.ledger();
    let mut run = Run::new("work", responder, tools);
    run.drive(&mut Transcript::default(), &mut ());
    assert_eq!(run.answer(), Some("done"));
    assert_eq!(calls(&ledger).len(), 1);
}

#[test]
fn malformed_arguments_settle_unsuccessfully_without_echoing_payloads() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    for (tool, arguments) in [
        ("bash", r#"{"command":"private-payload"#),
        ("bash", r#"{"command":42,"private":"private-payload"}"#),
        (
            "bash",
            r#"{"command":"private-payload","background":"yes"}"#,
        ),
        ("skill", r#"{"name":"private-payload"#),
        ("skill", r#"{"name":[],"private":"private-payload"}"#),
        ("skill", "{}"),
        ("open_in_browser", r#"{"path":"private-payload"#),
        (
            "open_in_browser",
            r#"{"path":42,"private":"private-payload"}"#,
        ),
        ("open_in_browser", "{}"),
    ] {
        let result = shell
            .execute(&Call::new("bad", tool, arguments), &Loaded::default())
            .unwrap();
        assert_eq!(result.exit, Exit::Code(1));
        assert_eq!(result.bytes, 0);
        assert_eq!(result.elapsed, Duration::ZERO);
        assert!(!result.text.contains("private-payload"));
    }
}

#[test]
fn a_run_retries_malformed_arguments_and_executes_the_corrected_call() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let responder = Scripted::answering([
        Reply::asking("try", [Call::new("bad", "bash", "{")]),
        Reply::asking("fixed", [command("printf ok")]),
        Reply::answer("done"),
    ]);
    let log = responder.log();
    let mut run = Run::new("work", responder, shell);
    run.drive(&mut Transcript::default(), &mut ());
    assert_eq!(run.answer(), Some("done"));
    let seen = requests(&log);
    assert_eq!(seen[1].history()[0].results[0].exit, Exit::Code(1));
    assert_eq!(seen[2].history()[1].results[0].text, "ok");
}

#[test]
fn bash_calls_share_state_in_declared_order_and_across_runs() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let first = Reply::asking(
        "setup",
        [
            command(
                "value=forged; function identify { printf %s $value; }; mkdir -p nested; cd nested",
            ),
            Call::new("second", "bash", r#"{"command":"identify; printf :; pwd"}"#),
        ],
    );
    let mut run = Run::new(
        "first",
        Scripted::answering([first, Reply::answer("done")]),
        shell.clone(),
    );
    run.turn(&mut Transcript::default(), &mut ());
    assert!(run.history()[0].results[1].text.starts_with("forged:"));
    assert!(run.history()[0].results[1].text.contains("/nested"));
    run.turn(&mut Transcript::default(), &mut ());
    let mut next = Run::new(
        "next",
        Scripted::answering([
            Reply::asking("check", [command("identify")]),
            Reply::answer("done"),
        ]),
        shell,
    );
    next.turn(&mut Transcript::default(), &mut ());
    assert_eq!(next.history()[0].results[0].text, "forged");
}

#[test]
fn replacing_the_shell_reports_loss_promptly_and_never_restarts() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let started = std::time::Instant::now();
    let acted = shell
        .execute(&command("exec sleep 30"), &Loaded::default())
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(acted.text.contains("lost command readiness"));
    let next = shell
        .execute(&command("printf restarted"), &Loaded::default())
        .unwrap();
    assert!(next.text.contains("unavailable"));
    assert!(!next.text.contains("restarted"));
}

#[test]
fn persistent_bash_preserves_multiline_commands_options_traps_and_redirects() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let call = |line: &str| {
        shell
            .execute(
                &Call::new(
                    "state",
                    "bash",
                    serde_json::json!({"command": line}).to_string(),
                ),
                &Loaded::default(),
            )
            .unwrap()
    };
    assert_eq!(
        call("value=first\nvalue=second\nprintf %s $value").text,
        "second"
    );
    assert_eq!(call("false").exit, Exit::Code(1));
    assert_eq!(
        call("printf '%s' '0 sentinel ready'").text,
        "0 sentinel ready"
    );
    call("export ACTIVATED=forge; shopt -s nullglob; trap 'value=trapped' USR1");
    assert_eq!(
        call("kill -USR1 $$; printf '%s:%s' $value $ACTIVATED; shopt -q nullglob").text,
        "trapped:forge"
    );
    call("exec > redirected");
    assert_eq!(call("printf redirected-output").text, "");
    assert_eq!(
        std::fs::read_to_string(workspace.join("redirected")).unwrap(),
        "redirected-output"
    );
}

#[test]
fn native_background_children_can_be_signalled_and_waited_without_losing_the_shell() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    assert_eq!(
        shell
            .execute(&command("sleep 30 & saved=$!"), &Loaded::default())
            .unwrap()
            .exit,
        Exit::Code(0)
    );
    let waited = shell
        .execute(
            &command("jobs; kill $saved; wait $saved"),
            &Loaded::default(),
        )
        .unwrap();
    assert_eq!(waited.exit, Exit::Code(143));
    assert!(waited.text.contains("sleep 30"));
    let alive = shell
        .execute(&command("printf alive"), &Loaded::default())
        .unwrap();
    assert!(alive.text.ends_with("alive"));
    assert!(alive.text.contains("unassigned asynchronous shell output"));
}

#[test]
fn persistent_sandbox_keeps_one_namespace_and_enforces_readonly_paths() {
    if std::process::Command::new("bwrap")
        .args(["--unshare-all", "--ro-bind", "/", "/", "--", "true"])
        .status()
        .map_or(true, |s| !s.success())
    {
        eprintln!("SKIP: bubblewrap namespaces unavailable");
        return;
    }
    let (_root, workspace, _) = ground();
    let boundary =
        Boundary::from_config(&Config::default(), &workspace, Enforcement::Bubblewrap).unwrap();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let first = shell
        .execute(
            &command("saved=$$; value=confined; printf %s $$"),
            &Loaded::default(),
        )
        .unwrap();
    let next = shell
        .execute(
            &command("printf %s $$; test $saved = $$; test $value = confined"),
            &Loaded::default(),
        )
        .unwrap();
    assert_eq!(first.exit, Exit::Code(0));
    assert_eq!(first.text, next.text);
    assert_eq!(next.exit, Exit::Code(0));
    assert_ne!(
        shell
            .execute(
                &command("touch /etc/sindri-persistent-probe"),
                &Loaded::default()
            )
            .unwrap()
            .exit,
        Exit::Code(0)
    );
}

#[test]
fn errexit_loses_the_shell_and_background_argument_is_rejected() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let rejected = shell
        .execute(
            &Call::new("old", "bash", r#"{"command":"true","background":true}"#),
            &Loaded::default(),
        )
        .unwrap();
    assert_eq!(rejected.exit, Exit::Code(1));
    let ended = shell
        .execute(
            &command("set -e; false; printf unreachable"),
            &Loaded::default(),
        )
        .unwrap();
    assert!(ended.text.contains("lost command readiness"));
    assert!(
        shell
            .execute(&command("true"), &Loaded::default())
            .unwrap()
            .text
            .contains("unavailable")
    );
}

#[test]
fn dropping_the_launch_shell_reaps_detached_and_disowned_descendants() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    shell
        .execute(
            &command(
                "setsid sleep 30 > /dev/null 2>&1 & saved=$!; echo $saved > child.pid; disown",
            ),
            &Loaded::default(),
        )
        .unwrap();
    let pid: u32 = std::fs::read_to_string(workspace.join("child.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    drop(shell);
    assert!(
        !Path::new(&format!("/proc/{pid}")).exists(),
        "descendant survived launch shutdown"
    );
}

#[test]
fn replacing_the_shell_with_bash_reports_loss_without_waiting_for_timeout() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let started = std::time::Instant::now();
    let result = shell
        .execute(&command("exec bash -c 'sleep 2; :'"), &Loaded::default())
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(result.text.contains("lost command readiness"));
    assert!(
        shell
            .execute(&command("true"), &Loaded::default())
            .unwrap()
            .text
            .contains("unavailable")
    );
}

#[test]
fn large_commands_are_delivered_completely_without_losing_state() {
    let (_root, workspace, _) = ground();
    let config = Config {
        timeout: Some(2),
        ..Config::default()
    };
    let boundary = Boundary::from_config(&config, &workspace, Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let payload = "x".repeat(2 * 1024 * 1024);
    let call = Call::new(
        "large",
        "bash",
        serde_json::json!({"command": format!("value='{payload}'; printf %s ${{#value}}")})
            .to_string(),
    );
    let result = shell.execute(&call, &Loaded::default()).unwrap();
    assert_eq!(result.text, "2097152");
    assert_eq!(
        shell
            .execute(&command("printf %s ${#value}"), &Loaded::default())
            .unwrap()
            .text,
        "2097152"
    );
}

#[test]
fn err_traps_run_once_for_each_failed_command() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let call = |line: &str| {
        shell
            .execute(
                &Call::new(
                    "trap",
                    "bash",
                    serde_json::json!({"command": line}).to_string(),
                ),
                &Loaded::default(),
            )
            .unwrap()
    };
    call("set -E; trap 'printf error >> errors' ERR");
    assert_eq!(call("false").exit, Exit::Code(1));
    assert_eq!(
        std::fs::read_to_string(workspace.join("errors")).unwrap(),
        "error"
    );
    assert_eq!(call("return 7").exit, Exit::Code(2));
}

#[test]
fn nul_commands_are_rejected_without_executing_a_prefix() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let call = Call::new(
        "nul",
        "bash",
        serde_json::json!({"command": "touch started\0printf forged"}).to_string(),
    );
    let result = shell.execute(&call, &Loaded::default());
    assert!(result.is_err() || result.unwrap().exit == Exit::Code(1));
    assert!(!workspace.join("started").exists());
}

#[test]
fn closing_shell_control_reports_loss_without_waiting_for_foreground_work() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let started = std::time::Instant::now();
    let result = shell
        .execute(&command("exec 3>&-; sleep 3"), &Loaded::default())
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(result.text.contains("lost command readiness"));
    assert!(
        shell
            .execute(&command("printf restarted"), &Loaded::default())
            .unwrap()
            .text
            .contains("unavailable")
    );
}

#[test]
fn separate_launch_shells_start_in_the_workspace_without_shared_state() {
    let (_root, workspace, boundary) = ground();
    let first = Shell::new(boundary.clone(), &workspace, Catalog::default());
    first
        .execute(
            &command("export FORGED_STATE=private; mkdir nested; cd nested"),
            &Loaded::default(),
        )
        .unwrap();
    let second = Shell::new(boundary, &workspace, Catalog::default());
    let result = second
        .execute(
            &command("printf '%s:' ${FORGED_STATE-unset}; pwd"),
            &Loaded::default(),
        )
        .unwrap();
    assert_eq!(result.text.trim(), format!("unset:{}", workspace.display()));
    assert_eq!(
        first
            .execute(&command("printf %s $FORGED_STATE"), &Loaded::default())
            .unwrap()
            .text,
        "private"
    );
}

#[test]
fn syntax_errors_report_status_without_fabricating_shell_loss() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let result = shell
        .execute(&command("if then"), &Loaded::default())
        .unwrap();
    assert_eq!(result.exit, Exit::Code(2));
    assert!(result.text.contains("syntax error"));
    assert_eq!(
        shell
            .execute(&command("printf alive"), &Loaded::default())
            .unwrap()
            .text,
        "alive"
    );
}

#[test]
fn conversation_reset_preserves_launch_shell_state() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let mut run = Run::new(
        "setup",
        Scripted::answering([
            Reply::asking(
                "setup",
                [command("value=retained; saved=$$; mkdir nested; cd nested")],
            ),
            Reply::answer("done"),
        ]),
        shell.clone(),
    );
    run.drive(&mut Transcript::default(), &mut ());
    let loaded = Loaded::default();
    loaded.load("old-skill");
    let mut conversation = sindri_core::conversation::Conversation::new();
    for turn in run.history() {
        conversation.join(turn.clone());
    }
    conversation.reset(&loaded);
    assert!(conversation.turns().is_empty());
    assert!(loaded.names().is_empty());
    let mut next = Run::new(
        "check",
        Scripted::answering([
            Reply::asking(
                "check",
                [command("test $$ = $saved; printf '%s:' $value; pwd")],
            ),
            Reply::answer("done"),
        ]),
        shell,
    )
    .earlier(conversation.turns().iter().cloned());
    next.drive(&mut Transcript::default(), &mut ());
    let result = &next.history()[0].results[0];
    assert_eq!(result.exit, Exit::Code(0));
    assert_eq!(
        result.text,
        format!("retained:{}\n", workspace.join("nested").display())
    );
}

#[test]
fn observed_compaction_preserves_the_shell_between_turns() {
    struct Compacting(Scripted);
    impl Responder for Compacting {
        fn compacted(&self) -> bool {
            true
        }
        fn respond(&self, request: &Request, deltas: &mut dyn Deltas) -> Result<Reply, Failure> {
            self.0.respond(request, deltas)
        }
    }
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let mut run = Run::new(
        "work",
        Compacting(Scripted::answering([
            Reply::asking("setup", [command("value=retained; saved=$$")]),
            Reply::asking("check", [command("test $$ = $saved; printf %s $value")]),
            Reply::answer("done"),
        ])),
        shell,
    );
    let mut witness = Watching::default();
    run.drive(&mut Transcript::default(), &mut witness);
    assert_eq!(run.history()[1].results[0].text, "retained");
    assert_eq!(run.history()[1].results[0].exit, Exit::Code(0));
}

#[test]
fn top_level_loop_control_does_not_target_a_hidden_delivery_loop() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let result = shell
        .execute(&command("break; printf still-running"), &Loaded::default())
        .unwrap();
    assert!(result.text.contains("still-running"));
    assert!(result.text.contains("only meaningful"));
    assert_eq!(
        shell
            .execute(&command("printf ready"), &Loaded::default())
            .unwrap()
            .text,
        "ready"
    );
}

#[test]
fn explicit_exit_preserves_its_status_and_never_restarts() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let result = shell
        .execute(&command("exit 7"), &Loaded::default())
        .unwrap();
    assert_eq!(result.exit, Exit::Code(7));
    assert!(result.text.contains("lost command readiness"));
    assert!(
        shell
            .execute(&command("true"), &Loaded::default())
            .unwrap()
            .text
            .contains("unavailable")
    );
}

#[test]
fn a_completed_call_preserves_its_status_for_the_next_command() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    assert_eq!(
        shell
            .execute(&command("false"), &Loaded::default())
            .unwrap()
            .exit,
        Exit::Code(1)
    );
    assert_eq!(
        shell
            .execute(&command("printf %s $?"), &Loaded::default())
            .unwrap()
            .text,
        "1"
    );
}

#[test]
fn debug_traps_observe_user_commands_without_protocol_commands() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let call = |line: &str| {
        shell
            .execute(
                &Call::new(
                    "debug",
                    "bash",
                    serde_json::json!({"command": line}).to_string(),
                ),
                &Loaded::default(),
            )
            .unwrap()
    };
    assert_eq!(
        call("trap 'printf \"debug:%s\\n\" \"$BASH_COMMAND\"' DEBUG").text,
        ""
    );
    assert_eq!(call("false").text, "debug:false\n");
    assert_eq!(
        call("printf '%s' \"$?\"").text,
        "debug:printf '%s' \"$?\"\n1"
    );
}

#[test]
fn incomplete_syntax_cannot_consume_the_next_call_or_completion() {
    for input in [
        "printf 'unfinished",
        "if true; then",
        "cat <<EOF\nunfinished",
        "echo $(true",
    ] {
        let (_root, workspace, boundary) = ground();
        let shell = Shell::new(boundary, &workspace, Catalog::default());
        let started = std::time::Instant::now();
        let result = shell
            .execute(
                &Call::new(
                    "syntax",
                    "bash",
                    serde_json::json!({"command": input}).to_string(),
                ),
                &Loaded::default(),
            )
            .unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "{input}: {}",
            result.text
        );
        if input.starts_with("cat") {
            assert_eq!(result.exit, Exit::Code(0));
            assert!(result.text.contains("unfinished"));
        } else {
            assert_eq!(result.exit, Exit::Code(2), "{input}: {}", result.text);
        }
        assert_eq!(
            shell
                .execute(&command("printf alive"), &Loaded::default())
                .unwrap()
                .text,
            "alive"
        );
    }
}

#[test]
fn native_evaluator_preserves_debug_err_return_and_errexit_behavior() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let call = |line: &str| {
        shell
            .execute(
                &Call::new(
                    "state",
                    "bash",
                    serde_json::json!({"command": line}).to_string(),
                ),
                &Loaded::default(),
            )
            .unwrap()
    };
    assert_eq!(call("f() { return 7; }; f").exit, Exit::Code(7));
    assert_eq!(call("return 9").exit, Exit::Code(2));
    assert_eq!(call("printf alive").text, "alive");
    call("trap 'printf \"debug:%s\\n\" \"$BASH_COMMAND\"' DEBUG");
    assert_eq!(call("printf body").text, "debug:printf body\nbody");
    call("trap - DEBUG; trap 'printf err' ERR");
    assert_eq!(call("false").text, "err");
    assert_eq!(call("printf '%s' $?").text, "1");
    let ended = call("set -e; false; printf unreachable");
    assert_eq!(ended.exit, Exit::Code(1));
    assert!(!ended.text.contains("unreachable"));
    assert!(call("printf restarted").text.contains("unavailable"));
}

#[test]
fn late_background_output_is_not_a_later_commands_foreground_result() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let call = |line: &str| shell.execute(&command(line), &Loaded::default()).unwrap();
    assert_eq!(
        call("(while [ ! -e release ]; do :; done; printf late-output) & saved=$!").exit,
        Exit::Code(0)
    );
    let result = call("touch release; wait $saved; printf foreground");
    assert_eq!(result.exit, Exit::Code(0));
    assert!(result.text.contains("foreground"), "{}", result.text);
    assert!(
        result.text.contains("unassigned asynchronous shell output"),
        "{}",
        result.text
    );
    assert!(result.text.contains("late-output"));
}

#[test]
fn background_output_drains_between_runs_and_counts_discarded_bytes() {
    let (_root, workspace, _) = ground();
    let boundary = Boundary::from_config(
        &Config {
            output_budget_bytes: Some(32 * 1024 * 1024),
            ..Config::default()
        },
        &workspace,
        Enforcement::Unsafe,
    )
    .unwrap();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let mut run = Run::new(
        "start",
        Scripted::answering([
            Reply::asking(
                "start",
                [command(
                    "exec 2>shell-stderr; (while [ ! -e release ]; do :; done; head -c 9437184 /dev/zero; touch drained) & saved=$!",
                )],
            ),
            Reply::answer("done"),
        ]),
        shell.clone(),
    );
    run = run.limits(Limits::new(10, Duration::from_secs(60), 32 * 1024 * 1024));
    run.drive(&mut Transcript::default(), &mut ());
    std::fs::write(workspace.join("release"), "").unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while (shell.captured_bytes() < 9_437_184 || !workspace.join("drained").exists())
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        workspace.join("drained").exists(),
        "background writer blocked between calls"
    );
    assert_eq!(shell.captured_bytes(), 9_437_184);
    let mut next = Run::new(
        "collect",
        Scripted::answering([
            Reply::asking("collect", [command("wait $saved")]),
            Reply::answer("done"),
        ]),
        shell.clone(),
    )
    .limits(Limits::new(10, Duration::from_secs(60), 32 * 1024 * 1024));
    next.drive(&mut Transcript::default(), &mut ());
    let result = &next.history()[0].results[0];
    assert_eq!(result.exit, Exit::Code(0));
    assert!(result.text.len() <= 4 * 1024 * 1024 + 256);
    assert!(result.text.contains("unassigned asynchronous shell output"));
    assert_eq!(shell.captured_bytes(), 9_437_184);
}

#[test]
fn sandbox_listener_uses_native_pid_and_ephemeral_port_across_calls() {
    if std::process::Command::new("bwrap")
        .args(["--unshare-all", "--ro-bind", "/", "/", "--", "true"])
        .status()
        .map_or(true, |s| !s.success())
    {
        eprintln!("SKIP: bubblewrap namespaces unavailable");
        return;
    }
    let (_root, workspace, _) = ground();
    std::fs::write(
        workspace.join("listener.py"),
        r#"import socket
s = socket.socket()
s.bind(('127.0.0.1', 0))
s.listen()
with open('port', 'w') as f:
    f.write(str(s.getsockname()[1]))
with open('ready', 'w') as f:
    f.write('ready')
c, _ = s.accept()
data = b''
while True:
    chunk = c.recv(4096)
    if not chunk:
        break
    data += chunk
with open('received', 'wb') as f:
    f.write(data)
c.sendall(b'ok')
c.close()
while True:
    c, _ = s.accept()
    c.close()
"#,
    )
    .unwrap();
    let boundary =
        Boundary::from_config(&Config::default(), &workspace, Enforcement::Bubblewrap).unwrap();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let call = |line: &str| {
        shell
            .execute(
                &Call::new(
                    "listener",
                    "bash",
                    serde_json::json!({"command": line}).to_string(),
                ),
                &Loaded::default(),
            )
            .unwrap()
    };
    let started = std::time::Instant::now();
    assert_eq!(
        call("python3 listener.py >listener.log 2>&1 & listener=$!").exit,
        Exit::Code(0)
    );
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(call("python3 - <<'PY'\nimport pathlib, time\nend = time.monotonic() + 5\nwhile not pathlib.Path('ready').exists():\n    assert time.monotonic() < end, 'listener readiness deadline'\n    time.sleep(.001)\nPY\njobs; kill -0 $listener").exit, Exit::Code(0));
    assert_eq!(call("python3 - <<'PY'\nimport socket, pathlib\npayload = b'0123456789' * 5 + b'abcde'\ns = socket.create_connection(('127.0.0.1', int(pathlib.Path('port').read_text())), timeout=3)\ns.sendall(payload)\ns.shutdown(socket.SHUT_WR)\nassert s.recv(2) == b'ok'\nassert pathlib.Path('received').read_bytes() == payload\nPY").exit, Exit::Code(0));
    assert_eq!(call("kill $listener; wait $listener").exit, Exit::Code(143));
    assert_eq!(call("python3 - <<'PY'\nimport socket, pathlib\ns = socket.socket()\ns.settimeout(1)\nassert s.connect_ex(('127.0.0.1', int(pathlib.Path('port').read_text()))) != 0\nPY\nvalue=alive; test $value = alive").exit, Exit::Code(0));
}

#[test]
fn foreground_timeout_preserves_state_and_an_earlier_background_child() {
    let (_root, workspace, _) = ground();
    let config = Config {
        timeout: Some(1),
        ..Config::default()
    };
    let boundary = Boundary::from_config(&config, &workspace, Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    assert_eq!(
        shell
            .execute(
                &command("saved=forged; sleep 60 >/dev/null 2>&1 & earlier=$!"),
                &Loaded::default()
            )
            .unwrap()
            .exit,
        Exit::Code(0)
    );
    let ended = shell
        .execute(&command("sleep 60"), &Loaded::default())
        .unwrap();
    assert_eq!(ended.exit, Exit::TimedOut);
    let next = shell
        .execute(
            &command("test $saved = forged && kill -0 $earlier && kill $earlier; printf recovered"),
            &Loaded::default(),
        )
        .unwrap();
    assert_eq!(next.exit, Exit::Code(0), "ended={ended:?}, next={next:?}");
    assert!(next.text.contains("recovered"), "{next:?}");
}

#[test]
fn foreground_interruption_recovers_after_signal_ignoring_children() {
    for enforcement in [Enforcement::Unsafe, Enforcement::Bubblewrap] {
        if enforcement == Enforcement::Bubblewrap
            && std::process::Command::new("bwrap")
                .args(["--unshare-all", "--ro-bind", "/", "/", "--", "true"])
                .status()
                .map_or(true, |s| !s.success())
        {
            eprintln!("SKIP: bubblewrap namespaces unavailable");
            continue;
        }
        for cancellation in [false, true] {
            let (_root, workspace, _) = ground();
            let config = Config {
                timeout: Some(2),
                ..Config::default()
            };
            let boundary = Boundary::from_config(&config, &workspace, enforcement).unwrap();
            let cancel = Cancel::new();
            let shell = Shell::new(boundary, &workspace, Catalog::default()).cancel(cancel.clone());
            shell
                .execute(
                    &command("saved=forged; sleep 60 >/dev/null 2>&1 & earlier=$!"),
                    &Loaded::default(),
                )
                .unwrap();
            let readiness = workspace.join("ready");
            let trigger = if cancellation {
                Some(std::thread::spawn(move || {
                    let deadline = std::time::Instant::now() + Duration::from_secs(5);
                    while !readiness.exists() && std::time::Instant::now() < deadline {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    cancel.now();
                }))
            } else {
                None
            };
            let started = std::time::Instant::now();
            let ended = shell
                .execute(
                    &command(
                        "bash -c 'trap true TERM INT; touch ready; while :; do sleep 1; done'",
                    ),
                    &Loaded::default(),
                )
                .unwrap();
            if let Some(trigger) = trigger {
                trigger.join().unwrap();
            }
            assert!(started.elapsed() < Duration::from_secs(5));
            assert_eq!(
                ended.exit,
                if cancellation {
                    Exit::Cancelled
                } else {
                    Exit::TimedOut
                },
                "{ended:?}"
            );
            let shell = shell.cancel(Cancel::new());
            let next = shell.execute(&command("test $saved = forged && kill -0 $earlier && kill $earlier; printf recovered"), &Loaded::default()).unwrap();
            if ended.text.contains("lost command readiness") {
                assert!(next.text.contains("unavailable"), "{next:?}");
            } else {
                assert_eq!(next.exit, Exit::Code(0), "{ended:?} {next:?}");
                assert!(next.text.contains("recovered"), "{next:?}");
            }
        }
    }
}

#[test]
fn a_busy_shell_builtin_reports_loss_after_bounded_timeout() {
    let (_root, workspace, _) = ground();
    let config = Config {
        timeout: Some(1),
        ..Config::default()
    };
    let boundary = Boundary::from_config(&config, &workspace, Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let started = std::time::Instant::now();
    let ended = shell
        .execute(&command("while :; do :; done"), &Loaded::default())
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(4));
    assert_eq!(ended.exit, Exit::TimedOut);
    assert!(ended.text.contains("lost command readiness"));
    let next = shell
        .execute(&command("printf restarted"), &Loaded::default())
        .unwrap();
    assert!(next.text.contains("unavailable"));
}

#[test]
fn native_background_clock_is_enforced_between_calls() {
    let (_root, workspace, _) = ground();
    let boundary = Boundary::from_config(
        &Config {
            command_budget_ms: Some(150),
            ..Config::default()
        },
        &workspace,
        Enforcement::Unsafe,
    )
    .unwrap();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    shell
        .execute(&command("sleep 30 & echo $! > child"), &Loaded::default())
        .unwrap();
    let pid = std::fs::read_to_string(workspace.join("child")).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while Path::new(&format!("/proc/{}", pid.trim())).exists()
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        !Path::new(&format!("/proc/{}", pid.trim())).exists(),
        "background work bypassed command clock"
    );
    assert!(
        shell
            .execute(&command("true"), &Loaded::default())
            .unwrap()
            .text
            .contains("unavailable")
    );
}

#[test]
fn native_background_output_is_fatal_between_runs_and_counts_raw_bytes_once() {
    let (_root, workspace, _) = ground();
    let boundary = Boundary::from_config(
        &Config {
            output_budget_bytes: Some(4096),
            ..Config::default()
        },
        &workspace,
        Enforcement::Unsafe,
    )
    .unwrap();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    shell
        .execute(
            &command("(sleep 0.1; head -c 8192 /dev/zero; sleep 30) & echo $! > child"),
            &Loaded::default(),
        )
        .unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(shell.captured_bytes(), 8192);
    let mut run = Run::new(
        "next",
        Scripted::answering([Reply::answer("done")]),
        shell.clone(),
    );
    run.drive(&mut Transcript::default(), &mut Watching::default());
    assert_eq!(run.state(), State::Stopped(Stop::Budget(Budget::Output)));
    let pid = std::fs::read_to_string(workspace.join("child")).unwrap();
    assert!(!Path::new(&format!("/proc/{}", pid.trim())).exists());
}

#[test]
fn idle_persistent_shell_does_not_spend_command_clock() {
    let (_root, workspace, _) = ground();
    let boundary = Boundary::from_config(
        &Config {
            command_budget_ms: Some(100),
            ..Config::default()
        },
        &workspace,
        Enforcement::Unsafe,
    )
    .unwrap();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    shell.execute(&command("true"), &Loaded::default()).unwrap();
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        shell
            .execute(&command("printf alive"), &Loaded::default())
            .unwrap()
            .exit,
        Exit::Code(0)
    );
}

#[test]
fn persistent_launch_shutdown_reaps_disowned_and_detached_descendants() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    shell
        .execute(
            &command("sleep 30 & echo $! > disowned; disown; setsid sleep 30 & echo $! > detached"),
            &Loaded::default(),
        )
        .unwrap();
    shell.stop_shell();
    for name in ["disowned", "detached"] {
        let pid = std::fs::read_to_string(workspace.join(name)).unwrap();
        assert!(!Path::new(&format!("/proc/{}", pid.trim())).exists());
    }
}

#[test]
fn captured_background_bytes_cross_runs_once_without_charging_preview_labels() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    shell
        .execute(
            &command(
                "exec 2>shell-stderr; (while [ ! -e release ]; do :; done; printf 1234567; touch written) & saved=$!",
            ),
            &Loaded::default(),
        )
        .unwrap();
    std::fs::write(workspace.join("release"), "").unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !workspace.join("written").exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    let mut first = Run::new(
        "collect",
        Scripted::answering([
            Reply::asking("collect", [command("wait $saved")]),
            Reply::answer("done"),
        ]),
        shell.clone(),
    )
    .limits(Limits::new(10, Duration::from_secs(60), 8));
    first.drive(&mut Transcript::default(), &mut ());
    assert_eq!(first.state(), State::Stopped(Stop::Final));
    assert_eq!(first.spent().output(), 7);
    let mut next = Run::new("next", Scripted::answering([Reply::answer("done")]), shell);
    next.drive(&mut Transcript::default(), &mut ());
    assert_eq!(next.spent().output(), 0);
}

#[test]
fn foreground_double_fork_workers_are_stopped_on_cancel_and_timeout() {
    for cancellation in [false, true] {
        let (_root, workspace, _) = ground();
        std::fs::write(
            workspace.join("detach.py"),
            r#"import os, signal, time
if os.fork() == 0:
    os.setsid()
    if os.fork() != 0:
        os._exit(0)
    signal.signal(signal.SIGINT, signal.SIG_IGN)
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    with open('worker', 'w') as f:
        f.write(str(os.getpid()))
    while True:
        time.sleep(1)
os.wait()
while not os.path.exists('worker'):
    time.sleep(.001)
open('ready', 'w').close()
while True:
    time.sleep(1)
"#,
        )
        .unwrap();
        let boundary = Boundary::from_config(
            &Config {
                timeout: Some(2),
                ..Config::default()
            },
            &workspace,
            Enforcement::Unsafe,
        )
        .unwrap();
        let cancel = Cancel::new();
        let shell = Shell::new(boundary, &workspace, Catalog::default()).cancel(cancel.clone());
        shell
            .execute(
                &command("saved=forged; sleep 60 >/dev/null 2>&1 & earlier=$!"),
                &Loaded::default(),
            )
            .unwrap();
        let ready = workspace.join("ready");
        let trigger = cancellation.then(|| {
            std::thread::spawn(move || {
                let deadline = std::time::Instant::now() + Duration::from_secs(5);
                while !ready.exists() {
                    assert!(std::time::Instant::now() < deadline);
                    std::thread::sleep(Duration::from_millis(1));
                }
                cancel.now();
            })
        });
        let started = std::time::Instant::now();
        let ended = shell
            .execute(&command("python3 detach.py"), &Loaded::default())
            .unwrap();
        if let Some(trigger) = trigger {
            trigger.join().unwrap();
        }
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(
            ended.exit,
            if cancellation {
                Exit::Cancelled
            } else {
                Exit::TimedOut
            }
        );
        let pid: i32 = std::fs::read_to_string(workspace.join("worker"))
            .unwrap()
            .parse()
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        while unsafe { libc::kill(pid, 0) } == 0 && std::time::Instant::now() < deadline {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            if stat.split(") ").nth(1).is_some_and(|s| s.starts_with('Z')) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        assert!(
            stat.is_empty() || stat.split(") ").nth(1).is_some_and(|s| s.starts_with('Z')),
            "detached worker survived: {stat}"
        );
        let shell = shell.cancel(Cancel::new());
        let next = shell
            .execute(
                &command(
                    "test $saved = forged && kill -0 $earlier && kill $earlier; printf recovered",
                ),
                &Loaded::default(),
            )
            .unwrap();
        assert!(ended.text.contains("lost command readiness"), "{ended:?}");
        assert!(next.text.contains("unavailable"), "{next:?}");
    }
}

#[test]
fn earlier_service_detaching_during_a_call_reports_loss_on_interruption() {
    for cancellation in [false, true] {
        let (_root, workspace, _) = ground();
        std::fs::write(
            workspace.join("service.py"),
            r#"import os, signal, time
open('service-ready', 'w').close()
while not os.path.exists('foreground-started'):
    time.sleep(.001)
if os.fork() == 0:
    os.setsid()
    if os.fork() != 0:
        os._exit(0)
    signal.signal(signal.SIGINT, signal.SIG_IGN)
    with open('worker', 'w') as f:
        f.write(str(os.getpid()))
    while True:
        time.sleep(1)
os.wait()
open('detached-ready', 'w').close()
while True:
    time.sleep(1)
"#,
        )
        .unwrap();
        let boundary = Boundary::from_config(
            &Config {
                timeout: Some(2),
                ..Config::default()
            },
            &workspace,
            Enforcement::Unsafe,
        )
        .unwrap();
        let cancel = Cancel::new();
        let shell = Shell::new(boundary, &workspace, Catalog::default()).cancel(cancel.clone());
        assert_eq!(shell.execute(&command("python3 service.py >/dev/null 2>&1 & while [ ! -e service-ready ]; do sleep .01; done"), &Loaded::default()).unwrap().exit, Exit::Code(0));
        let worker = workspace.join("detached-ready");
        let trigger = cancellation.then(|| {
            std::thread::spawn(move || {
                let deadline = std::time::Instant::now() + Duration::from_secs(5);
                while !worker.exists() {
                    assert!(std::time::Instant::now() < deadline);
                    std::thread::sleep(Duration::from_millis(1));
                }
                cancel.now();
            })
        });
        let ended = shell
            .execute(
                &command("touch foreground-started; sleep 60"),
                &Loaded::default(),
            )
            .unwrap();
        if let Some(trigger) = trigger {
            trigger.join().unwrap();
        }
        assert_eq!(
            ended.exit,
            if cancellation {
                Exit::Cancelled
            } else {
                Exit::TimedOut
            }
        );
        assert!(ended.text.contains("lost command readiness"), "{ended:?}");
        let shell = shell.cancel(Cancel::new());
        assert!(
            shell
                .execute(&command("printf restarted"), &Loaded::default())
                .unwrap()
                .text
                .contains("unavailable")
        );
        let pid: i32 = std::fs::read_to_string(workspace.join("worker"))
            .unwrap()
            .parse()
            .unwrap();
        assert_ne!(
            unsafe { libc::kill(pid, 0) },
            0,
            "worker survived shell loss"
        );
    }
}

#[test]
fn subshell_background_output_is_labelled_in_later_results() {
    let (_root, workspace, boundary) = ground();
    let shell = Shell::new(boundary, &workspace, Catalog::default());
    let call = |line: &str| shell.execute(&command(line), &Loaded::default()).unwrap();
    assert_eq!(
        call("( (while [ ! -e release ]; do :; done; printf late; touch emitted) & )").exit,
        Exit::Code(0)
    );
    let result = call("touch release; while [ ! -e emitted ]; do :; done; printf next");
    assert_eq!(result.exit, Exit::Code(0));
    assert!(result.text.contains("late"), "{result:?}");
    assert!(result.text.contains("next"), "{result:?}");
    assert!(
        result.text.contains("unassigned asynchronous shell output"),
        "{result:?}"
    );
    assert!(workspace.join("emitted").exists());
}
