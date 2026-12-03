use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use sindri::capability::Capabilities;
use sindri::composer::{Key, Outcome};
use sindri::facts::Facts;
use sindri::keys::Mode;
use sindri::settings::Settings;
use sindri::view::{Transcript, View};
use sindri_core::config::{Config, MODE, Touched};
use sindri_core::first_run::FirstRun;
use tempfile::TempDir;

const HAND_WRITTEN: &str = "\
# My settings, and my notes on them. The comments are the point.
status = false   # OSC 7501 reporting, off until I trust it

# The gateway moved last spring; this is where it went.
base_url = \"https://gateway.test/v1\"
# swapped a few times a week
model = \"old-model\"  # note beside it
max_turns = 250

thinking = true
";

fn home(text: &str) -> TempDir {
    let home = tempfile::tempdir().expect("a temp dir");
    let directory = home.path().join("sindri");
    std::fs::create_dir_all(&directory).expect("the sindri directory");
    std::fs::write(directory.join("config.toml"), text).expect("the config file");
    home
}

fn file_in(home: &TempDir) -> PathBuf {
    home.path().join("sindri").join("config.toml")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).expect("a readable config")
}

fn environment(home: &TempDir) -> BTreeMap<String, String> {
    [(
        String::from("XDG_CONFIG_HOME"),
        home.path().display().to_string(),
    )]
    .into_iter()
    .collect()
}

fn resolved(home: &TempDir) -> Config {
    Config::resolve(&environment(home), Config::default()).expect("a config that resolves")
}

fn opened(home: &TempDir) -> View {
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().asked(),
        Transcript::none(),
    );
    view.open_settings(&resolved(home));
    view
}

fn walk_to(view: &mut View, key: &str) {
    for _ in 0..Config::SCHEMA.len() {
        if row_key(view.settings()) == Some(key) {
            return;
        }
        view.key(Key::Down);
    }
    panic!("{key} is a key of the schema, so the screen has a row for it");
}

fn row_key(settings: &Settings) -> Option<&'static str> {
    settings.rows().nth(settings.current()).map(|(key, _)| key)
}

fn shown(view: &View, key: &str) -> String {
    view.settings()
        .rows()
        .find(|(name, _)| *name == key)
        .map(|(_, text)| text.to_owned())
        .unwrap_or_else(|| panic!("the screen has a row for {key}"))
}

fn type_into(view: &mut View, text: &str) {
    if !view.settings().editing() {
        view.key(Key::Enter);
        if row_key(view.settings()) == Some("model") {
            view.key(Key::Clear);
        }
    }
    for glyph in text.chars() {
        view.key(Key::Char(glyph));
    }
}

fn entered(view: &mut View) -> Touched {
    if view.settings().editing() {
        view.key(Key::Enter);
    }
    while view.settings().current() < view.settings().rows().count() {
        view.key(Key::Down);
    }
    match view.key(Key::Enter) {
        Outcome::Save(touched) => touched,
        other => panic!("Enter should have asked for a write, and {other:?} came instead"),
    }
}

#[test]
fn enter_writes_the_one_row_a_reader_touched_and_every_other_byte_survives() {
    let home = home(HAND_WRITTEN);
    let path = file_in(&home);
    let mut view = opened(&home);
    walk_to(&mut view, "model");
    view.key(Key::Clear);
    type_into(&mut view, "new-model");

    let touched = entered(&mut view);
    FirstRun::resolve(&environment(&home), Config::default())
        .unwrap()
        .persist(&environment(&home), &touched, Config::default())
        .expect("the write lands");
    view.saved();

    assert_eq!(
        read(&path),
        HAND_WRITTEN.replace("model = \"old-model\"", "model = \"new-model\""),
        "a visit that wrote into one row writes one line: the comments, the blank line and \
         every key nobody reached are the bytes they were"
    );
    assert_eq!(
        std::fs::metadata(&path)
            .expect("a file to stat")
            .permissions()
            .mode()
            & 0o777,
        MODE,
        "one of the keys a visit can write is a secret, so the file is owner-only"
    );
    assert_eq!(
        view.mode(),
        Mode::Composer,
        "and the visit is over: Enter closes the screen it wrote from"
    );
}

#[test]
fn enter_writes_at_once_and_the_next_prompt_runs_on_the_value_it_wrote() {
    let home = home(HAND_WRITTEN);
    let mut view = opened(&home);
    walk_to(&mut view, "model");
    view.key(Key::Clear);
    type_into(&mut view, "claude-sonnet-4-5");

    let touched = entered(&mut view);
    let fresh = FirstRun::resolve(&environment(&home), Config::default())
        .unwrap()
        .persist(&environment(&home), &touched, Config::default())
        .expect("the write lands");

    assert_eq!(
        fresh.model.as_deref(),
        Some("claude-sonnet-4-5"),
        "the config the next prompt is handed is resolved again from the file the visit \
         wrote, so it runs on what the visit left and not on what the launch was handed"
    );
    assert_eq!(
        resolved(&home).model.as_deref(),
        Some("claude-sonnet-4-5"),
        "and any later launch resolves to the same value"
    );
}

#[test]
fn a_save_keeps_the_credential_the_wire_its_own_variable_gave_the_launch() {
    let home = home("provider = \"anthropic\"\nmodel = \"old-model\"\n");
    let mut environment = environment(&home);
    environment.insert(
        String::from("ANTHROPIC_API_KEY"),
        String::from("sk-ant-from-the-wires-variable"),
    );
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().asked(),
        Transcript::none(),
    );
    view.open_settings(&Config::resolve(&environment, Config::default()).expect("a config"));
    walk_to(&mut view, "model");
    view.key(Key::Clear);
    type_into(&mut view, "claude-sonnet-4-5");

    let touched = entered(&mut view);
    let fresh = FirstRun::resolve(&environment, Config::default())
        .unwrap()
        .persist(&environment, &touched, Config::default())
        .expect("the write lands");

    assert_eq!(
        fresh.api_key.as_deref(),
        Some("sk-ant-from-the-wires-variable"),
        "the config a prompt after a save runs on is resolved the way the launch resolved it, so \
         the credential its wire's own variable holds is still there: a launch that lost it could \
         run no prompt at all"
    );
}

#[test]
fn apply_without_changes_neither_writes_nor_closes_the_card() {
    let home = home(HAND_WRITTEN);
    let path = file_in(&home);
    let mut view = opened(&home);
    walk_to(&mut view, "max_turns");
    while view.settings().current() < view.settings().rows().count() {
        view.key(Key::Down);
    }

    assert_eq!(
        view.key(Key::Enter),
        Outcome::Unchanged,
        "Apply is disabled when nothing changed"
    );
    assert_eq!(view.mode(), Mode::Settings);
    assert_eq!(read(&path), HAND_WRITTEN, "the file is the file it was");
}

#[test]
fn escape_discards_everything_a_reader_typed() {
    let home = home(HAND_WRITTEN);
    let path = file_in(&home);
    let mut view = opened(&home);
    walk_to(&mut view, "model");
    view.key(Key::Clear);
    type_into(&mut view, "a model the file never hears about");

    assert_eq!(view.key(Key::Escape), Outcome::Edited);
    assert_eq!(view.key(Key::Escape), Outcome::Edited);

    assert_eq!(view.mode(), Mode::Composer, "the screen is gone");
    assert_eq!(
        read(&path),
        HAND_WRITTEN,
        "and Esc writes nothing: a visit a reader backed out of is a file nobody touched"
    );
}

#[test]
fn an_emptied_row_unsets_the_key_so_the_environment_speaks_again() {
    let home = home(HAND_WRITTEN);
    let path = file_in(&home);
    let mut environment = environment(&home);
    environment.insert(
        String::from("SINDRI_MODEL"),
        String::from("from-the-environment"),
    );
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().asked(),
        Transcript::none(),
    );
    view.open_settings(&Config::resolve(&environment, Config::default()).expect("a config"));
    walk_to(&mut view, "model");

    view.key(Key::Clear);
    let touched = entered(&mut view);
    let fresh = FirstRun::resolve(&environment, Config::default())
        .unwrap()
        .persist(&environment, &touched, Config::default())
        .expect("the write");

    let after = read(&path);
    assert!(
        !after.contains("model"),
        "Ctrl-U empties the row and the save unsets the key: the file is:\n{after}"
    );
    assert_eq!(
        fresh.model.as_deref(),
        Some("from-the-environment"),
        "and the environment, which was under the file, is what speaks for the key now"
    );
}

#[test]
fn a_bad_value_is_refused_on_the_screen_naming_its_key_and_nothing_is_written() {
    let home = home(HAND_WRITTEN);
    let path = file_in(&home);
    let mut view = opened(&home);
    walk_to(&mut view, "max_turns");
    view.key(Key::Clear);
    type_into(&mut view, "999999999999999999999999");

    view.key(Key::Enter);
    assert!(view.settings().editing());

    assert_eq!(
        view.mode(),
        Mode::Settings,
        "a refusal is read where the value is, so the screen stays open to be fixed"
    );
    assert!(
        view.settings()
            .refusal()
            .is_some_and(|reason| reason.contains("max_turns")),
        "and it names the key a reader has to go and change"
    );
    assert_eq!(
        read(&path),
        HAND_WRITTEN,
        "a refused save writes nothing at all, not even the rows that would have parsed"
    );
}

#[test]
fn a_tab_walked_row_is_the_row_a_visit_writes() {
    let home = home(HAND_WRITTEN);
    let path = file_in(&home);
    let mut view = opened(&home);

    view.key(Key::Tab);
    view.key(Key::Tab);
    view.key(Key::Enter);
    view.key(Key::Down);
    view.key(Key::Enter);

    assert_eq!(
        row_key(view.settings()),
        Some("route"),
        "two Tabs are two keys down the schema, which is the second way the rule gives a reader \
         of walking the list"
    );
    let touched = entered(&mut view);
    FirstRun::resolve(&environment(&home), Config::default())
        .unwrap()
        .persist(&environment(&home), &touched, Config::default())
        .expect("the write");

    assert_eq!(
        read(&path),
        format!("{HAND_WRITTEN}route = \"chat\"\n"),
        "the key the reader walked to is the key the file gains, appended after the ones it \
         already had"
    );
}

#[test]
fn space_flips_a_toggle_and_the_file_holds_the_word_it_was_flipped_to() {
    let home = home(HAND_WRITTEN);
    let path = file_in(&home);
    let mut view = opened(&home);
    walk_to(&mut view, "thinking");

    view.key(Key::Char(' '));
    let touched = entered(&mut view);
    FirstRun::resolve(&environment(&home), Config::default())
        .unwrap()
        .persist(&environment(&home), &touched, Config::default())
        .expect("the write");

    assert_eq!(
        read(&path),
        HAND_WRITTEN.replace("thinking = true", "thinking = false"),
        "Space is a switch on the keys that hold one, and the line it flips is the \
         only line that moves"
    );
}

#[test]
fn the_face_is_shown_on_the_screen_and_the_word_it_is_flipped_to_is_written() {
    let text = format!("{HAND_WRITTEN}face = false\n");
    let home = home(&text);
    let path = file_in(&home);
    let mut view = opened(&home);
    walk_to(&mut view, "face");

    assert_eq!(
        shown(&view, "face"),
        "false",
        "the row holds the value in force, which is what a reader turns over"
    );

    view.key(Key::Char(' '));
    let touched = entered(&mut view);
    FirstRun::resolve(&environment(&home), Config::default())
        .unwrap()
        .persist(&environment(&home), &touched, Config::default())
        .expect("the write");

    assert_eq!(
        read(&path),
        text.replace("face = false", "face = true"),
        "Space flips the face as it flips every other toggle, and the one line moves"
    );
    assert!(
        resolved(&home).draws_face(),
        "and the config the prompt after the visit runs on draws the face again"
    );
}

#[test]
fn a_context_window_typed_into_the_modal_round_trips_through_the_file() {
    let home = home(HAND_WRITTEN);
    let path = file_in(&home);
    let mut view = opened(&home);
    walk_to(&mut view, "context_window");
    type_into(&mut view, "200000");

    let touched = entered(&mut view);
    let fresh = FirstRun::resolve(&environment(&home), Config::default())
        .unwrap()
        .persist(&environment(&home), &touched, Config::default())
        .expect("the write lands");

    assert_eq!(
        read(&path),
        format!("{HAND_WRITTEN}context_window = 200000\n"),
        "the row is a count a reader types, so the key the file gains is the number itself \
         and every line it already had is untouched"
    );
    assert_eq!(
        fresh.context_window,
        Some(200_000),
        "and the config the next prompt is handed is resolved from the file the visit wrote"
    );
    assert_eq!(
        resolved(&home).context_window,
        Some(200_000),
        "so any later launch reads the window the reader set"
    );
}

#[test]
fn a_context_window_of_nothing_typed_into_the_modal_is_refused_naming_the_row() {
    let home = home(HAND_WRITTEN);
    let path = file_in(&home);
    let mut view = opened(&home);
    walk_to(&mut view, "context_window");
    type_into(&mut view, "0");

    view.key(Key::Enter);
    assert!(view.settings().editing());
    assert_eq!(shown(&view, "context_window"), "0");

    assert_eq!(
        view.mode(),
        Mode::Settings,
        "the refusal is read where the value is, so the screen stays open to be fixed"
    );
    assert!(
        view.settings().refusal().is_some_and(
            |reason| reason.contains("context_window") && reason.contains("at least one token")
        ),
        "and it names the row and the smallest window that would do"
    );
    assert_eq!(
        read(&path),
        HAND_WRITTEN,
        "a refused save writes nothing at all"
    );
}

#[test]
fn the_screen_starts_from_the_config_as_it_resolved_and_not_from_the_file_alone() {
    let home = home(HAND_WRITTEN);
    let mut environment = environment(&home);
    environment.insert(
        String::from("SINDRI_MODEL"),
        String::from("from-the-environment"),
    );
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().asked(),
        Transcript::none(),
    );
    view.open_settings(&Config::resolve(&environment, Config::default()).expect("a config"));
    walk_to(&mut view, "thinking");

    assert_eq!(
        shown(&view, "model"),
        "from-the-environment",
        "the environment is read above the file, so the row that shows the model shows what \
         a run would use"
    );

    view.key(Key::Char(' '));
    let touched = entered(&mut view);
    assert_eq!(
        touched.rows().collect::<Vec<_>>(),
        vec![("thinking", "false")],
        "and a row nobody wrote into is never written: the model the environment speaks \
         stays out of the file, however plainly the screen was showing it"
    );
}

#[test]
fn reverting_a_toggle_removes_the_pending_change_and_apply_does_not_close() {
    let home = home("thinking = true\n");
    let mut view = opened(&home);
    walk_to(&mut view, "thinking");
    view.key(Key::Char(' '));
    assert_eq!(view.settings().changed(), 1);
    view.key(Key::Char(' '));
    assert_eq!(view.settings().changed(), 0);
    assert!(view.settings().touched().is_empty());
    while view.settings().current() < view.settings().rows().count() {
        view.key(Key::Down);
    }
    assert_eq!(view.key(Key::Enter), Outcome::Unchanged);
    assert_eq!(view.mode(), Mode::Settings);
}

#[test]
fn browsing_does_not_edit_and_enter_confirms_a_text_edit_without_leaving_settings() {
    let home = home("base_url = \"https://old.test\"\n");
    let mut view = opened(&home);
    walk_to(&mut view, "base_url");
    view.key(Key::Char('x'));
    view.key(Key::Backspace);
    assert_eq!(shown(&view, "base_url"), "https://old.test");
    assert_eq!(view.settings().changed(), 0);
    view.key(Key::Enter);
    view.key(Key::Char('x'));
    view.key(Key::Enter);
    assert!(!view.settings().editing());
    assert_eq!(shown(&view, "base_url"), "https://old.testx");
    assert_eq!(view.settings().changed(), 1);
    assert_eq!(view.mode(), Mode::Settings);
}

#[test]
fn every_live_setting_is_available_once_without_promotion_controls() {
    let settings = Settings::of(&Config::default());
    let mut available: Vec<_> = settings.rows().map(|(key, _)| key).collect();
    let mut expected: Vec<_> = Config::SCHEMA
        .iter()
        .filter(|field| field.name != "job_completion_wake")
        .map(|field| field.name)
        .collect();
    available.sort_unstable();
    expected.sort_unstable();
    assert_eq!(available, expected);
}

#[test]
fn cancelling_a_text_edit_restores_the_value_and_its_pending_change_count() {
    let home = home("base_url = \"https://old.test\"\n");
    let mut view = opened(&home);
    walk_to(&mut view, "base_url");
    view.key(Key::Enter);
    view.key(Key::Clear);
    type_into(&mut view, "https://new.test");
    assert_eq!(view.settings().changed(), 1);
    view.key(Key::Escape);
    assert_eq!(shown(&view, "base_url"), "https://old.test");
    assert_eq!(view.settings().changed(), 0);
    assert!(!view.settings().editing());
    assert_eq!(view.mode(), Mode::Settings);
}

#[test]
fn quantity_confirmation_persists_normalized_seconds() {
    let home = home(HAND_WRITTEN);
    let mut view = opened(&home);
    walk_to(&mut view, "timeout");
    type_into(&mut view, "2m");
    let touched = entered(&mut view);
    let fresh = FirstRun::resolve(&environment(&home), Config::default())
        .unwrap()
        .persist(&environment(&home), &touched, Config::default())
        .unwrap();
    assert_eq!(fresh.timeout, Some(120));
    assert!(read(&file_in(&home)).contains("timeout = 120"));
}

#[test]
fn a_row_the_environment_overrules_says_so_on_the_card_it_opened_with() {
    let home = home(HAND_WRITTEN);
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().asked(),
        Transcript::none(),
    );
    view.open_settings_told(&resolved(&home), &[("model", "SINDRI_MODEL")]);
    walk_to(&mut view, "model");
    let drawn: String = view
        .settings()
        .frame(80, 40)
        .iter()
        .flat_map(|row| row.spans.iter().map(|(words, _)| words.as_str()))
        .collect();
    assert!(drawn.contains("In force from SINDRI_MODEL"));
}

#[test]
fn applying_an_untouched_context_window_keeps_the_default_out_of_the_file() {
    let home = home(HAND_WRITTEN);
    let mut view = opened(&home);
    walk_to(&mut view, "context_window");
    view.key(Key::Enter);
    view.key(Key::Enter);
    while view.settings().current() < view.settings().rows().count() {
        view.key(Key::Down);
    }
    assert_eq!(view.key(Key::Enter), Outcome::Unchanged);
    let fresh = resolved(&home);
    assert_eq!(read(&file_in(&home)), HAND_WRITTEN);
    assert_eq!(fresh.context_window, None);
    assert_eq!(fresh.effective_context_window(), 128_000);
}

#[test]
fn token_shorthand_typed_into_the_card_is_written_as_bare_integers() {
    for key in ["context_window", "output_headroom", "tool_result_headroom"] {
        for (text, expected) in [
            ("200k", 200_000),
            ("1M", 1_000_000),
            ("200,000", 200_000),
            ("200_000", 200_000),
            ("133.5k", 133_500),
        ] {
            let home = home(HAND_WRITTEN);
            let mut view = opened(&home);
            walk_to(&mut view, key);
            type_into(&mut view, text);
            let touched = entered(&mut view);
            let fresh = FirstRun::resolve(&environment(&home), Config::default())
                .unwrap()
                .persist(&environment(&home), &touched, Config::default())
                .unwrap();
            assert_eq!(
                read(&file_in(&home)),
                format!("{HAND_WRITTEN}{key} = {expected}\n")
            );
            let field = Config::field(key).unwrap();
            assert_eq!(field.shown(&fresh), expected.to_string());
            assert_eq!(field.shown(&resolved(&home)), expected.to_string());
        }
    }
}

#[test]
fn the_context_card_explains_the_assumed_window_and_summarization_threshold() {
    let home = home(HAND_WRITTEN);
    let mut view = opened(&home);
    walk_to(&mut view, "context_window");
    let drawn: String = view
        .settings()
        .frame(120, 40)
        .iter()
        .flat_map(|row| row.spans.iter().map(|(words, _)| words.as_str()))
        .collect();
    assert!(drawn.contains("128,000 tokens · assumed"), "{drawn}");
    assert!(
        drawn.contains("Window assumed 128,000 · summarization at 96,000"),
        "{drawn}"
    );
    assert!(drawn.contains("three quarters"), "{drawn}");
    assert!(!drawn.contains("inactive"), "{drawn}");
    assert!(!drawn.contains("context_window"), "{drawn}");
}

#[test]
fn token_editors_prefill_the_window_in_force_and_typing_replaces_it() {
    for (key, declaration, prefill) in [
        ("context_window", "", "128,000 tokens"),
        (
            "context_window",
            "context_window = 256000\n",
            "256,000 tokens",
        ),
        (
            "output_headroom",
            "output_headroom = 4096\n",
            "4,096 tokens",
        ),
        (
            "tool_result_headroom",
            "tool_result_headroom = 2048\n",
            "2,048 tokens",
        ),
    ] {
        let home = home(&format!("{HAND_WRITTEN}{declaration}"));
        let mut view = opened(&home);
        walk_to(&mut view, key);
        view.key(Key::Enter);
        let drawn: String = view
            .settings()
            .body(120)
            .iter()
            .flat_map(|row| row.spans.iter().map(|(words, _)| words.as_str()))
            .collect();
        assert!(drawn.contains(prefill), "{drawn}");
        type_into(&mut view, "200000");
        let drawn: String = view
            .settings()
            .body(120)
            .iter()
            .flat_map(|row| row.spans.iter().map(|(words, _)| words.as_str()))
            .collect();
        assert!(drawn.contains("200,000 tokens"), "{drawn}");
        let touched = entered(&mut view);
        let fresh = FirstRun::resolve(&environment(&home), Config::default())
            .unwrap()
            .persist(&environment(&home), &touched, Config::default())
            .unwrap();
        assert_eq!(Config::field(key).unwrap().shown(&fresh), "200000");
    }
}

#[test]
fn clearing_a_named_window_restores_the_default_without_persisting_it() {
    let home = home(&format!("{HAND_WRITTEN}context_window = 200000\n"));
    let mut view = opened(&home);
    walk_to(&mut view, "context_window");
    let drawn: String = view
        .settings()
        .body(120)
        .iter()
        .flat_map(|row| row.spans.iter().map(|(words, _)| words.as_str()))
        .collect();
    assert!(drawn.contains("200,000 tokens"), "{drawn}");
    assert!(
        drawn.contains("Window 200,000 · summarization at 150,000"),
        "{drawn}"
    );
    assert!(!drawn.contains("assumed"), "{drawn}");
    view.key(Key::Enter);
    view.key(Key::Clear);
    let touched = entered(&mut view);
    let fresh = FirstRun::resolve(&environment(&home), Config::default())
        .unwrap()
        .persist(&environment(&home), &touched, Config::default())
        .unwrap();
    assert!(!read(&file_in(&home)).contains("context_window"));
    assert_eq!(fresh.context_window, None);
    assert_eq!(fresh.effective_context_window(), 128_000);
}

#[test]
fn cancelling_a_token_editor_restores_the_named_window() {
    let home = home(&format!("{HAND_WRITTEN}context_window = 200000\n"));
    let mut view = opened(&home);
    walk_to(&mut view, "context_window");
    type_into(&mut view, "300k");
    view.key(Key::Escape);
    view.key(Key::Enter);
    view.key(Key::Enter);
    while view.settings().current() < view.settings().rows().count() {
        view.key(Key::Down);
    }
    assert_eq!(view.key(Key::Enter), Outcome::Unchanged);
    assert_eq!(resolved(&home).context_window, Some(200_000));
}

#[test]
fn glyphs_that_cannot_belong_to_a_token_count_never_land_in_the_card() {
    for (typed, expected) in [("2x8", 28), ("k128km", 128_000), ("133.5,_k", 133_500)] {
        let home = home(HAND_WRITTEN);
        let mut view = opened(&home);
        walk_to(&mut view, "context_window");
        type_into(&mut view, typed);
        view.key(Key::Enter);
        assert_eq!(view.settings().refusal(), None);
        let touched = entered(&mut view);
        FirstRun::resolve(&environment(&home), Config::default())
            .unwrap()
            .persist(&environment(&home), &touched, Config::default())
            .unwrap();
        assert_eq!(resolved(&home).context_window, Some(expected));
    }
}

#[test]
fn a_stray_symbol_in_a_numeric_row_does_not_change_the_saved_value() {
    for (key, typed, expected) in [
        ("max_turns", "2x!8", "28"),
        ("timeout", "2x!8", "28"),
        ("command_budget_ms", "2x!8", "28"),
        ("output_budget_bytes", "2x!8KiB", "28672"),
    ] {
        let home = home(HAND_WRITTEN);
        let mut view = opened(&home);
        walk_to(&mut view, key);
        view.key(Key::Enter);
        view.key(Key::Clear);
        type_into(&mut view, typed);
        view.key(Key::Enter);
        assert_eq!(view.settings().refusal(), None, "{key}");
        let touched = entered(&mut view);
        let fresh = FirstRun::resolve(&environment(&home), Config::default())
            .unwrap()
            .persist(&environment(&home), &touched, Config::default())
            .unwrap();
        assert_eq!(Config::field(key).unwrap().shown(&fresh), expected);
        assert_eq!(
            Config::field(key).unwrap().shown(&resolved(&home)),
            expected
        );
    }
}

#[test]
fn ignored_glyphs_leave_an_untouched_numeric_row_unsaved() {
    let home = home(HAND_WRITTEN);
    let mut view = opened(&home);
    walk_to(&mut view, "max_turns");
    view.key(Key::Enter);
    for glyph in ['x', '!', ' '] {
        assert_eq!(view.key(Key::Char(glyph)), Outcome::Unchanged);
        assert_eq!(view.settings().refusal(), None);
    }
    view.key(Key::Enter);
    while view.settings().current() < view.settings().rows().count() {
        view.key(Key::Down);
    }
    assert_eq!(view.key(Key::Enter), Outcome::Unchanged);
    assert_eq!(read(&file_in(&home)), HAND_WRITTEN);
}

#[test]
fn ignored_token_glyphs_preserve_the_prefill_until_a_replacement_lands() {
    for declaration in ["", "context_window = 200000\n"] {
        let home = home(&format!("{HAND_WRITTEN}{declaration}"));
        let mut view = opened(&home);
        walk_to(&mut view, "context_window");
        view.key(Key::Enter);
        for glyph in ['x', '!', ' ', 'k', 'm'] {
            assert_eq!(view.key(Key::Char(glyph)), Outcome::Unchanged);
            assert_eq!(view.settings().refusal(), None);
        }
        view.key(Key::Enter);
        while view.settings().current() < view.settings().rows().count() {
            view.key(Key::Down);
        }
        assert_eq!(view.key(Key::Enter), Outcome::Unchanged);
        assert_eq!(
            read(&file_in(&home)),
            format!("{HAND_WRITTEN}{declaration}")
        );

        let mut view = opened(&home);
        walk_to(&mut view, "context_window");
        view.key(Key::Enter);
        view.key(Key::Char('k'));
        type_into(&mut view, "28k");
        let touched = entered(&mut view);
        FirstRun::resolve(&environment(&home), Config::default())
            .unwrap()
            .persist(&environment(&home), &touched, Config::default())
            .unwrap();
        assert_eq!(resolved(&home).context_window, Some(28_000));
    }
}

#[test]
fn backspace_on_a_prefilled_token_row_removes_only_the_last_character() {
    let home = home(&format!("{HAND_WRITTEN}context_window = 200000\n"));
    let mut view = opened(&home);
    walk_to(&mut view, "context_window");
    view.key(Key::Enter);
    view.key(Key::Backspace);
    let touched = entered(&mut view);
    let fresh = FirstRun::resolve(&environment(&home), Config::default())
        .unwrap()
        .persist(&environment(&home), &touched, Config::default())
        .unwrap();
    assert_eq!(fresh.context_window, Some(20_000));
    assert_eq!(resolved(&home).context_window, Some(20_000));
}

#[test]
fn active_token_shorthand_is_drawn_verbatim_on_the_card() {
    let home = home(HAND_WRITTEN);
    let mut view = opened(&home);
    walk_to(&mut view, "context_window");
    type_into(&mut view, "133.5k");
    let drawn: String = view
        .settings()
        .body(120)
        .iter()
        .flat_map(|row| row.spans.iter().map(|(words, _)| words.as_str()))
        .collect();
    assert!(drawn.contains("133.5k"), "{drawn}");
    assert!(!drawn.contains("133.5k tokens"), "{drawn}");
}
