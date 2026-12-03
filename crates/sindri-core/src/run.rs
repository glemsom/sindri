use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serializer;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bash::{self, Outcome};
use crate::config::Config;
use crate::open::{Ground, Handover, Opener};
use crate::policy::{Boundary, DEFAULT_COMMAND_BUDGET_MS, DEFAULT_OUTPUT_BUDGET_BYTES};
use crate::provider::{Deltas, Failure};
use crate::records::Told;
use crate::redact::{Redacted, SecretSet};
use crate::skills::Catalog;
use crate::tools::{BASH, OPEN_IN_BROWSER, SKILL, ToolSet};
use crate::turn::Usage;

pub use crate::turn::{Acted, Call, Exit, Turn};

pub const DEFAULT_MAX_TURNS: u32 = 250;

const SIGINT: i32 = 2;

/// The flag `^C` sets, written by the handler and read by every run that hears it. Only an
/// atomic store may happen in the handler: allocating or locking there is undefined behaviour.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

extern "C" fn interrupted(_signal: i32) {
    INTERRUPTED.store(true, Ordering::SeqCst);
}

unsafe extern "C" {
    fn signal(signum: i32, handler: usize) -> usize;
}

#[derive(Clone, Debug, Default)]
pub struct Cancel {
    flag: Arc<AtomicBool>,
    interrupt: bool,
}

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }

    pub fn on_sigint() -> Cancel {
        INTERRUPTED.store(false, Ordering::SeqCst);
        // Installed process-wide and never restored: a process has one `^C` policy. The
        // function pointer is cast to the integer `signal(2)` takes, the defined cast.
        let handler: extern "C" fn(i32) = interrupted;
        unsafe { signal(SIGINT, handler as usize) };
        Cancel {
            flag: Arc::new(AtomicBool::new(false)),
            interrupt: true,
        }
    }

    pub fn now(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn is_set(&self) -> bool {
        self.flag.load(Ordering::SeqCst) || (self.interrupt && INTERRUPTED.load(Ordering::SeqCst))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Budget {
    Clock,
    Output,
}

impl Budget {
    pub fn word(self) -> &'static str {
        match self {
            Budget::Clock => "clock",
            Budget::Output => "output",
        }
    }
}

impl fmt::Display for Budget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.word())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    Final,
    // A record keeps a stop's own word and never the cap it reached.
    MaxTurns(#[serde(skip)] Option<u32>),
    Budget(Budget),
    Cancelled,
    Error(Redacted),
}

impl Stop {
    pub fn word(&self) -> &'static str {
        match self {
            Stop::Final => "final",
            Stop::MaxTurns(_) => "max_turns",
            Stop::Budget(_) => "budget",
            Stop::Cancelled => "cancelled",
            Stop::Error(_) => "error",
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Stop::Final => 0,
            Stop::MaxTurns(_) => 100,
            Stop::Budget(_) => 101,
            Stop::Cancelled => 130,
            Stop::Error(_) => 1,
        }
    }

    pub fn sentence(&self) -> Option<String> {
        match self {
            Stop::Final => None,
            // A stop read back from a record holds no cap: the sentence names the cap, never its size.
            Stop::MaxTurns(None) => Some(String::from("the run reached its cap")),
            Stop::MaxTurns(Some(cap)) => Some(format!("the run reached its cap of {cap} turns")),
            Stop::Budget(budget) => Some(format!("the run spent its {budget} budget")),
            Stop::Cancelled => Some(String::from("the run was cancelled")),
            Stop::Error(message) => Some(message.to_string()),
        }
    }
}

impl fmt::Display for Stop {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.word())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    Stopped(Stop),
}

impl State {
    pub fn word(&self) -> &'static str {
        match self {
            State::Running => "running",
            State::Stopped(stop) => stop.word(),
        }
    }

    pub fn stop(&self) -> Option<&Stop> {
        match self {
            State::Running => None,
            State::Stopped(stop) => Some(stop),
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self, State::Running)
    }
}

impl Serialize for State {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.word())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    max_turns: u32,
    clock: Duration,
    output: u64,
}

impl Limits {
    pub fn new(max_turns: u32, clock: Duration, output: u64) -> Limits {
        Limits {
            max_turns,
            clock,
            output,
        }
    }

    pub fn max_turns(&self) -> u32 {
        self.max_turns
    }

    pub fn clock(&self) -> Duration {
        self.clock
    }

    pub fn output(&self) -> u64 {
        self.output
    }

    pub fn from_config(config: &Config, boundary: &Boundary) -> Limits {
        Limits {
            max_turns: config.max_turns.unwrap_or(DEFAULT_MAX_TURNS),
            clock: Duration::from_millis(boundary.command_budget_ms()),
            output: boundary.output_budget_bytes(),
        }
    }
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_turns: DEFAULT_MAX_TURNS,
            clock: Duration::from_millis(DEFAULT_COMMAND_BUDGET_MS),
            output: DEFAULT_OUTPUT_BUDGET_BYTES,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    clock: Duration,
    output: u64,
}

impl Spent {
    pub fn clock(&self) -> Duration {
        self.clock
    }

    pub fn output(&self) -> u64 {
        self.output
    }

    pub fn exhausted(&self, limits: &Limits) -> Option<Budget> {
        if self.clock >= limits.clock {
            Some(Budget::Clock)
        } else if self.output >= limits.output {
            Some(Budget::Output)
        } else {
            None
        }
    }

    fn charge(&mut self, elapsed: Duration, bytes: u64) {
        self.clock += elapsed;
        self.output = self.output.saturating_add(bytes);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    pub length_limited: bool,
    pub assistant: crate::provider::Assistant,
    pub text: String,
    pub reasoning: Option<String>,
    pub responses: Option<crate::provider::Responses>,
    pub calls: Vec<Call>,
    pub usage: Usage,
}

impl Reply {
    pub fn answer(text: impl Into<String>) -> Reply {
        Reply::asking(text, [])
    }

    pub fn asking(text: impl Into<String>, calls: impl IntoIterator<Item = Call>) -> Reply {
        Reply {
            length_limited: false,
            assistant: crate::provider::Assistant::default(),
            text: text.into(),
            reasoning: None,
            responses: None,
            calls: calls.into_iter().collect(),
            usage: Usage::default(),
        }
    }

    pub fn spent(mut self, usage: Usage) -> Self {
        self.usage = usage;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    turn: u32,
    prompt: String,
    earlier: Vec<Turn>,
    history: Vec<Turn>,
    tools: Vec<String>,
    jobs: String,
    completions: Vec<bash::Completion>,
    continuation: Option<&'static str>,
}

impl Request {
    pub fn completions(&self) -> &[bash::Completion] {
        &self.completions
    }

    pub fn jobs(&self) -> &str {
        &self.jobs
    }
    pub fn turn(&self) -> u32 {
        self.turn
    }

    pub fn prompt(&self) -> &str {
        &self.prompt
    }

    pub fn earlier(&self) -> &[Turn] {
        &self.earlier
    }

    pub fn history(&self) -> &[Turn] {
        &self.history
    }

    pub fn continuation(&self) -> Option<&'static str> {
        self.continuation
    }

    pub fn tools(&self) -> &[String] {
        &self.tools
    }
}

pub trait Responder {
    fn observed_usage(&self) -> Usage {
        Usage::default()
    }
    fn compacted(&self) -> bool {
        false
    }
    fn replay_loss(&self, _earlier: &[Turn]) -> bool {
        false
    }
    fn respond(&self, request: &Request, deltas: &mut dyn Deltas) -> Result<Reply, Failure>;
}

pub trait Executor {
    fn allowance(&self, _baseline: Spent, _limits: &Limits) {}
    fn meters_call(&self, _call: &Call) -> bool {
        false
    }
    fn stop_for_budget(&self) {}
    fn spending_baseline(&self) -> Spent {
        self.background_spending()
    }
    fn checkpoint_spending(&self, _spent: Spent) {}
    fn fatal_budget(&self) -> Option<Budget> {
        None
    }

    fn pending_completions(&self) -> Vec<bash::Completion> {
        Vec::new()
    }
    fn acknowledge_completions(&self, _ids: &[String]) {}

    fn background_spending(&self) -> Spent {
        Spent::default()
    }
    fn execute(&self, call: &Call, loaded: &Loaded) -> Result<Acted, Redacted>;
    fn jobs_table(&self) -> String {
        String::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Load {
    Loaded,
    AlreadyLoaded,
}

#[derive(Clone, Debug, Default)]
pub struct Loaded {
    state: Arc<Mutex<LoadedState>>,
    generation: Option<u64>,
}

#[derive(Debug, Default)]
struct LoadedState {
    names: Vec<String>,
    material: Vec<(String, String)>,
    generation: u64,
}

impl Loaded {
    pub fn scoped(&self) -> Self {
        Self {
            state: Arc::clone(&self.state),
            generation: Some(self.generation.unwrap_or_else(|| self.lock().generation)),
        }
    }

    fn current(&self, state: &LoadedState) -> bool {
        self.generation
            .is_none_or(|generation| generation == state.generation)
    }

    pub fn names(&self) -> Vec<String> {
        let state = self.lock();
        if self.current(&state) {
            state.names.clone()
        } else {
            Vec::new()
        }
    }

    pub fn contains(&self, name: &str) -> bool {
        holds(&self.names(), name)
    }

    pub fn load(&self, name: impl Into<String>) -> Load {
        let name = name.into();
        let mut state = self.lock();
        if !self.current(&state) || holds(&state.names, &name) {
            return Load::AlreadyLoaded;
        }
        state.names.push(name);
        Load::Loaded
    }

    pub fn activate(&self, skill: &crate::skills::Skill) -> (Load, String) {
        let mut state = self.lock();
        if !self.current(&state) {
            return (Load::AlreadyLoaded, "conversation superseded".into());
        }
        if state.material.iter().any(|(name, _)| name == &skill.name) {
            return (
                Load::AlreadyLoaded,
                format!(
                    "already_loaded: `{}` instructions remain available in this conversation.",
                    skill.name
                ),
            );
        }
        let body = skill.wrapper();
        state.material.push((skill.name.clone(), body.clone()));
        if !holds(&state.names, &skill.name) {
            state.names.push(skill.name.clone());
        }
        (Load::Loaded, body)
    }

    pub fn protected(&self) -> Vec<String> {
        let state = self.lock();
        if self.current(&state) {
            state
                .material
                .iter()
                .map(|(_, body)| body.clone())
                .collect()
        } else {
            Vec::new()
        }
    }

    pub fn missing(&self, turns: &[Turn]) -> Vec<Turn> {
        self.protected()
            .into_iter()
            .filter(|body| {
                !turns.iter().any(|turn| {
                    turn.text == *body || turn.results.iter().any(|result| result.text == *body)
                })
            })
            .map(|body| Turn::answered(0, "", body))
            .collect()
    }

    pub fn clear(&self) {
        let mut state = self.lock();
        if self.current(&state) {
            state.names.clear();
            state.material.clear();
            state.generation = state
                .generation
                .checked_add(1)
                .expect("conversation generation exhausted");
        }
    }

    fn lock(&self) -> MutexGuard<'_, LoadedState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn holds(names: &[String], name: &str) -> bool {
    names.iter().any(|loaded| loaded == name)
}

impl<S: Into<String>> FromIterator<S> for Loaded {
    fn from_iter<I: IntoIterator<Item = S>>(names: I) -> Loaded {
        Loaded {
            state: Arc::new(Mutex::new(LoadedState {
                names: names.into_iter().map(Into::into).collect(),
                ..LoadedState::default()
            })),
            generation: None,
        }
    }
}

pub trait Witness {
    fn began(&mut self);

    fn ended(&mut self, ended: &Turn);

    fn told(&mut self, _told: Told) {}

    fn settled(&mut self, settled: &Settled<'_>);
}

pub struct Settled<'a> {
    pub retained: &'a [Turn],
    pub state: &'a State,
    pub kept: &'a Turn,
    pub spent: &'a Usage,
}

impl Witness for () {
    fn began(&mut self) {}

    fn ended(&mut self, _ended: &Turn) {}

    fn settled(&mut self, _settled: &Settled<'_>) {}
}

fn totaled(history: &[Turn]) -> Usage {
    let mut total = Usage::default();
    for turn in history {
        total.charge(&turn.usage);
    }
    total
}

pub struct Run<R, A> {
    prompt: String,
    responder: R,
    executor: A,
    limits: Limits,
    tools: Vec<String>,
    cancel: Cancel,
    spent: Spent,
    background_spent: Spent,
    turns: u32,
    length_finishes: u32,
    loaded: Loaded,
    earlier: Vec<Turn>,
    history: Vec<Turn>,
    answer: Option<String>,
    state: State,
}

impl<R: Responder, A: Executor> Run<R, A> {
    pub fn new(prompt: impl Into<String>, responder: R, executor: A) -> Run<R, A> {
        let background_spent = executor.spending_baseline();
        executor.allowance(background_spent, &Limits::default());
        Run {
            background_spent,
            prompt: prompt.into(),
            responder,
            executor,
            limits: Limits::default(),
            tools: Vec::new(),
            cancel: Cancel::new(),
            spent: Spent::default(),
            turns: 0,
            length_finishes: 0,
            loaded: Loaded::default(),
            earlier: Vec::new(),
            history: Vec::new(),
            answer: None,
            state: State::Running,
        }
    }

    pub fn limits(mut self, limits: Limits) -> Self {
        self.executor.allowance(self.background_spent, &limits);
        self.limits = limits;
        self
    }

    pub fn tools(mut self, tools: &ToolSet) -> Self {
        self.tools = tools
            .tools()
            .iter()
            .map(|tool| String::from(tool.name()))
            .collect();
        self
    }

    pub fn earlier(mut self, earlier: impl IntoIterator<Item = Turn>) -> Self {
        self.earlier = earlier.into_iter().collect();
        self
    }

    pub fn loaded(mut self, loaded: Loaded) -> Self {
        self.loaded = loaded;
        self
    }

    pub fn cancel(mut self, cancel: Cancel) -> Self {
        self.cancel = cancel;
        self
    }

    pub fn canceller(&self) -> Cancel {
        self.cancel.clone()
    }

    pub fn state(&self) -> State {
        self.state.clone()
    }

    pub fn turns(&self) -> u32 {
        self.turns
    }

    pub fn spent(&self) -> Spent {
        self.spent
    }

    pub fn history(&self) -> &[Turn] {
        &self.history
    }

    pub fn kept(&self) -> Turn {
        self.history
            .last()
            .cloned()
            .unwrap_or_else(|| Turn::answered(self.turns, self.prompt.clone(), ""))
    }

    pub fn skills(&self) -> Vec<String> {
        self.loaded.names()
    }

    pub fn answer(&self) -> Option<&str> {
        match &self.state {
            State::Stopped(Stop::Final) => self.answer.as_deref(),
            _ => None,
        }
    }

    pub fn load_skill(&self, name: impl Into<String>) -> Load {
        self.loaded.load(name)
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.earlier.clear();
        self.loaded.clear();
    }

    fn reconcile_jobs(&mut self) {
        let current = self.executor.background_spending();
        self.spent.charge(
            current.clock.saturating_sub(self.background_spent.clock),
            current.output.saturating_sub(self.background_spent.output),
        );
        self.background_spent = current;
        self.executor.checkpoint_spending(current);
    }

    pub fn turn(&mut self, deltas: &mut dyn Deltas, witness: &mut dyn Witness) -> State {
        if !self.state.is_running() {
            return self.state();
        }
        self.reconcile_jobs();
        if self.cancel.is_set() {
            self.settle(Stop::Cancelled);
            return self.state();
        }
        if let Some(budget) = self
            .executor
            .fatal_budget()
            .or_else(|| self.spent.exhausted(&self.limits))
        {
            self.settle(Stop::Budget(budget));
            return self.state();
        }
        if self.turns >= self.limits.max_turns {
            self.settle(Stop::MaxTurns(Some(self.limits.max_turns)));
            return self.state();
        }

        self.turns += 1;
        witness.told(Told::Asking { turn: self.turns });
        let request = self.request();
        struct Visible<'a> {
            deltas: &'a mut dyn Deltas,
            completed: Vec<String>,
        }
        impl Deltas for Visible<'_> {
            fn text(&mut self, text: &str) {
                self.deltas.text(text);
            }
            fn reasoning(&mut self, text: &str) {
                self.deltas.reasoning(text);
            }
            fn completed_text(&mut self, text: &str) {
                self.completed.push(text.into());
            }
        }
        let mut visible = Visible {
            deltas,
            completed: Vec::new(),
        };
        let observed_before = self.responder.observed_usage();
        let reply = match self.responder.respond(&request, &mut visible) {
            Ok(reply) => reply,
            Err(failure) => {
                let observed = self.responder.observed_usage();
                if observed != observed_before || !visible.completed.is_empty() {
                    let mut turn = Turn::answered(
                        self.turns,
                        self.prompt.clone(),
                        "Request failed after observed compaction; original material retained.",
                    );
                    if !visible.completed.is_empty() {
                        turn.text = format!(
                            "Partial response failed; completed visible discoveries only (not a final answer):\n{}",
                            visible.completed.join("\n")
                        );
                    }
                    turn.usage = observed.since(observed_before);
                    self.history.push(turn);
                }
                if self.responder.compacted() {
                    witness.told(Told::Compacted { turn: self.turns });
                }
                self.settle(Stop::Error(failure.message));
                return self.state();
            }
        };
        if self.responder.compacted() {
            witness.told(Told::Compacted { turn: self.turns });
        }
        self.reconcile_jobs();
        if let Some(budget) = self
            .executor
            .fatal_budget()
            .or_else(|| self.spent.exhausted(&self.limits))
        {
            self.settle(Stop::Budget(budget));
        }
        self.length_finishes = if reply.length_limited {
            self.length_finishes + 1
        } else {
            0
        };
        let mut results = Vec::with_capacity(reply.calls.len());
        if !reply.calls.is_empty() {
            witness.told(Told::Waiting { turn: self.turns });
        }
        for call in &reply.calls {
            if !self.state.is_running() || reply.length_limited {
                break;
            }
            let acted = match self.executor.execute(call, &self.loaded) {
                Ok(acted) => acted,
                Err(message) => {
                    results.push(Acted {
                        original_text: None,
                        text: format!("tool execution failed: {message}"),
                        bytes: 0,
                        elapsed: Duration::ZERO,
                        exit: Exit::Code(1),
                    });
                    self.settle(Stop::Error(message));
                    break;
                }
            };
            if !self.executor.meters_call(call) {
                self.spent.charge(acted.elapsed, acted.bytes);
            }
            self.reconcile_jobs();
            results.push(acted);
            if self.cancel.is_set() {
                self.settle(Stop::Cancelled);
                break;
            }
            if let Some(budget) = self
                .executor
                .fatal_budget()
                .or_else(|| self.spent.exhausted(&self.limits))
            {
                self.settle(Stop::Budget(budget));
                break;
            }
        }

        while results.len() < reply.calls.len() {
            results.push(Acted {
                original_text: None,
                text: if reply.length_limited {
                    "tool not executed: response reached its output limit; resend complete arguments in smaller calls. Prior completed actions remain in effect; do not repeat them.".into()
                } else {
                    format!("tool not executed: {}", self.state.stop().map(ToString::to_string).unwrap_or_default())
                },
                bytes: 0,
                elapsed: Duration::ZERO,
                exit: Exit::Code(1),
            });
        }
        self.executor.acknowledge_completions(
            &request
                .completions
                .iter()
                .map(|completion| completion.id.clone())
                .collect::<Vec<_>>(),
        );
        self.history.push(Turn {
            completions: request.completions,
            assistant: reply.assistant.clone(),
            turn: self.turns,
            prompt: self.prompt.clone(),
            text: reply.text.clone(),
            calls: reply.calls.clone(),
            results,
            reasoning: reply.reasoning.clone(),
            responses: reply.responses.clone(),
            usage: reply.usage,
        });

        if reply.length_limited && self.length_finishes >= 3 {
            self.settle(Stop::Error(SecretSet::default().redact(
                "response output limit reached three consecutive times; partial progress retained",
            )));
        }
        if self.state.is_running()
            && reply.calls.is_empty()
            && !reply.length_limited
            && self.executor.pending_completions().is_empty()
        {
            self.answer = Some(reply.text);
            self.settle(Stop::Final);
        }
        self.state()
    }

    pub fn drive(&mut self, deltas: &mut dyn Deltas, witness: &mut dyn Witness) -> State {
        if !self.state.is_running() {
            return self.state();
        }
        witness.began();
        while self.state.is_running() {
            let took = self.history.len();
            self.turn(deltas, witness);
            if let Some(ended) = self.history.get(took) {
                witness.ended(ended);
            }
        }
        let mut retained = if self.history.is_empty() {
            vec![self.kept()]
        } else {
            self.history.clone()
        };
        // The first retained prompt marks the run boundary; later turns replay under it.
        for turn in retained.iter_mut().skip(1) {
            turn.prompt.clear();
        }
        witness.settled(&Settled {
            retained: &retained,
            state: &self.state,
            kept: &self.kept(),
            spent: &totaled(&self.history),
        });
        if let Some(stop) = self.state.stop() {
            witness.told(Told::Stopped {
                turn: self.turns,
                stop: stop.clone(),
            });
        }
        self.state()
    }

    fn request(&self) -> Request {
        Request {
            turn: self.turns,
            prompt: self.prompt.clone(),
            earlier: self.earlier.clone(),
            history: self.history.clone(),
            tools: self.tools.clone(),
            jobs: String::new(),
            completions: self.executor.pending_completions(),
            continuation: (self.length_finishes > 0
                && self.history.last().is_some_and(|turn| turn.calls.is_empty()))
                .then_some("Your previous response reached its output limit. Continue from the partial text using smaller complete chunks. Preserve completed actions and do not repeat them."),
        }
    }

    fn settle(&mut self, stop: Stop) {
        if matches!(stop, Stop::Budget(_)) {
            self.executor.stop_for_budget();
        }
        if self.cancel.is_set() {
            self.state = State::Stopped(Stop::Cancelled);
            return;
        }
        if self.state.is_running() {
            self.state = State::Stopped(stop);
        }
    }
}

#[derive(Clone, Debug)]
pub struct Shell {
    boundary: Boundary,
    temp: PathBuf,
    catalog: Catalog,
    cancel: Cancel,
    ground: Option<Ground>,
    opener: Option<Arc<dyn Opener>>,
    handoff: Option<crate::handoff::ChildLaunch>,
    jobs: Option<Arc<bash::Jobs>>,
    secrets: SecretSet,
    persistent: Arc<Mutex<bash::Persistent>>,
    spending_watermark: Arc<Mutex<Spent>>,
}

impl Shell {
    pub fn new(boundary: Boundary, temp: impl Into<PathBuf>, catalog: Catalog) -> Shell {
        Shell {
            boundary,
            temp: temp.into(),
            catalog,
            cancel: Cancel::new(),
            ground: None,
            opener: None,
            handoff: None,
            jobs: None,
            secrets: SecretSet::default(),
            persistent: Arc::new(Mutex::new(bash::Persistent::default())),
            spending_watermark: Arc::new(Mutex::new(Spent::default())),
        }
    }

    pub fn secrets(mut self, secrets: SecretSet) -> Self {
        self.secrets = secrets;
        self
    }

    pub fn jobs(mut self, root: PathBuf) -> std::io::Result<Self> {
        self.jobs = Some(Arc::new(bash::Jobs::new(root)));
        Ok(self)
    }

    pub fn pending_completions(&self) -> Vec<bash::Completion> {
        self.jobs
            .as_ref()
            .map(|jobs| jobs.pending_completions())
            .unwrap_or_default()
            .into_iter()
            .map(|mut completion| {
                completion.text = self.secrets.redact(completion.text).to_string();
                completion
            })
            .collect()
    }

    pub fn captured_bytes(&self) -> u64 {
        self.persistent.lock().unwrap().captured_bytes()
    }

    pub fn stop_jobs(&self) {
        self.persistent.lock().unwrap().stop();
        if let Some(jobs) = &self.jobs {
            jobs.stop();
        }
    }

    pub fn handoff(mut self, launch: crate::handoff::ChildLaunch) -> Shell {
        self.handoff = Some(launch);
        self
    }

    pub fn cancel(mut self, cancel: Cancel) -> Shell {
        self.cancel = cancel;
        self
    }

    pub fn ground(mut self, ground: Option<Ground>) -> Shell {
        self.ground = ground;
        self
    }

    pub fn opener(mut self, opener: Option<Arc<dyn Opener>>) -> Shell {
        self.opener = opener;
        self
    }

    pub fn answers(&self, name: &str) -> bool {
        Arm::of(name).is_some()
    }

    pub(crate) fn grounded(&self) -> Option<&Ground> {
        self.ground.as_ref()
    }

    fn bash(&self, arguments: &str) -> Result<Acted, Redacted> {
        let command = command_of(arguments).ok_or_else(|| {
            SecretSet::default().redact(format!(
                "a `{BASH}` call names its command as {{\"command\": \"...\"}}"
            ))
        })?;

        let command = if let Some(launch) = &self.handoff {
            // Launch exports are installed only once, before mutable shell state exists.
            if self.persistent.lock().unwrap().is_new() {
                launch.command(&self.temp, &command)
            } else {
                command
            }
        } else {
            command
        };
        let started = Instant::now();
        let outcome = self
            .persistent
            .lock()
            .unwrap()
            .run(
                &self.boundary,
                &self.temp,
                &command,
                &self.cancel,
                self.handoff
                    .as_ref()
                    .map(crate::handoff::ChildLaunch::descriptor),
            )
            .map_err(|error| SecretSet::default().redact(error.to_string()))?;
        Ok(Acted {
            original_text: outcome.promoted.as_ref().map(|job| {
                format!(
                    "promoted; not finished; log: {}; {} bytes written",
                    job.path.display(),
                    job.bytes
                )
            }),
            text: rendered(&outcome),
            bytes: (outcome.stdout.len() + outcome.stderr.len()) as u64,
            elapsed: started.elapsed(),
            exit: exit_of(&outcome),
        })
    }

    fn open(&self, arguments: &str) -> Result<Acted, Redacted> {
        let started = Instant::now();
        let settled = |words: String, exit: Exit| Acted {
            original_text: None,
            text: SecretSet::default().redact(words).to_string(),
            bytes: 0,
            elapsed: started.elapsed(),
            exit,
        };
        let refused = |words: String| settled(words, Exit::Code(1));

        let Some(ground) = self.ground.as_ref() else {
            return Ok(refused(String::from(
                "refused: this run stands on no ground to judge a target by",
            )));
        };
        let opening = match ground.judge(arguments) {
            Ok(opening) => opening,
            Err(refusal) => return Ok(refused(refusal.to_string())),
        };
        let Some(opener) = self.opener.as_ref() else {
            return Ok(refused(String::from(
                "refused: this run was handed no opener, so no target can leave it; the front end \
                 supplies the program that opens one",
            )));
        };
        Ok(match opener.open(&opening) {
            Handover::Opened => settled(format!("opened {opening}"), Exit::Code(0)),
            Handover::Handed => settled(
                format!("handed {opening} to the opener, which is still running"),
                Exit::Code(0),
            ),
            Handover::Failed { exit, words } => settled(words, exit),
        })
    }

    fn skill(&self, arguments: &str, loaded: &Loaded) -> Result<Acted, Redacted> {
        let name = name_of(arguments).ok_or_else(|| {
            SecretSet::default().redact(format!(
                "a `{SKILL}` call names its skill as {{\"name\": \"...\"}}"
            ))
        })?;

        let skill = self
            .catalog
            .get(&name)
            .filter(|skill| skill.model_invocable())
            .ok_or_else(|| {
                SecretSet::default().redact(format!(
                    "no skill is named `{name}` in the catalog in force; it holds {}",
                    held(&self.catalog)
                ))
            })?;

        let (_, text) = loaded.activate(skill);
        Ok(Acted {
            original_text: None,
            text,
            bytes: 0,
            elapsed: Duration::ZERO,
            exit: Exit::Code(0),
        })
    }
}

#[derive(Clone, Copy)]
enum Arm {
    Bash,
    Skill,
    OpenInBrowser,
}

impl Arm {
    fn of(name: &str) -> Option<Arm> {
        match name {
            BASH => Some(Arm::Bash),
            SKILL => Some(Arm::Skill),
            OPEN_IN_BROWSER => Some(Arm::OpenInBrowser),
            _ => None,
        }
    }
}

impl Executor for Shell {
    fn allowance(&self, baseline: Spent, limits: &Limits) {
        self.persistent.lock().unwrap().allowance(
            baseline.clock.saturating_add(limits.clock()),
            baseline.output.saturating_add(limits.output()),
        );
    }
    fn meters_call(&self, call: &Call) -> bool {
        call.name == BASH
    }
    fn stop_for_budget(&self) {
        self.stop_jobs();
    }
    fn spending_baseline(&self) -> Spent {
        *self.spending_watermark.lock().unwrap()
    }

    fn checkpoint_spending(&self, spent: Spent) {
        *self.spending_watermark.lock().unwrap() = spent;
    }

    fn fatal_budget(&self) -> Option<Budget> {
        let shell = self.persistent.lock().unwrap();
        shell
            .budget_exhausted()
            .map(|clock| if clock { Budget::Clock } else { Budget::Output })
    }

    fn pending_completions(&self) -> Vec<bash::Completion> {
        Shell::pending_completions(self)
    }

    fn acknowledge_completions(&self, ids: &[String]) {
        if let Some(jobs) = &self.jobs {
            jobs.acknowledge_completions(ids);
        }
    }

    fn jobs_table(&self) -> String {
        self.jobs
            .as_ref()
            .map(|jobs| jobs.table(false))
            .unwrap_or_default()
    }

    fn background_spending(&self) -> Spent {
        let (clock, output) = self.persistent.lock().unwrap().spending();
        Spent { clock, output }
    }

    fn execute(&self, call: &Call, loaded: &Loaded) -> Result<Acted, Redacted> {
        if let Some(arm) = Arm::of(&call.name) {
            let parsed = serde_json::from_str::<Value>(&call.arguments);
            let field = match arm {
                Arm::Bash => "command",
                Arm::Skill => "name",
                Arm::OpenInBrowser => "path",
            };
            let invalid = match &parsed {
                Err(_) => Some("arguments must be a complete JSON object".to_string()),
                Ok(value) if matches!(arm, Arm::OpenInBrowser) => {
                    if ["path", "url"]
                        .iter()
                        .any(|key| value.get(*key).is_some_and(|v| !v.is_string()))
                        || !["path", "url"]
                            .iter()
                            .any(|key| value.get(*key).and_then(Value::as_str).is_some())
                    {
                        Some("name a string `path` or `url`".to_string())
                    } else {
                        None
                    }
                }
                Ok(value) if value.get(field).and_then(Value::as_str).is_none() => {
                    Some(format!("`{field}` is required and must be a string"))
                }
                Ok(value) if matches!(arm, Arm::Bash) && value.get("background").is_some() => {
                    Some("`background` is no longer supported; use Bash `&`".to_string())
                }
                _ => None,
            };
            if let Some(message) = invalid {
                return Ok(Acted {
                    original_text: None,
                    text: format!(
                        "invalid tool arguments: {message}; resend complete, valid arguments"
                    ),
                    bytes: 0,
                    elapsed: Duration::ZERO,
                    exit: Exit::Code(1),
                });
            }
        }
        let mut acted = match Arm::of(&call.name) {
            Some(Arm::Bash) => self.bash(&call.arguments),
            Some(Arm::Skill) => self.skill(&call.arguments, loaded),
            Some(Arm::OpenInBrowser) => self.open(&call.arguments),
            None => {
                let other = call.name.as_str();
                let mut named = vec![BASH, SKILL];
                if self.opener.is_some() {
                    named.push(OPEN_IN_BROWSER);
                }
                Err(SecretSet::default().redact(format!(
                    "this run cannot run `{other}`: its tools are {}",
                    listed(&named)
                )))
            }
        }?;
        acted.original_text = acted
            .original_text
            .map(|text| self.secrets.redact(text).to_string());
        acted.text = self.secrets.redact(acted.text).to_string();
        Ok(acted)
    }
}

fn listed(names: &[&str]) -> String {
    let quoted: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
    match quoted.split_last() {
        Some((last, held)) => match held.is_empty() {
            true => last.clone(),
            false => format!("{} and {last}", held.join(", ")),
        },
        None => String::new(),
    }
}

fn held(catalog: &Catalog) -> String {
    let names: Vec<String> = catalog
        .skills()
        .iter()
        .filter(|skill| skill.model_invocable())
        .map(|skill| format!("`{}`", skill.name))
        .collect();
    if names.is_empty() {
        return String::from("no skill at all");
    }
    names.join(", ")
}

fn name_of(arguments: &str) -> Option<String> {
    let arguments: Value = serde_json::from_str(arguments).ok()?;
    let name = arguments.get("name")?.as_str()?;
    Some(name.to_owned())
}

fn command_of(arguments: &str) -> Option<String> {
    let arguments: Value = serde_json::from_str(arguments).ok()?;
    let command = arguments.get("command")?.as_str()?;
    Some(command.to_owned())
}

fn rendered(outcome: &Outcome) -> String {
    if let Some(job) = &outcome.promoted {
        return format!(
            "promoted; not finished; log: {}; {} bytes written\noutput preview:\n{}",
            job.path.display(),
            job.bytes,
            String::from_utf8_lossy(&std::fs::read(job.path.join("tail")).unwrap_or_default())
                .chars()
                .take(256)
                .collect::<String>()
        );
    }
    let mut text = outcome.stdout.clone();
    text.push_str(&outcome.stderr);
    text
}

fn exit_of(outcome: &Outcome) -> Exit {
    if outcome.promoted.is_some() {
        return Exit::Promoted;
    }
    if outcome.cancelled {
        return Exit::Cancelled;
    }
    if outcome.timed_out {
        return Exit::TimedOut;
    }
    match outcome.code {
        Some(code) => Exit::Code(code),
        None => Exit::Signalled,
    }
}
