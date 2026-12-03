use std::io::Read;
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use clap::Parser;

use sindri::composer::{Composer, Key, Outcome, Prompt};
use sindri::graphics::CellSize;
use sindri::ink::{Ink, Look};
use sindri::ledger::Boot;
use sindri::palette::Palette;
use sindri_core::first_run::FirstRun;
use sindri_core::policy::Enforcement;
use sindri_core::records::Entry;
use sindri_core::redact::SecretSet;
use sindri_core::run::Stop;
use sindri_core::wire::Wire;

use crate::term::Terminal;
use crate::term::pty::Pty;

use super::*;

#[test]
fn a_copy_leaves_the_terminal_by_osc_52_and_asks_no_clipboard_utility() {
    let stage = Stage::open();
    let view = View::of(
        Capabilities::probed(
            &std::collections::BTreeMap::from([(
                String::from("TERM"),
                String::from("xterm-kitty"),
            )]),
            &sindri::capability::Answers::silent(),
            false,
        )
        .0,
        Facts::default().asked(),
        Transcript::of(vec![Entry::Assistant {
            turn: 1,
            text: SecretSet::default().redact("read the transcript"),
        }]),
    );

    let environment = std::collections::BTreeMap::new();
    let mut live = stage.launch(view, Config::default(), &environment);

    live.paint().expect("frame");
    let band = live.painted.layout().unwrap().transcript;
    let start = sindri::mark::Cell::new(band.y, band.x + 2);
    let end = sindri::mark::Cell::new(band.y, band.x + 20);
    live.answer(Event::Pointer(sindri::pointer::Pointer::Press(start)))
        .unwrap();
    let ended = live
        .answer(Event::Pointer(sindri::pointer::Pointer::Release(end)))
        .unwrap();

    assert!(ended.is_none(), "a copy is not the key that quits");
    let drawn = stage.drawn();
    let sequence = crate::osc::copy("read the transcript");
    assert!(
        drawn.contains(std::str::from_utf8(&sequence).expect("a printable sequence")),
        "the words left as OSC 52 and as nothing else: {drawn:?}"
    );
}

fn config_home(
    text: &str,
) -> (
    tempfile::TempDir,
    std::collections::BTreeMap<String, String>,
) {
    let home = tempfile::tempdir().expect("a temp dir");
    let directory = home.path().join("sindri");
    std::fs::create_dir_all(&directory).expect("the sindri directory");
    std::fs::write(directory.join("config.toml"), text).expect("the config file");
    let environment = [(
        String::from("XDG_CONFIG_HOME"),
        home.path().display().to_string(),
    )]
    .into_iter()
    .collect();
    (home, environment)
}

#[test]
fn the_harness_resolves_the_config_a_launch_runs_on() {
    let (_home, mut environment) =
        config_home("provider = \"anthropic\"\nmodel = \"claude-sonnet-4-5\"\n");
    environment.insert(
        String::from("ANTHROPIC_API_KEY"),
        String::from("sk-ant-the-wires-own"),
    );
    let stage = Stage::open();

    assert_eq!(
        stage.config(&environment).api_key.as_deref(),
        Some("sk-ant-the-wires-own"),
        "a screen test resolves through the door a launch uses, so it cannot pass on a config \
         production never builds"
    );
}

struct Stage {
    pty: Pty,
    terminal: Terminal,
    cli: Cli,
    /// What the terminal has been handed so far, read off the master by a thread of this stage's
    /// own: a pty nobody reads holds a few kilobytes and stops the paint that outgrows them.
    drawn: Arc<Mutex<Vec<u8>>>,
}

impl Stage {
    fn open() -> Stage {
        let pty = Pty::open();
        let terminal =
            Terminal::pair(pty.slave.as_fd(), pty.slave.as_fd()).expect("a terminal to write to");
        let drawn = Arc::new(Mutex::new(Vec::new()));
        let landing = Arc::clone(&drawn);
        let mut master = pty
            .master
            .try_clone()
            .expect("a second handle on the terminal");
        std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            while let Ok(count) = master.read(&mut buffer) {
                if count == 0 {
                    return;
                }
                landing
                    .lock()
                    .expect("the frame")
                    .extend_from_slice(&buffer[..count]);
            }
        });
        Stage {
            pty,
            terminal,
            cli: Cli::parse_from(["sindri"]),
            drawn,
        }
    }

    fn config(&self, environment: &impl Environment) -> Config {
        FirstRun::resolve(environment, self.cli.flags())
            .expect("a config")
            .config()
            .clone()
    }

    fn launch<'a>(
        &'a self,
        view: View,
        config: Config,
        environment: &'a dyn Environment,
    ) -> Loop<'a> {
        self.told_in(view, config, environment, false).0
    }

    fn launch_woken<'a>(
        &'a self,
        view: View,
        config: Config,
        environment: &'a dyn Environment,
    ) -> (Loop<'a>, Arc<Wake>) {
        self.told_in(view, config, environment, false)
    }

    fn launch_in_a_window<'a>(
        &'a self,
        view: View,
        config: Config,
        environment: &'a dyn Environment,
    ) -> Loop<'a> {
        self.told_in(view, config, environment, true).0
    }

    fn drawn(&self) -> String {
        let mut waited = self.drawn.lock().expect("the frame").len();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let now = self.drawn.lock().expect("the frame").len();
            if now == waited {
                return String::from_utf8_lossy(&self.drawn.lock().expect("the frame"))
                    .into_owned();
            }
            waited = now;
        }
    }

    fn told_in<'a>(
        &'a self,
        view: View,
        config: Config,
        environment: &'a dyn Environment,
        carries: bool,
    ) -> (Loop<'a>, Arc<Wake>) {
        let wake = Arc::new(Wake::open().expect("a wake"));
        let telling = Window::new(
            self.pty
                .slave
                .try_clone()
                .expect("a second handle on the terminal"),
            config.tells_status(),
            std::path::Path::new("/work/sindri"),
            carries,
        );
        struct WithHome<'a>(&'a dyn Environment);
        impl Environment for WithHome<'_> {
            fn var(&self, name: &str) -> Option<String> {
                self.0
                    .var(name)
                    .or_else(|| (name == "HOME").then(|| "/nonexistent".to_owned()))
            }
        }
        let live = Loop::new(
            &self.terminal,
            &self.cli,
            config.clone(),
            sindri_core::first_run::FirstRun::resolve(&WithHome(environment), config)
                .expect("prepared facts"),
            environment,
            view,
            telling,
            Arc::clone(&wake),
        )
        .expect("a launch");
        (live, wake)
    }
}

fn walk_to(view: &mut View, key: &str) {
    for _ in 0..sindri_core::config::Config::SCHEMA.len() {
        let row = view
            .settings()
            .rows()
            .nth(view.settings().current())
            .map(|(name, _)| name);
        if row == Some(key) {
            return;
        }
        view.key(Key::Down);
    }
    panic!("{key} is a key of the schema, so the screen has a row for it");
}

#[test]
fn enter_at_the_settings_modal_writes_the_file_and_the_next_prompt_runs_on_it() {
    let (home, environment) = config_home("# mine\nmodel = \"old-model\"\n");
    let path = home.path().join("sindri").join("config.toml");
    let stage = Stage::open();
    let config = stage.config(&environment);
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().asked(),
        Transcript::none(),
    );
    view.open_settings(&config);

    walk_to(&mut view, "model");
    view.key(Key::Enter);
    view.key(Key::Clear);
    view.key(Key::Clear);
    for glyph in "new-model".chars() {
        view.key(Key::Char(glyph));
    }
    view.key(Key::Enter);
    while view.settings().current() < Config::SCHEMA.len() {
        view.key(Key::Down);
    }
    let mut live = stage.launch(view, config, &environment);

    let ended = live
        .answer(Event::Key(Key::Enter))
        .expect("the write is made");

    assert!(ended.is_none(), "a write is not the key that quits");
    assert_eq!(
        std::fs::read_to_string(&path).expect("the file the write landed in"),
        "# mine\nmodel = \"new-model\"\n",
        "Enter writes at once, and only the row the reader touched: the comment is the \
         byte it was"
    );
    assert_eq!(
        live.mode(),
        sindri::keys::Mode::Composer,
        "and the visit is over, so the draft has the keys again"
    );
    assert_eq!(
        live.config().model.as_deref(),
        Some("new-model"),
        "the launch's config is resolved again from what the visit wrote, so the next \
         prompt — the run `send` starts from this very value — runs on it"
    );
}

#[test]
fn a_settings_value_the_schema_refuses_names_its_row_and_writes_nothing() {
    let (home, environment) = config_home("model = \"old-model\"\n");
    let path = home.path().join("sindri").join("config.toml");
    let stage = Stage::open();
    let config = stage.config(&environment);
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().asked(),
        Transcript::none(),
    );
    view.open_settings(&config);

    walk_to(&mut view, "context_window");
    view.key(Key::Enter);
    view.key(Key::Char('0'));
    let mut live = stage.launch(view, config, &environment);

    let ended = live
        .answer(Event::Key(Key::Enter))
        .expect("the refusal is drawn");

    assert!(
        ended.is_none(),
        "a value the schema refuses is a row on the frame, and not the end of the launch"
    );
    let refusal = live
        .refusal()
        .unwrap_or_else(|| panic!("the settings screen says why the value will not do"));
    assert!(
        refusal.contains("context_window"),
        "the refusal names the row a reader has to go and fix, and it says: {refusal}"
    );
    assert_eq!(
        std::fs::read_to_string(&path).expect("the file the write landed in"),
        "model = \"old-model\"\n",
        "and nothing is written at all"
    );
}

const FRAME: (u16, u16) = (120, 40);

fn railed(config: &Config) -> View {
    let boot = Boot {
        wire: Some(Wire::Anthropic),
        model: Some(String::from("claude-sonnet-4-6")),
        workspace: PathBuf::from("/work/sindri"),
        branch: None,
        enforcement: Enforcement::Bubblewrap,
    };
    View::of(
        crate::caps::pictured().faced(config.draws_face()),
        Facts::boot(boot, None),
        Transcript::none(),
    )
}

fn painted(view: &mut View) -> ratatui::buffer::Buffer {
    painted_and_told(view).0
}

fn painted_and_told(view: &mut View) -> (ratatui::buffer::Buffer, Painted) {
    let (cols, rows) = FRAME;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, rows))
        .expect("a headless screen of that size");
    let mut told = Painted::none();
    let frame = terminal
        .draw(|frame| {
            told = view.paint(frame.area(), frame.buffer_mut());
        })
        .expect("the frame is painted")
        .buffer
        .clone();
    (frame, told)
}

fn draws_the_face(view: &mut View) -> bool {
    painted_and_told(view).1.face().is_some()
}

#[test]
fn a_launch_opens_on_the_face_unless_its_config_turns_it_off() {
    for (face, drawn) in [(None, true), (Some(true), true), (Some(false), false)] {
        let config = Config {
            face,
            ..Config::default()
        };

        assert_eq!(
            draws_the_face(&mut railed(&config)),
            drawn,
            "a config holding face = {face:?} is drawn {drawn} on the frame a launch opens on"
        );
    }
}

#[test]
fn a_settings_visit_that_turns_the_face_off_repaints_the_frame_it_leaves_without_one() {
    let (home, environment) = config_home("face = true\n");
    let path = home.path().join("sindri").join("config.toml");
    let stage = Stage::open();
    let config = stage.config(&environment);
    let mut view = railed(&config);
    assert!(
        draws_the_face(&mut view),
        "the frame the visit is opened from draws the face the file speaks for"
    );

    view.open_settings(&config);
    walk_to(&mut view, "face");
    view.key(Key::Char(' '));
    while view.settings().current() < Config::SCHEMA.len() {
        view.key(Key::Down);
    }
    let mut live = stage.launch(view, config, &environment);

    let ended = live
        .answer(Event::Key(Key::Enter))
        .expect("the write is made");

    assert!(ended.is_none(), "a write is not the key that quits");
    assert_eq!(
        std::fs::read_to_string(&path).expect("the file the write landed in"),
        "face = false\n",
        "the row the reader flipped is the only line the write touches"
    );
    assert_eq!(
        live.mode(),
        sindri::keys::Mode::Composer,
        "and the visit is over, so the draft has the keys again"
    );
    assert!(
        !live.draws_the_face(),
        "the frame the visit leaves reserves no band for a face it will not draw"
    );
}

impl Loop<'_> {
    fn mode(&self) -> sindri::keys::Mode {
        self.view.mode()
    }

    fn config(&self) -> &Config {
        &self.config
    }

    fn draft(&self) -> &str {
        self.view.composer().text()
    }

    fn queued(&self) -> usize {
        self.view.queue().len()
    }

    fn dequeue(&mut self) -> Option<Prompt> {
        self.view.dequeue()
    }

    fn refusal(&self) -> Option<&str> {
        self.view.settings().refusal()
    }

    fn draws_the_face(&mut self) -> bool {
        draws_the_face(&mut self.view)
    }

    fn lit(&mut self, palette: &Palette) -> Vec<(u16, u16)> {
        let (frame, told) = painted_and_told(&mut self.view);
        let Some(head) = told.layout().map(|laid| laid.composer.y) else {
            return Vec::new();
        };
        let area = frame.area;
        (area.x..area.right())
            .map(|x| (x, head))
            .filter(|at| {
                frame.cell(*at).is_some_and(|cell| {
                    cell.symbol() == "\u{2501}"
                        && Look::of(cell, palette) == Some(Look::plain(Ink::Accent))
                })
            })
            .collect()
    }

    fn looks(&mut self, palette: &Palette, at: &[(u16, u16)]) -> Vec<Option<Look>> {
        let frame = painted(&mut self.view);
        at.iter()
            .map(|cell| frame.cell(*cell).and_then(|cell| Look::of(cell, palette)))
            .collect()
    }
}

fn sequences(written: &str) -> Vec<&str> {
    written
        .split("\x1b]")
        .filter_map(|rest| rest.split_once("\x1b\\").map(|(payload, _)| payload))
        .collect()
}

fn prompt_of(text: &str) -> Prompt {
    let mut composer = Composer::new();
    composer.paste(text);
    match composer.key(Key::Enter) {
        Outcome::Send(prompt) => prompt,
        other => panic!("a draft should have been sent, and {other:?} came instead"),
    }
}

#[test]
fn a_run_that_cannot_start_leaves_its_row_and_the_draft_and_never_ends_the_launch() {
    let stage = Stage::open();
    let root = tempfile::tempdir().expect("a temp workspace");
    let mut view = View::of(
        Capabilities::default(),
        Facts::default()
            .asked()
            .working(root.path().to_path_buf(), None),
        Transcript::none(),
    );
    view.paste("why does the retry test fail");
    let environment = std::collections::BTreeMap::new();
    let mut live = stage.launch(view, Config::default(), &environment);

    let ended = live
        .answer(Event::Key(Key::Enter))
        .expect("the refusal is drawn");

    assert!(
        ended.is_none(),
        "a run that could not start is a row in the frame, and not the end of the launch"
    );
    let drawn = stage.drawn();
    let refusal = drawn
        .find("a run needs a provider and a model")
        .unwrap_or_else(|| panic!("the frame carries the refusal's own words: {drawn:?}"));
    let recalled = drawn
        .rfind("why does the retry test fail")
        .unwrap_or_else(|| panic!("the draft that asked is the reader's again: {drawn:?}"));
    assert!(
        refusal < recalled,
        "the draft stands below the refusal it asked with, in the composer it came from: {drawn:?}"
    );
}

#[test]
fn a_pass_with_no_run_in_flight_lands_nothing_and_ends_nothing() {
    let stage = Stage::open();
    let environment = std::collections::BTreeMap::new();
    let mut live = stage.launch(
        View::of(
            Capabilities::default(),
            Facts::default().asked(),
            Transcript::none(),
        ),
        Config::default(),
        &environment,
    );

    let ended = live
        .take()
        .expect("a pass with nothing to land is no failure");

    assert!(
        !ended,
        "a pass with no run in flight ends no run and resumes"
    );
}

#[test]
fn a_refused_prompt_out_of_the_queue_is_the_draft_again_and_the_launch_stands() {
    let stage = Stage::open();
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().asked(),
        Transcript::none(),
    );
    view.enqueue(prompt_of("run the test that failed and read it"));
    view.enqueue(prompt_of("then the fmt check"));
    let environment = std::collections::BTreeMap::new();
    let mut live = stage.launch(view, Config::default(), &environment);

    live.resume().expect("the refusal is drawn");

    assert_eq!(
        live.queued(),
        1,
        "the prompt behind the one that could not run waits there still"
    );
    assert_eq!(
        live.draft(),
        "run the test that failed and read it",
        "and the words it was asked with are the reader's draft again, to send or to change"
    );
    let drawn = stage.drawn();
    assert!(
        drawn.contains("a run needs a provider and a model"),
        "the frame carries the refusal's own words: {drawn:?}"
    );
}

#[test]
fn a_refused_prompt_waits_in_the_queue_again_while_the_reader_has_a_draft_of_their_own() {
    let stage = Stage::open();
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().asked(),
        Transcript::none(),
    );
    view.enqueue(prompt_of("run the test that failed and read it"));
    view.enqueue(prompt_of("then the fmt check"));
    view.paste("and then the release check");
    let environment = std::collections::BTreeMap::new();
    let mut live = stage.launch(view, Config::default(), &environment);

    live.resume().expect("the refusal is drawn");

    assert_eq!(
        live.draft(),
        "and then the release check",
        "a draft the reader has typed since is theirs, and no refusal takes it"
    );
    assert_eq!(
        live.queued(),
        2,
        "so the prompt that could not run waits in the queue again rather than nowhere"
    );
    assert_eq!(
        live.dequeue().as_ref().map(Prompt::text),
        Some("then the fmt check"),
        "behind the prompt it was queued behind"
    );
    assert_eq!(
        live.dequeue().as_ref().map(Prompt::text),
        Some("run the test that failed and read it"),
        "and ahead of nothing it has lost"
    );
    let drawn = stage.drawn();
    assert!(
        drawn.contains("a run needs a provider and a model"),
        "the frame carries the refusal's own words: {drawn:?}"
    );
}

#[test]
fn a_quit_typed_before_the_first_frame_is_answered_by_the_loop() {
    let stage = Stage::open();
    let environment = std::collections::BTreeMap::new();
    let mut live = stage.launch(
        View::of(
            Capabilities::default(),
            Facts::default().asked(),
            Transcript::none(),
        ),
        Config::default(),
        &environment,
    );

    let ended = live.keys(b"\x11").expect("the quit is answered");

    assert!(
        matches!(ended, Ending::Quit),
        "a quit typed before the first frame is the ending the loop hands back"
    );
}

#[test]
fn a_cancel_raised_with_no_key_typed_and_no_run_live_ends_the_launch() {
    let stage = Stage::open();
    let environment = std::collections::BTreeMap::new();
    let (mut live, wake) = stage.launch_woken(
        View::of(
            Capabilities::default(),
            Facts::default().asked(),
            Transcript::none(),
        ),
        Config::default(),
        &environment,
    );

    wake.raise(Causes::CANCEL);
    let ended = live.keys(b"").expect("the cancel is answered");

    assert!(
        matches!(ended, Ending::Cancelled),
        "an outside `SIGINT` with nothing in flight is the ending the loop hands back"
    );
}

#[test]
fn a_cancel_whose_byte_a_drain_took_is_read_on_a_pass_a_landed_report_wakes() {
    let stage = Stage::open();
    let environment = std::collections::BTreeMap::new();
    let (mut live, wake) = stage.launch_woken(
        View::of(
            Capabilities::default(),
            Facts::default().asked(),
            Transcript::none(),
        ),
        Config::default(),
        &environment,
    );

    wake.raise(Causes::CANCEL);
    wake.drain();
    wake.ping();

    let ended = live.keys(b"").expect("the cancel is answered");

    assert!(
        matches!(ended, Ending::Cancelled),
        "the report's byte is the only one left, and the cancel it no longer stood for is read \
         on the pass that byte wakes"
    );
}

#[test]
fn a_window_change_at_the_wait_paints_the_frame_it_woke_for_and_no_ending_of_its_own() {
    let stage = Stage::open();
    let environment = std::collections::BTreeMap::new();
    let (mut live, wake) = stage.launch_woken(
        View::of(
            Capabilities::default(),
            Facts::default().asked(),
            Transcript::none(),
        ),
        Config::default(),
        &environment,
    );

    wake.raise(Causes::RESIZE);
    let later = Arc::clone(&wake);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        later.raise(Causes::CANCEL);
    });

    let ended = live.keys(b"").expect("the cancel is answered");

    assert!(
        matches!(ended, Ending::Cancelled),
        "the window change raises no ending of its own: the cancel behind it is the launch's"
    );
    assert!(
        !stage.drawn().is_empty(),
        "the window changed while the loop waited, so a frame was painted for it"
    );
}

#[test]
fn a_window_that_crossed_to_another_cell_is_painted_at_it_and_the_cell_is_never_asked_for() {
    let stage = Stage::open();
    let environment = std::collections::BTreeMap::new();
    let (mut live, wake) = stage.launch_woken(
        View::of(
            Capabilities::default(),
            Facts::default().asked(),
            Transcript::none(),
        ),
        Config::default(),
        &environment,
    );
    live.paint().expect("the first frame is painted");
    assert_eq!(
        live.view.capabilities().cell(),
        CellSize::NOMINAL,
        "a terminal that reports no pixels keeps the cell it was given"
    );

    stage.pty.resize(80, 24, 1600, 960);
    wake.raise(Causes::RESIZE);
    let later = Arc::clone(&wake);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        later.raise(Causes::CANCEL);
    });

    let ended = live.keys(b"").expect("the cancel is answered");
    assert!(
        matches!(ended, Ending::Cancelled),
        "the launch is ended by the cancel raised behind the window change"
    );
    assert_eq!(
        live.view.capabilities().cell(),
        CellSize::new(20, 40),
        "the frame a pass woken for the window is drawn at the cell the kernel reports"
    );

    live.paint().expect("a second frame is painted");
    assert_eq!(
        live.view.capabilities().cell(),
        CellSize::new(20, 40),
        "and a pass drawn on the same window leaves the cell where it was"
    );
    assert!(
        !stage.drawn().contains("\u{1b}[16t"),
        "no pass puts the cell question to the terminal: the kernel's own report is the whole of it"
    );
}

#[test]
fn a_focus_report_recedes_the_frame_and_the_stop_nobody_watched_raises_the_notification() {
    let stage = Stage::open();
    let environment = std::collections::BTreeMap::new();
    let palette = Palette::TRUECOLOR;
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().running(),
        Transcript::none(),
    );
    view.paste("the draft the composer band is drawn from");
    let mut live = stage.launch_in_a_window(view, Config::default(), &environment);
    let lit = live.lit(&palette);
    assert!(
        !lit.is_empty(),
        "the band that takes the keys walks its pulse in the accent edge while the reader is \
         read: {lit:?}"
    );

    live.answer(Event::Focus(false))
        .expect("the report is answered");
    let away = live.looks(&palette, &lit);
    assert!(
        away.iter().all(|look| *look == Some(palette.dim_edge())),
        "every cell of the row that pulse walks recedes to the dim edge while nobody is \
         looking: {away:?}"
    );

    live.answer(Event::Focus(true)).expect("the reader is back");
    assert_eq!(
        live.lit(&palette),
        lit,
        "and the accent edge returns to the cells it left once the terminal says the reader is \
         back"
    );

    let ended = live
        .answer(Event::Focus(false))
        .expect("the report is answered");
    assert!(ended.is_none(), "a focus report never ends the launch");
    live.told(Told::Stopped {
        turn: 1,
        stop: Stop::Final,
    })
    .expect("the run's ending is told");
    let drawn = stage.drawn();
    let said = sequences(&drawn);
    assert!(
        said.iter().any(|payload| payload.starts_with("9;sindri: ")),
        "a run that ends while the report says nobody is reading raises the notification: {said:?}"
    );
}

#[test]
fn launch_worker_shares_frontend_skill_owner_before_facts_and_after_relaunch() {
    use sindri_core::run::Loaded;
    use sindri_core::skills::Catalog;
    let root = tempfile::tempdir().unwrap();
    let skill = root.path().join(".agents/skills/human");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: human\ndescription: exact\ndisable-model-invocation: true\n---\nEXACT_FRONTEND_SNAPSHOT\n").unwrap();
    let catalog = Catalog::discover(root.path(), None);
    let owner = Loaded::default();
    owner.activate(catalog.get("human").unwrap());
    let config = Config {
        provider: Some(Wire::Anthropic),
        model: Some("claude-sonnet-4-6".into()),
        api_key: Some("test-key".into()),
        ..Config::default()
    };
    let environment = std::collections::BTreeMap::from([
        ("HOME".into(), root.path().display().to_string()),
        ("XDG_STATE_HOME".into(), root.path().display().to_string()),
    ]);
    let first = FirstRun::resolve(&environment, config.clone()).unwrap();
    for _ in 0..2 {
        let launch = first
            .open(
                &Machine::new(&environment, root.path().join("bwrap")),
                &config,
                Cli::parse_from(["sindri", "--yolo-unsafe"]).enforcement(),
                FrontEnd::Terminal,
                None,
            )
            .unwrap_or_else(|r| panic!("{}", r.message()))
            .with_loaded(owner.clone());
        assert!(launch.loaded().protected()[0].contains("EXACT_FRONTEND_SNAPSHOT"));
        let worker = launch.loaded().scoped();
        owner.clear();
        worker.activate(catalog.get("human").unwrap());
        assert!(owner.protected().is_empty());
        owner.activate(catalog.get("human").unwrap());
    }
}

#[test]
fn new_before_first_facts_clears_the_worker_owner_without_delayed_resurrection() {
    let root = tempfile::tempdir().unwrap();
    let skill = root.path().join(".agents/skills/human");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: human\ndescription: exact\ndisable-model-invocation: true\n---\nEXACT_SCHEDULING_SNAPSHOT\n").unwrap();
    let environment = std::collections::BTreeMap::from([
        ("HOME".into(), root.path().display().to_string()),
        ("XDG_STATE_HOME".into(), root.path().display().to_string()),
    ]);
    let config = Config {
        provider: Some(Wire::Anthropic),
        model: Some("claude-sonnet-4-6".into()),
        api_key: Some("test-key".into()),
        base_url: Some("http://127.0.0.1:1".into()),
        ..Config::default()
    };
    let mut stage = Stage::open();
    stage.cli = Cli::parse_from(["sindri", "--yolo-unsafe"]);
    let view = View::of(
        Capabilities::default(),
        Facts::default().working(root.path().to_path_buf(), None),
        Transcript::none(),
    );
    let opened = FirstRun::resolve(&environment, config.clone())
        .unwrap()
        .open(
            &Machine::new(&environment, root.path().join("bwrap")),
            &config,
            stage.cli.enforcement(),
            FrontEnd::Terminal,
            None,
        )
        .unwrap_or_else(|r| panic!("{}", r.message()));
    let mut live = stage.launch(view, config, &environment);
    live.launch = Some(opened);
    live.answer(Event::Paste("/human".into())).unwrap();
    live.answer(Event::Key(Key::Enter)).unwrap();
    live.answer(Event::Key(Key::Enter)).unwrap();
    assert!(live.view.facts().loaded().protected()[0].contains("EXACT_SCHEDULING_SNAPSHOT"));
    let stale = live.view.facts().loaded().scoped();
    assert!(live.running.is_some(), "{}", stage.drawn());
    assert!(
        live.running
            .as_ref()
            .unwrap()
            .finished_within(Duration::from_secs(10))
    );
    live.answer(Event::Paste("/new".into())).unwrap();
    live.answer(Event::Key(Key::Enter)).unwrap();
    let catalog = sindri_core::skills::Catalog::discover(root.path(), None);
    stale.activate(catalog.get("human").unwrap());
    live.take().unwrap();
    assert!(live.view.facts().loaded().protected().is_empty());
    assert!(live.view.facts().loaded().names().is_empty());
    assert!(
        live.launch
            .as_ref()
            .unwrap()
            .loaded()
            .protected()
            .is_empty()
    );
    live.answer(Event::Paste("/human".into())).unwrap();
    live.answer(Event::Key(Key::Enter)).unwrap();
    live.answer(Event::Key(Key::Enter)).unwrap();
    assert!(live.view.facts().loaded().protected()[0].contains("EXACT_SCHEDULING_SNAPSHOT"));
    live.ending();
}

#[test]
fn idle_job_wake_coalesces_failures_and_never_retries_attempted_completions() {
    use sindri_core::config::JobCompletionWake::{All, FailuresOnly, Off};
    let completion = |id: &str, exit, signal| sindri_core::bash::Completion {
        id: id.into(),
        path: std::path::PathBuf::new(),
        exit,
        signal,
        text: String::new(),
    };
    let mut pending = vec![completion("success", Some(0), None)];
    let mut attempted = std::collections::BTreeSet::new();
    assert!(!super::job_wake_due(Off, &pending, &attempted));
    assert!(!super::job_wake_due(FailuresOnly, &pending, &attempted));
    assert!(super::job_wake_due(All, &pending, &attempted));
    pending.extend([
        completion("failure", Some(1), None),
        completion("signal", None, Some(9)),
        completion("unknown", None, None),
    ]);
    assert!(super::job_wake_due(FailuresOnly, &pending, &attempted));
    attempted.extend(pending.iter().map(|job| job.id.clone()));
    assert!(!super::job_wake_due(All, &pending, &attempted));
    pending.push(completion("later", Some(2), None));
    assert!(super::job_wake_due(FailuresOnly, &pending, &attempted));
    assert!(!super::job_wake_due(Off, &pending, &attempted));
}

#[test]
fn idle_failures_only_wakes_for_a_failure_prioritized_ahead_of_successes() {
    use sindri_core::config::JobCompletionWake;
    let pending = (0..16)
        .map(|id| sindri_core::bash::Completion {
            id: id.to_string(),
            path: std::path::PathBuf::new(),
            exit: Some(if id == 0 { 3 } else { 0 }),
            signal: None,
            text: String::new(),
        })
        .collect::<Vec<_>>();
    assert!(super::job_wake_due(
        JobCompletionWake::FailuresOnly,
        &pending,
        &std::collections::BTreeSet::new(),
    ));
}
