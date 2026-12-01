mod frame;

use sindri::capability::Capabilities;
use sindri::composer::Key;
use sindri::facts::Facts;
use sindri::ink::Ink;
use sindri::ledger;
use sindri::pen;
use sindri::pulse::{Pulse, STEP_MS, format_duration, pulse_glyph, step};
use sindri::view::{Transcript, View};
use sindri_core::provider::Deltas;
use sindri_core::redact::SecretSet;
use sindri_core::run::{Budget, State as RunState, Stop};

const GLYPHS: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

fn failed() -> Stop {
    Stop::Error(SecretSet::default().redact("the wire went away"))
}

fn answering() -> View {
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().asked(),
        Transcript::none(),
    );
    view.text(
        "The marker is one cell and at most fourteen characters beside it, so a frame \
         narrow enough to cut prose still holds the whole mark.",
    );
    view
}

#[test]
fn the_marker_steps_one_braille_glyph_every_eighty_milliseconds() {
    assert_eq!(STEP_MS, 80, "the step the contract froze");

    for (step, glyph) in GLYPHS.into_iter().enumerate() {
        let at = u64::try_from(step).expect("a step a u64 can hold") * STEP_MS;
        assert_eq!(pulse_glyph(at), glyph, "step {step} of the cycle");
        assert_eq!(
            pulse_glyph(at + STEP_MS - 1),
            glyph,
            "a step holds for the whole 80 ms it was given, to its last millisecond"
        );
        assert_eq!(
            pulse_glyph(at + STEP_MS),
            GLYPHS[(step + 1) % GLYPHS.len()],
            "and not a millisecond longer"
        );
    }
}

#[test]
fn the_step_advances_once_every_eighty_milliseconds_and_holds_to_its_last_one() {
    assert_eq!(
        step(0),
        0,
        "a step is a whole number of the 80 ms the pulse is measured in"
    );
    assert_eq!(step(STEP_MS), 1, "the first step begins on its own mark");
    assert_eq!(
        step(3 * STEP_MS - 1),
        2,
        "and a step holds to the last millisecond it was given"
    );
    assert_eq!(
        step(4_200),
        52,
        "the marker and the band's head read one step, so four seconds and two tenths is the \
             same step to both"
    );
}

#[test]
fn the_cycle_wraps_back_to_its_first_glyph_after_ten_steps() {
    assert_eq!(
        pulse_glyph(800),
        GLYPHS[0],
        "ten steps of 80 ms is one cycle"
    );
    assert_eq!(
        pulse_glyph(3_600_000),
        GLYPHS[0],
        "and an hour in, the marker is still turning rather than stopped"
    );
}

#[test]
fn a_duration_under_ten_seconds_is_said_in_tenths() {
    assert_eq!(format_duration(0), "0.0s", "a run that has just started");
    assert_eq!(
        format_duration(999),
        "0.9s",
        "nine hundred and ninety-nine ms"
    );
    assert_eq!(format_duration(4_200), "4.2s", "the contract's own example");
}

#[test]
fn a_duration_under_a_minute_is_said_in_whole_seconds() {
    assert_eq!(
        format_duration(10_000),
        "10s",
        "the first second without a decimal"
    );
    assert_eq!(format_duration(42_000), "42s", "the contract's own example");
    assert_eq!(
        format_duration(59_000),
        "59s",
        "the last second before a minute"
    );
}

#[test]
fn a_duration_under_an_hour_is_said_in_minutes_and_seconds() {
    assert_eq!(
        format_duration(61_000),
        "1m01s",
        "one minute and one second"
    );
    assert_eq!(
        format_duration(64_000),
        "1m04s",
        "the contract's own example"
    );
}

#[test]
fn an_hour_or_more_is_said_in_hours_and_minutes() {
    assert_eq!(
        format_duration(3_661_000),
        "1h01m",
        "an hour and one second"
    );
    assert_eq!(
        format_duration(7_380_000),
        "2h03m",
        "the contract's own example"
    );
}

#[test]
fn a_live_marker_carries_the_glyph_its_clock_lands_on_and_the_time_beside_it() {
    let live = Pulse::live(4_200);
    let head = live.head();

    assert_eq!(head.text(), "⠹ 4.2s", "the glyph, and the time so far");
    assert_eq!(
        head.spans()[0],
        (String::from("⠹"), sindri::ink::Ink::Accent),
        "the marker is the one thing the eye lands on, and it is a cell of its own"
    );
}

#[test]
fn a_run_that_reached_its_answer_settles_on_a_check_and_the_duration_it_stopped_at() {
    let settled = Pulse::settled(&Stop::Final, 9_400);

    assert_eq!(settled.head().text(), "✓ 9.4s", "a run that answered");
    assert_eq!(
        settled.head().spans()[0],
        (String::from("✓"), sindri::ink::Ink::Ok)
    );

    assert_eq!(Pulse::settled(&Stop::Final, 12_400).head().text(), "✓ 12s");
}

#[test]
fn a_settled_marker_says_the_stops_own_word_and_only_a_final_answer_goes_without_one() {
    let stops = [
        (Stop::Final, "✓ 3.1s", '✓', Ink::Ok),
        (Stop::MaxTurns(Some(250)), "✗ max_turns 3.1s", '✗', Ink::Err),
        (Stop::Budget(Budget::Clock), "✗ budget 3.1s", '✗', Ink::Err),
        (Stop::Budget(Budget::Output), "✗ budget 3.1s", '✗', Ink::Err),
        (Stop::Cancelled, "✗ cancelled 3.1s", '✗', Ink::Err),
        (failed(), "✗ error 3.1s", '✗', Ink::Err),
    ];
    for (stop, said, glyph, ink) in stops {
        let settled = Pulse::settled(&stop, 3_100);
        assert_eq!(
            settled.head().text(),
            said,
            "a run that stopped for a reason says the reason, and a final answer says none"
        );
        assert_eq!(
            settled.head().spans()[0],
            (glyph.to_string(), ink),
            "the glyph is the mark that stop wears"
        );
    }
}

#[test]
fn a_cancelled_run_settles_as_cancelled_and_is_never_mistaken_for_a_failure() {
    let cancelled = Pulse::settled(&Stop::Cancelled, 5_000);

    assert_eq!(
        cancelled.head().text(),
        "✗ cancelled 5.0s",
        "the reader's own word is said, not left to read as a failure"
    );
    assert_eq!(
        cancelled.head().spans()[0],
        Pulse::settled(&failed(), 5_000).head().spans()[0],
        "both wear the cross, so the word beside it is what tells them apart"
    );
    assert_ne!(
        cancelled.head().text(),
        Pulse::settled(&failed(), 5_000).head().text(),
        "and the words are what tell them apart"
    );
}

#[test]
fn the_widest_marker_asks_for_one_cell_and_fourteen_columns() {
    let widest = Pulse::settled(&Stop::MaxTurns(Some(250)), 5_000);

    assert_eq!(widest.words(), "max_turns 5.0s");
    assert_eq!(
        pen::cells(&widest.words()),
        14,
        "fourteen columns is the most any marker says beside its glyph"
    );
    assert_eq!(widest.head().width(), 16);
}

#[test]
fn the_rail_s_state_row_steps_with_the_answer_s_marker() {
    let mut view = answering();
    let rail = ledger::Facts {
        state: Some(RunState::Running),
        ..ledger::Facts::default()
    };
    view.handed(
        view.facts()
            .clone()
            .railed(rail)
            .pulsed(Some(Pulse::live(4_200))),
    );
    let rows = frame::painted(&mut view, 60, 12).words();
    let state_row = rows
        .iter()
        .position(|row| row.starts_with("  state "))
        .expect("the rail says what the run is doing");

    assert_eq!(
        rows[0], "⠹ 4.2s",
        "the answer's head wears the step the frame is on, on a row of its own"
    );
    assert_eq!(
        rows[state_row], "  state ⠹ running",
        "and the rail's own row wears the same one, so no two drawings show two steps"
    );

    view.handed(view.facts().clone().pulsed(Some(Pulse::live(4_280))));
    let rows = frame::painted(&mut view, 60, 12).words();

    assert_eq!(rows[0], "⠸ 4.2s", "one step later the head has moved");
    assert_eq!(
        rows[state_row], "  state ⠸ running",
        "and the rail's row has moved with it"
    );
}

#[test]
fn a_settled_run_draws_its_head_on_a_row_of_its_own_above_the_answer_it_heads() {
    let mut view = answering();
    view.handed(
        view.facts()
            .clone()
            .pulsed(Some(Pulse::settled(&Stop::Cancelled, 5_000))),
    );
    let rows = frame::painted(&mut view, 60, 12).words();

    assert_eq!(
        rows[0], "✗ cancelled 5.0s",
        "the head stands on a row of its own, above the answer it heads: {rows:?}"
    );
    assert!(
        !rows[1].contains("cancelled") && !rows[2].contains("cancelled"),
        "and no row of the answer carries the head's words: {rows:?}"
    );
}

#[test]
fn every_row_of_a_settled_answers_words_begins_in_the_answers_own_gutter() {
    let mut view = answering();
    view.handed(
        view.facts()
            .clone()
            .pulsed(Some(Pulse::settled(&Stop::Cancelled, 5_000))),
    );
    let rows = frame::painted(&mut view, 60, 12).words();

    assert_eq!(
        &rows[1..4],
        [
            "  The marker is one cell and at most fourteen characters",
            "  beside it, so a frame narrow enough to cut prose still",
            "  holds the whole mark.",
        ],
        "a stopped answer reads as a paragraph under a state line, the first of its rows in the \
         same two-column gutter as the rest: {rows:?}"
    );
}

#[test]
fn a_run_still_writing_draws_its_head_on_a_row_of_its_own_above_the_answer_it_heads() {
    let mut view = answering();
    view.handed(view.facts().clone().pulsed(Some(Pulse::live(4_200))));
    let rows = frame::painted(&mut view, 60, 12).words();

    assert_eq!(
        rows[0], "⠹ 4.2s",
        "the newest answer's head stands on a row of its own: {rows:?}"
    );
    assert_eq!(
        rows[1], "  The marker is one cell and at most fourteen characters",
        "and the answer's first row begins in the answer's own gutter, under it: {rows:?}"
    );
    assert_eq!(
        rows[2], "  beside it, so a frame narrow enough to cut prose still",
        "as every row of the answer does, with no row starting part-way across: {rows:?}"
    );
}

#[test]
fn the_head_row_says_the_mark_the_stops_word_where_it_has_one_and_the_time_the_run_took() {
    for (stop, said) in [
        (Stop::Final, "✓ 9.4s"),
        (Stop::MaxTurns(Some(250)), "✗ max_turns 9.4s"),
        (Stop::MaxTurns(None), "✗ max_turns 9.4s"),
        (Stop::Budget(Budget::Clock), "✗ budget 9.4s"),
        (Stop::Cancelled, "✗ cancelled 9.4s"),
        (failed(), "✗ error 9.4s"),
    ] {
        let mut view = answering();
        view.handed(
            view.facts()
                .clone()
                .pulsed(Some(Pulse::settled(&stop, 9_400))),
        );
        let rows = frame::painted(&mut view, 60, 12).words();

        assert_eq!(
            rows[0],
            said,
            "the head row of a run that stopped on {}: {rows:?}",
            stop.word()
        );
        assert!(
            rows[1].starts_with("  The marker is one cell"),
            "and no word of the answer is given up to it: {rows:?}"
        );
    }
}

#[test]
fn the_marker_heads_the_newest_answer_and_an_older_one_keeps_its_gutter() {
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().asked(),
        Transcript::none(),
    );
    view.text("the first thing said");
    view.reasoning("and then a thought");
    view.text("and the newest answer");
    view.handed(view.facts().clone().pulsed(Some(Pulse::live(4_200))));
    let rows = frame::painted(&mut view, 60, 12).words();

    assert_eq!(
        rows[0], "  the first thing said",
        "the older answer, unmarked"
    );
    assert_eq!(rows[1], "│ and then a thought");
    assert_eq!(
        rows[2], "⠹ 4.2s",
        "the head of the newest answer stands on a row of its own"
    );
    assert_eq!(
        rows[3], "  and the newest answer",
        "and the answer it heads keeps the answer's own gutter under it"
    );
}

#[test]
fn a_marker_survives_a_narrow_frame() {
    let mut view = answering();
    view.handed(
        view.facts()
            .clone()
            .pulsed(Some(Pulse::settled(&Stop::Cancelled, 5_000))),
    );
    let rows = frame::painted(&mut view, 24, 14).words();

    assert_eq!(
        rows[0], "✗ cancelled 5.0s",
        "the whole head, on its own row, in a band with room to spare for it: {rows:?}"
    );
    assert!(pen::cells(&rows[0]) <= 24, "and no cell past the frame");
}

#[test]
fn a_head_wider_than_the_band_is_cut_at_the_band_s_edge_and_loses_no_word_of_the_answer() {
    let mut headed = answering();
    headed.handed(
        headed
            .facts()
            .clone()
            .pulsed(Some(Pulse::settled(&Stop::Cancelled, 5_000))),
    );
    let mut bare = answering();
    let rows = frame::painted(&mut headed, 14, 24).words();
    let alone = frame::painted(&mut bare, 14, 24).words();

    assert_eq!(
        rows[0], "✗ cancelled 5▸",
        "a head wider than the band is cut at the band's edge, as any other row is: {rows:?}"
    );
    let said = |drawn: &[String]| -> Vec<String> {
        drawn
            .iter()
            .filter(|row| !row.is_empty())
            .cloned()
            .collect()
    };
    assert_eq!(
        said(&rows[1..]),
        said(&alone),
        "and no row of the answer loses a word or a column to it: {rows:?} against {alone:?}"
    );
}

#[test]
fn a_settled_marker_is_the_value_at_stop_and_is_never_recomputed() {
    let mut view = answering();
    view.handed(
        view.facts()
            .clone()
            .pulsed(Some(Pulse::settled(&Stop::Final, 9_400))),
    );
    let at_stop = frame::painted(&mut view, 60, 12).words();
    assert_eq!(
        at_stop[0], "✓ 9.4s",
        "the duration the run stopped at, on the head's own row"
    );
    assert_eq!(
        at_stop[1], "  The marker is one cell and at most fourteen characters",
        "and the answer's first row under it, beginning in its own gutter"
    );

    assert_eq!(
        Pulse::live(72_400).words(),
        "1m12s",
        "a marker that read a clock would say this instead"
    );
    assert_eq!(frame::painted(&mut view, 60, 12).words(), at_stop);
}

#[test]
fn a_live_marker_draws_the_answers_row_before_the_answer_has_said_anything() {
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().asked(),
        Transcript::none(),
    );
    view.handed(view.facts().clone().pulsed(Some(Pulse::live(4_200))));
    let rows = frame::painted(&mut view, 60, 12).words();

    assert_eq!(rows[0], "⠹ 4.2s", "the marker, and the row it heads");
}

#[test]
fn a_frame_with_no_run_has_no_marker_on_it() {
    let mut view = View::of(
        Capabilities::default(),
        Facts::default().asked(),
        Transcript::none(),
    );
    let rows = frame::painted(&mut view, 60, 12).words();

    assert!(
        rows.iter()
            .all(|row| !row
                .starts_with(['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏', '✓', '✗'])),
        "a boot frame wears no marker: {:?}",
        rows
    );
    view.key(Key::Char('x'));
    assert!(
        frame::painted(&mut view, 60, 12)
            .words()
            .iter()
            .all(|row| !row.starts_with('⠹'))
    );
}
