mod frame;

use std::collections::BTreeSet;
use std::path::PathBuf;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;

use sindri::capability::Capabilities;
use sindri::composer::{Key, Outcome};
use sindri::facts;
use sindri::graphics::CellSize;
use sindri::ink::{Ink, Look};
use sindri::ledger::Boot;
use sindri::link::Links;
use sindri::markdown;
use sindri::palette::{Band, Palette};
use sindri::pen;
use sindri::picture::Surface;
use sindri::pulse::Pulse;
use sindri::rows::{
    FAILED, Fence, MARGIN, Measure, Row, Rows, Scroll, Sideways, THUMB, Window, layout, layout_on,
};
use sindri::size::Sizes;
use sindri::view::{Transcript, View};
use sindri_core::config::Config;
use sindri_core::open::Ground;
use sindri_core::policy::{Boundary, Enforcement};
use sindri_core::provider::Deltas;
use sindri_core::records::{Entry, Facts, Record, Usage, read_transcript, transcript_path};
use sindri_core::redact::SecretSet;
use sindri_core::run::{Budget, Exit, Limits, Stop, Turn};
use sindri_core::session::Session;
use sindri_core::wire::Wire;

fn thought(which: u32) -> Entry {
    Entry::Reasoning {
        turn: which,
        text: SecretSet::default().redact(format!("turn {which}")),
    }
}

fn answer(which: u32) -> Entry {
    Entry::Assistant {
        turn: which,
        text: SecretSet::default().redact(
            "The closing fence is what ends a code block, so a fence still streaming is \
             rendered as one until that line arrives: a half-written diagram never costs \
             a raster pass and never flickers while it is being typed.",
        ),
    }
}

fn transcript() -> Vec<Entry> {
    let mut entries = Vec::new();
    for which in 1..=3 {
        entries.push(thought(which));
        entries.push(answer(which));
    }
    entries
}

fn rows_shown(window: &Window) -> u16 {
    window.pieces().iter().map(|piece| piece.rows).sum()
}

#[test]
fn a_width_change_invalidates_the_cache_and_reflows_once() {
    let mut rows = Rows::new();
    for entry in transcript() {
        rows.push(entry);
    }

    rows.measure(Measure::new(80, Surface::none(), None));
    let wide = rows.window(Scroll::Tail, 6);
    let shown = wide.pieces().len();
    assert!(
        shown > 0,
        "a window at the tail shows the end of the transcript"
    );
    assert_eq!(rows.lays(), shown, "the first pass lays out what it shows");

    let again = rows.window(Scroll::Tail, 6);
    assert_eq!(again.pieces().len(), shown);
    assert_eq!(
        rows.lays(),
        shown,
        "a paint at an unchanged width re-lays nothing"
    );

    let newest = rows.len() - 1;
    let wide_rows = rows.rows(newest).len();

    rows.measure(Measure::new(40, Surface::none(), None));
    let narrow = rows.window(Scroll::Tail, 6);
    let reflowed = narrow.pieces().len();
    assert!(reflowed > 0);
    assert_eq!(
        rows.lays(),
        shown + reflowed,
        "a width change lays each visible entry out once"
    );
    let narrow_rows = rows.rows(newest).len();
    assert!(
        narrow_rows > wide_rows,
        "the answer wraps into more rows at 40 columns than at 80: {narrow_rows} against {wide_rows}"
    );
    assert_eq!(
        rows.lays(),
        shown + reflowed,
        "reading the rows costs nothing extra"
    );

    rows.measure(Measure::new(80, Surface::none(), None));
    let restored = rows.window(Scroll::Tail, 6).pieces().len();
    assert_eq!(rows.lays(), shown + reflowed + restored);
}

#[test]
fn a_surface_that_changed_relays_the_band_once_and_one_that_did_not_relays_nothing() {
    let mut rows = Rows::new();
    rows.push(Entry::Assistant {
        turn: 1,
        text: SecretSet::default().redact("```mermaid\nflowchart TD\n  A-->B\n```"),
    });
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.window(Scroll::Tail, 10);

    let words = rows.rows(0).len();
    assert_eq!(
        rows.lays(),
        1,
        "the fence is laid out once, at the width the band draws it at"
    );
    assert!(
        rows.rows(0).iter().all(|row| row.picture().is_none()),
        "and a terminal that places no picture is given the fence as the code it is"
    );

    rows.measure(Measure::new(80, Surface::none(), None));
    rows.window(Scroll::Tail, 10);
    assert_eq!(
        rows.lays(),
        1,
        "a surface that changed nothing drops no row and lays none out again"
    );

    rows.measure(Measure::new(
        80,
        Surface::of(None, CellSize::new(10, 20), true, false),
        None,
    ));
    rows.window(Scroll::Tail, 10);
    assert_eq!(
        rows.lays(),
        2,
        "a surface that changed drops what the cache held and lays the band out once"
    );

    let picture = rows
        .rows(0)
        .iter()
        .find_map(|row| row.picture())
        .map(|picture| picture.cells().rows());
    let block = rows.rows(0).len();
    let picture = picture.expect("the fence is a diagram on a terminal that places pictures");
    assert!(
        block >= usize::from(picture),
        "and the rows laid are the diagram's block, as tall as the picture placed over it: \
         {block} rows of the answer, {picture} of the picture"
    );
    assert!(
        block >= words,
        "which is the taller of the two: the fence's own {words} rows are under the picture"
    );

    rows.rows(0);
    assert_eq!(
        rows.lays(),
        2,
        "and reading the rows back after it costs no third layout"
    );
}

#[test]
fn a_measure_the_cache_holds_lays_nothing_and_reflows_nothing() {
    let mut rows = Rows::new();
    for entry in transcript() {
        rows.push(entry);
    }

    let reflowed = rows.measure(Measure::new(80, Surface::none(), None));
    assert!(
        reflowed,
        "no band has been handed to a fresh cache yet, so the first measure is a reflow"
    );
    let shown = rows.window(Scroll::Tail, 6).pieces().len();
    assert!(
        shown > 0,
        "a window at the tail shows the end of the transcript"
    );
    assert_eq!(rows.lays(), shown, "the first pass lays out what it shows");

    let reflowed = rows.measure(Measure::new(80, Surface::none(), None));
    assert!(
        !reflowed,
        "a measure the cache already holds is a band that did not reflow"
    );
    let again = rows.window(Scroll::Tail, 6).pieces().len();
    assert_eq!(again, shown, "and the same entries are the window");
    assert_eq!(
        rows.lays(),
        shown,
        "a measure at the facts already held lays nothing"
    );
}

#[test]
fn a_measure_whose_width_moved_drops_every_row_and_reflows_once() {
    let mut rows = Rows::new();
    for entry in transcript() {
        rows.push(entry);
    }

    rows.measure(Measure::new(80, Surface::none(), None));
    let wide = rows.window(Scroll::Tail, 6).pieces().len();
    assert!(
        wide > 0,
        "a window at the tail shows the end of the transcript"
    );
    assert_eq!(rows.lays(), wide, "the first pass lays out what it shows");

    let reflowed = rows.measure(Measure::new(40, Surface::none(), None));
    assert!(
        reflowed,
        "a measure whose width moved is a band that reflowed, and says so"
    );
    let narrow = rows.window(Scroll::Tail, 6).pieces().len();
    assert!(narrow > 0, "and the band is drawn again at the new width");
    assert_eq!(
        rows.lays(),
        wide + narrow,
        "the one call drops every laid row and lays each visible entry out once"
    );

    let newest = rows.len() - 1;
    rows.rows(newest);
    assert_eq!(
        rows.lays(),
        wide + narrow,
        "and reading them back costs no third layout"
    );
}

#[test]
fn a_measure_whose_surface_or_ground_moved_drops_every_row_without_a_reflow() {
    let tree = tempfile::tempdir().expect("a temp workspace");
    let drawn = Surface::of(None, CellSize::new(10, 20), true, false);

    let mut rows = Rows::new();
    for entry in transcript() {
        rows.push(entry);
    }
    rows.measure(Measure::new(80, Surface::none(), None));
    let plain = rows.window(Scroll::Tail, 6).pieces().len();
    assert_eq!(
        rows.lays(),
        plain,
        "the band is laid out once, at the surface the measure gave it"
    );

    let reflowed = rows.measure(Measure::new(80, drawn.clone(), None));
    assert!(
        !reflowed,
        "a measure whose surface moved is no reflow: the width did not move"
    );
    let retuned = rows.window(Scroll::Tail, 6).pieces().len();
    assert_eq!(
        rows.lays(),
        plain + retuned,
        "a surface that moved drops every laid row and lays each visible entry out once"
    );

    let mut standing = Rows::new();
    for entry in transcript() {
        standing.push(entry);
    }
    standing.measure(Measure::new(80, drawn.clone(), None));
    let ungrounded = standing.window(Scroll::Tail, 6).pieces().len();
    assert_eq!(
        standing.lays(),
        ungrounded,
        "the band is laid out once, before a ground is handed to it"
    );

    let reflowed = standing.measure(Measure::new(80, drawn, Some(&ground(tree.path()))));
    assert!(
        !reflowed,
        "a measure whose ground moved is no reflow: the width did not move"
    );
    let stood = standing.window(Scroll::Tail, 6).pieces().len();
    assert_eq!(
        standing.lays(),
        ungrounded + stood,
        "a ground that moved drops every laid row and lays each visible entry out once"
    );
}

#[test]
fn a_measure_that_moves_one_fact_lays_once_and_a_repeat_lays_nothing() {
    let tree = tempfile::tempdir().expect("a temp workspace");
    let drawn = Surface::of(None, CellSize::new(10, 20), true, false);
    let stood = ground(tree.path());
    let mut rows = Rows::new();
    for entry in transcript() {
        rows.push(entry);
    }

    rows.measure(Measure::new(80, Surface::none(), None));
    let wide = rows.window(Scroll::Tail, 6).pieces().len();
    assert_eq!(
        rows.lays(),
        wide,
        "the band is laid out once at the width it was given"
    );

    rows.measure(Measure::new(80, Surface::none(), None));
    assert_eq!(
        rows.lays(),
        wide,
        "a width the cache already holds drops nothing and lays nothing"
    );

    rows.measure(Measure::new(40, Surface::none(), None));
    let narrow = rows.window(Scroll::Tail, 6).pieces().len();
    assert_eq!(
        rows.lays(),
        wide + narrow,
        "a measure that moves the width reflows once"
    );

    rows.measure(Measure::new(40, drawn.clone(), None));
    let retuned = rows.window(Scroll::Tail, 6).pieces().len();
    assert_eq!(
        rows.lays(),
        wide + narrow + retuned,
        "a measure that moves the surface lays the band out once"
    );
    rows.measure(Measure::new(40, drawn.clone(), None));
    assert_eq!(
        rows.lays(),
        wide + narrow + retuned,
        "a surface the cache already holds lays nothing"
    );

    rows.measure(Measure::new(40, drawn.clone(), Some(&stood)));
    let grounded = rows.window(Scroll::Tail, 6).pieces().len();
    assert_eq!(
        rows.lays(),
        wide + narrow + retuned + grounded,
        "a measure that moves the ground lays the band out once"
    );
    rows.measure(Measure::new(40, drawn, Some(&stood)));
    assert_eq!(
        rows.lays(),
        wide + narrow + retuned + grounded,
        "a ground the cache already holds lays nothing"
    );
}

#[test]
fn scrolling_the_whole_transcript_lays_each_entry_out_once() {
    let history = 260;
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    for which in 1..=history {
        rows.push(thought(which));
    }

    let room = 40;
    let mut back = 0;
    loop {
        let window = rows.window(Scroll::Back(back), room);
        let expected = u32::from(room).min(history - back.min(history));
        assert_eq!(
            u32::from(rows_shown(&window)),
            expected,
            "the window {back} rows back shows exactly the rows it has"
        );
        assert!(
            rows.lays() <= history as usize,
            "an entry was laid out twice: {} layouts after {back} rows back",
            rows.lays()
        );
        let at_head = window
            .pieces()
            .first()
            .is_some_and(|piece| piece.entry == 0 && piece.skip == 0);
        if at_head {
            break;
        }
        back += u32::from(room);
        assert!(
            back < 4 * history,
            "the walk back never reached the head of the transcript"
        );
    }
    assert_eq!(
        rows.lays(),
        history as usize,
        "the whole history was laid out, one entry at a time"
    );

    for back in (0..=260).rev() {
        rows.window(Scroll::Back(back), room);
    }
    assert_eq!(
        rows.lays(),
        history as usize,
        "scrolling a cached history costs no layout at all"
    );
}

#[test]
fn an_entry_above_the_window_is_never_laid_out() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    for which in 1..=250 {
        rows.push(thought(which));
    }

    let window = rows.window(Scroll::Tail, 40);
    let shown = window.pieces().len();
    assert_eq!(
        shown, 40,
        "a one-row entry each, so the last 40 are the window"
    );
    assert_eq!(rows.lays(), shown, "and nothing above them was laid out");
    assert!(
        rows.lays() < 250,
        "a 250-entry transcript on a 40-row terminal pays for {} entries",
        rows.lays()
    );
}

#[test]
fn the_whole_height_costs_a_layout_only_for_what_it_has_not_seen() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    for which in 1..=250 {
        rows.push(thought(which));
    }
    rows.window(Scroll::Tail, 40);

    assert_eq!(rows.height(), 250);
    assert_eq!(
        rows.lays(),
        250,
        "measuring everything lays out everything it lacks"
    );
    assert_eq!(rows.height(), 250);
    assert_eq!(rows.lays(), 250, "and the second measurement is free");
}

#[test]
fn every_row_but_a_fences_line_and_the_markers_own_fits_the_width_it_was_laid_out_for() {
    let secrets = SecretSet::default();
    let entries = [
        turn(1000),
        Entry::Call {
            turn: 1,
            id: None,
            name: secrets.redact("a-tool-whose-name-is-longer-than-the-band-it-is-drawn-in"),
            arguments: secrets.redact(""),
        },
        Entry::Result {
            turn: 1,
            id: None,
            name: secrets.redact("bash"),
            text: secrets.redact("unbreakableandunforgivingwordthatnospacecansplit\n日本語の答え"),
            bytes: u64::MAX,
            elapsed_ms: u64::MAX,
            exit: Some(Exit::Code(u8::MAX.into())),
        },
        Entry::Assistant {
            turn: 1,
            text: secrets.redact(""),
        },
        Entry::Prompt {
            text: secrets.redact("a prompt whose words are longer than the band it is drawn in"),
        },
        Entry::Reasoning {
            turn: 1,
            text: secrets
                .redact("a thought, in its own gutter\nand its own ink\n```\nand a fence\n"),
        },
        answer(1),
    ];

    for cols in [2, 3, 5, 6, 7, 8, 40, 120] {
        for entry in &entries {
            for row in layout(entry, cols) {
                if row.fence().is_some() {
                    continue;
                }
                let drawn = row.width();
                assert!(
                    drawn <= cols,
                    "a row {drawn} columns wide was laid out for {cols}: {row:?}"
                );
            }
        }

        let mut live = Rows::new();
        live.measure(Measure::new(cols, Surface::none(), None));
        let head = Pulse::live(4_200).head();
        live.text("a braille marker at the head of the newest answer, and its words");
        live.live(Some(&head));
        for (at, row) in live.rows(0).iter().enumerate() {
            let drawn = row.width();
            match at {
                0 => assert!(
                    drawn <= cols || row.cut(cols),
                    "the marker's row fits a {cols}-column band or is cut at its edge, and is \
                     never drawn past it uncut: {row:?}"
                ),
                _ => assert!(
                    drawn <= cols,
                    "a row {drawn} columns wide was laid out for the marker's answer at {cols}: \
                     {row:?}"
                ),
            }
        }
    }
}

#[test]
fn a_copy_of_a_folded_fence_is_the_whole_fence_line_for_line_and_no_marker_row_of_it() {
    let code: Vec<String> = (1..=20)
        .map(|at| format!("let line_{at} = {at};"))
        .collect();
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(answered(&format!("```rust\n{}\n```", code.join("\n"))));

    let (fence, drawn) = {
        let laid = rows.rows(0);
        let fence = laid
            .iter()
            .find_map(|row| row.fence())
            .expect("a fence of twenty rows is a fence on the band")
            .id();
        (
            fence,
            laid.iter()
                .filter(|row| row.line_of(fence))
                .map(words)
                .collect::<Vec<String>>(),
        )
    };

    assert_eq!(
        drawn.len(),
        12,
        "the fence is drawn as eight rows, the row counting what it keeps back and three: {drawn:?}"
    );
    assert_eq!(
        drawn[8], "▏ ⋯ 9 rows kept back",
        "the ninth row of it counts the rows kept back out of a reader's eyes: {drawn:?}"
    );
    assert_eq!(
        rows.source(0, fence).as_deref(),
        Some(code.join("\n").as_str()),
        "and a copy of it is the fence it was written with, line for line, the marker row no line \
         of what the reader pastes"
    );
}

#[test]
fn a_fences_count_of_rows_kept_back_is_the_shape_and_the_words_a_results_count_is() {
    let code: Vec<String> = (1..=20)
        .map(|at| format!("let line_{at} = {at};"))
        .collect();
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(answered(&format!("```rust\n{}\n```", code.join("\n"))));

    let counting = |laid: &[Row]| {
        let row = laid
            .iter()
            .find(|row| words(row).contains("kept back"))
            .unwrap_or_else(|| {
                let said: Vec<String> = laid.iter().map(words).collect();
                panic!("no row counting rows kept back: {said:?}")
            });
        (words(row), inks(row))
    };
    let (fence, fence_inks) = counting(rows.rows(0));
    let (result, result_inks) = counting(&layout(&long_result(1), 80));

    assert_eq!(
        (fence.as_str(), result.as_str()),
        ("▏ ⋯ 9 rows kept back", "⋯ 18 rows kept back"),
        "each fold counts its own rows back behind the frame's own glyph"
    );
    let counted = |said: &str| {
        let (_, counted) = said
            .split_once('⋯')
            .expect("the fold's glyph opens the count");
        let (number, words) = counted
            .trim_start()
            .split_once(' ')
            .expect("a count of its own and the words that say what it counts");
        assert!(
            number.chars().all(|glyph| glyph.is_ascii_digit()),
            "the glyph is followed by the number it counts: {said:?}"
        );
        words.to_owned()
    };
    assert_eq!(
        counted(&fence),
        counted(&result),
        "and a fence's count is the same shape and the same words as a result's: {fence:?}, \
         {result:?}"
    );
    assert_eq!(
        fence_inks, result_inks,
        "drawn in the same inks, the glyph and its words in the dim ink a fold is counted in: \
         {fence:?}, {result:?}"
    );
}

fn fence_ids(rows: &mut Rows, at: usize) -> Vec<usize> {
    let mut ids: Vec<usize> = rows
        .rows(at)
        .iter()
        .filter_map(|row| row.fence().map(Fence::id))
        .collect();
    ids.dedup();
    ids
}

fn drawn_of(rows: &mut Rows, at: usize, fence: usize) -> Vec<String> {
    rows.rows(at)
        .iter()
        .filter(|row| row.line_of(fence))
        .map(words)
        .collect()
}

#[test]
fn a_folded_fence_opens_on_the_key_a_fold_is_opened_with_and_closes_again_to_its_head_count_and_tail()
 {
    let code: Vec<String> = (1..=20)
        .map(|at| format!("let line_{at} = {at};"))
        .collect();
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(answered(&format!("```rust\n{}\n```", code.join("\n"))));
    let folded = drawn_of(&mut rows, 0, 0);

    assert!(rows.toggle_fence(0, 0), "the reader opens the fence");
    let opened = drawn_of(&mut rows, 0, 0);
    let mut whole = vec![String::from("▏ let line_1 = 1;")];
    whole.extend(code[1..].iter().map(|line| format!("▏ {line}")));
    assert_eq!(
        opened, whole,
        "the fence the reader opened is drawn whole, where its head and its count stood: {folded:?}"
    );
    assert_eq!(
        rows.source(0, 0).as_deref(),
        Some(code.join("\n").as_str()),
        "and a copy of it is the whole fence, as a copy of a folded one is"
    );

    assert!(rows.toggle_fence(0, 0), "and the same key closes it again");
    assert_eq!(
        drawn_of(&mut rows, 0, 0),
        folded,
        "back to the head, the count of rows kept back and the tail it was drawn as"
    );
}

#[test]
fn a_fence_the_reader_opened_stays_open_through_a_reflow_and_one_left_closed_stays_closed() {
    let code: Vec<String> = (1..=20)
        .map(|at| format!("let line_{at} = {at};"))
        .collect();
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(answered(&format!(
        "```rust\n{}\n```\n\n```rust\n{}\n```",
        code.join("\n"),
        code.join("\n")
    )));

    assert!(rows.toggle_fence(0, 0), "the reader opens the first fence");
    let opened = drawn_of(&mut rows, 0, 0);
    let closed = drawn_of(&mut rows, 0, 1);

    rows.measure(Measure::new(72, Surface::none(), None));
    assert_eq!(
        drawn_of(&mut rows, 0, 0),
        opened,
        "the fence the reader opened is laid again at the narrower width and stays open"
    );
    assert_eq!(
        drawn_of(&mut rows, 0, 1),
        closed,
        "and the fence they left closed is laid again folded"
    );
}

#[test]
fn two_fences_in_one_answer_open_and_close_apart() {
    let code: Vec<String> = (1..=20)
        .map(|at| format!("let line_{at} = {at};"))
        .collect();
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(answered(&format!(
        "```rust\n{}\n```\n\n```rust\n{}\n```",
        code.join("\n"),
        code.join("\n")
    )));
    let folded = drawn_of(&mut rows, 0, 0);
    assert_eq!(
        fence_ids(&mut rows, 0),
        vec![0, 1],
        "the answer holds two fences"
    );

    assert!(rows.toggle_fence(0, 1), "the reader opens the second fence");
    assert_eq!(
        drawn_of(&mut rows, 0, 0),
        folded,
        "and the fence beside it keeps the fold it was left with"
    );
    assert_eq!(
        drawn_of(&mut rows, 0, 1).len(),
        20,
        "the second is drawn whole"
    );

    assert!(rows.toggle_fence(0, 1), "and the second closes again");
    assert!(rows.toggle_fence(0, 0), "as the first opens on its own");
    assert_eq!(
        drawn_of(&mut rows, 0, 0).len(),
        20,
        "the first is drawn whole"
    );
    assert_eq!(
        drawn_of(&mut rows, 0, 1),
        folded,
        "and the second is still folded, opened apart from its neighbour"
    );
}

#[test]
fn a_fence_still_arriving_is_never_opened_because_it_is_never_folded() {
    let code: Vec<String> = (1..=20)
        .map(|at| format!("let line_{at} = {at};"))
        .collect();
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.text(&format!("```rust\n{}", code.join("\n")));
    rows.live(None);
    let arriving = rows.rows(0).len();

    assert!(
        !rows.toggle_fence(0, 0),
        "a fence still arriving is drawn whole and has no fold to open"
    );
    assert_eq!(
        rows.rows(0).len(),
        arriving,
        "so no row of it changes for the key"
    );
}

#[test]
fn no_row_of_a_fence_never_folded_changes_for_the_key_that_opens_a_fold() {
    let code: Vec<String> = (1..=2).map(|at| format!("let line_{at} = {at};")).collect();
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(answered(&format!("```rust\n{}\n```", code.join("\n"))));
    let short = drawn_of(&mut rows, 0, 0);

    assert!(
        !rows.toggle_fence(0, 0),
        "a fence of two rows is never folded, so there is no fold of it to open"
    );
    assert_eq!(
        drawn_of(&mut rows, 0, 0),
        short,
        "and no row of it is drawn differently"
    );
}

fn answered(text: &str) -> Entry {
    Entry::Assistant {
        turn: 1,
        text: SecretSet::default().redact(text),
    }
}

const TWO_FENCES: &str = "```rust\nlet a_line_wider_than_the_band_it_is_drawn_in = 1;\n```\n\n\
                           between the two fences\n\n```rust\nlet short = 2;\n```";

fn walks(rows: &mut Rows, at: usize) -> Vec<(Option<usize>, u16)> {
    rows.rows(at)
        .iter()
        .map(|row| {
            (
                row.fence().map(Fence::id),
                row.fence().map_or(0, Fence::walk),
            )
        })
        .collect()
}

fn walked(rows: &[(Option<usize>, u16)], fence: usize) -> Vec<u16> {
    rows.iter()
        .filter(|(id, _)| *id == Some(fence))
        .map(|(_, walk)| *walk)
        .collect()
}

#[test]
fn a_walk_moves_every_row_of_one_fence_and_leaves_the_other_fence_and_the_other_entry_alone() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(20, Surface::none(), None));
    rows.push(answered(TWO_FENCES));
    rows.push(answered(TWO_FENCES));
    let before = walks(&mut rows, 0);
    let beside = walks(&mut rows, 1);
    assert!(
        !walked(&before, 0).is_empty() && !walked(&before, 1).is_empty(),
        "the answer holds two fences to walk: {before:?}"
    );

    assert!(rows.sideways(0, 0, Sideways::Forward));
    let moved = walks(&mut rows, 0);
    assert_eq!(
        walked(&moved, 0),
        vec![8; walked(&before, 0).len()],
        "every row of the fence the reader walked moved by the one step: {moved:?}"
    );
    assert_eq!(
        walked(&moved, 1),
        vec![0; walked(&before, 1).len()],
        "and the fence beside it did not move"
    );
    assert_eq!(
        walks(&mut rows, 1),
        beside,
        "and no row of the entry beside it moved either"
    );
    assert!(rows.sideways(0, 0, Sideways::Back), "the walk goes back");
    assert_eq!(walks(&mut rows, 0), before, "and the fence is where it was");
}

#[test]
fn a_fence_walked_as_far_as_its_widest_line_goes_no_further() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(20, Surface::none(), None));
    rows.push(answered(TWO_FENCES));
    let widest = rows
        .rows(0)
        .iter()
        .filter(|row| row.fence().map(Fence::id) == Some(0))
        .map(Row::width)
        .max()
        .expect("a fence with a line of it drawn");

    let mut steps = 0;
    while rows.sideways(0, 0, Sideways::Forward) {
        steps += 1;
        assert!(steps < 40, "the walk ran past the widest line of its fence");
    }
    assert!(steps > 0, "a fence wider than the band is walked at all");
    assert_eq!(
        walked(&walks(&mut rows, 0), 0).into_iter().max(),
        Some(widest.saturating_sub(20)),
        "the walk stops where the tail of the widest line stands at the band's edge"
    );
    assert!(
        !rows.sideways(0, 0, Sideways::Forward),
        "and a fence walked that far goes no further"
    );
}

#[test]
fn a_walk_outlives_a_line_laid_again_and_a_width_change_drops_it() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(20, Surface::none(), None));
    rows.text("```rust\nlet a_line_wider_than_the_band_it_is_drawn_in = 1;\n");
    rows.live(None);
    assert!(
        rows.sideways(0, 0, Sideways::Forward),
        "the line the run is still writing is wider than the band, so the reader walks it"
    );

    rows.text("and a word more");
    rows.live(None);
    assert_eq!(
        walked(&walks(&mut rows, 0), 0).into_iter().max(),
        Some(8),
        "the fragment the wire sent laid the line again, and the reader's walk is still on it"
    );

    rows.measure(Measure::new(24, Surface::none(), None));
    assert!(
        walked(&walks(&mut rows, 0), 0)
            .iter()
            .all(|walk| *walk == 0),
        "a width change drops the walk with the rows it was made at"
    );
}

#[test]
fn the_readers_own_words_open_the_exchange_and_no_row_names_them() {
    let secrets = SecretSet::default();
    let rows = layout(
        &Entry::Prompt {
            text: secrets.redact("triage this"),
        },
        40,
    );

    assert_eq!(
        words(&rows[0]),
        "",
        "a prompt laid out on its own opens on a blank row: {:?}",
        rows[0]
    );
    assert_eq!(
        words(&rows[1]),
        "┃›triage this",
        "and its own words follow down the spine they are quoted by, with the sigil in the column \
         beside it"
    );
    assert_eq!(inks(&rows[1]), [Ink::Accent, Ink::Plain]);
    assert_eq!(
        rows.len(),
        2,
        "and nothing stands above the words but that row"
    );
    assert!(
        !rows.iter().any(|row| words(row).contains('─')),
        "no row of the exchange draws a rule: {:?}",
        rows.iter().map(words).collect::<Vec<String>>()
    );
}

#[test]
fn a_prompt_row_claims_the_bands_whole_width_as_its_plate() {
    let palette = Palette::TRUECOLOR;
    let area = Rect::new(0, 0, 40, 1);
    let well = Row::of([(String::from("a word of the conversation"), Ink::Muted)]);
    let asked =
        Row::of([(String::from("the reader's own words"), Ink::Plain)]).standing(Band::Prompt);

    assert_eq!(
        asked.stands_on(),
        Some(Band::Prompt),
        "a row handed a band stands on it"
    );
    assert_eq!(
        well.stands_on(),
        None,
        "and a row handed none stands on none"
    );

    for (row, ground) in [
        (&asked, palette.band(Band::Prompt)),
        (&well, palette.band(Band::Well)),
    ] {
        let mut buffer = Buffer::empty(area);
        pen::claim(&mut buffer, area, palette.ground(Some(Band::Well)));
        row.paint(
            area,
            &mut buffer,
            &palette,
            &mut Links::none(),
            &mut Sizes::none(),
        );
        for x in area.x..area.right() {
            let cell = buffer.cell((x, 0)).expect("a cell of the band");
            assert_eq!(
                cell.bg, ground,
                "column {x} of {row:?} is drawn on {:?}: a prompt's plate runs the band whole, \
                 its last two columns its own padding, and a row handed no band is drawn exactly \
                 as it was, over the ground it found",
                cell.bg
            );
        }
    }
}

#[test]
fn the_thumb_stands_on_the_padding_of_the_plate_a_prompt_is_read_on() {
    let palette = Palette::TRUECOLOR;
    let area = Rect::new(0, 0, 40, 4);
    let thumb = thumb_of(80, area.height, Scroll::Back(1))
        .expect("a band of four rows of an eighty-row transcript has a thumb");
    let y = thumb.rows().start;
    let asked =
        Row::of([(String::from("the reader's own words"), Ink::Plain)]).standing(Band::Prompt);
    let mut buffer = Buffer::empty(area);
    pen::claim(&mut buffer, area, palette.ground(Some(Band::Well)));
    asked.paint(
        Rect {
            height: 1,
            y,
            ..area
        },
        &mut buffer,
        &palette,
        &mut Links::none(),
        &mut Sizes::none(),
    );
    thumb.paint(area, y, &mut buffer, &palette);

    let cell = buffer
        .cell((area.right() - MARGIN, y))
        .expect("the thumb's column of the band");
    assert_eq!(
        cell.symbol(),
        THUMB.to_string(),
        "the band's margin holds the thumb in its first column, however wide the plate under it"
    );
    assert_eq!(
        cell.bg,
        palette.band(Band::Prompt),
        "the thumb stands on the well where a row of the conversation is read, and on the \
         plate's own padding where a prompt's words are: the plate runs the band whole"
    );
}

#[test]
fn a_sent_prompt_draws_its_spine_down_every_row_it_occupies() {
    let rows = layout(
        &Entry::Prompt {
            text: SecretSet::default().redact(
                "triage the retry test, and say which line of the patch the test disagrees with",
            ),
        },
        40,
    );
    let said: Vec<String> = rows.iter().map(words).collect();
    assert!(
        rows.len() > 2,
        "a prompt wider than the band is more than one row of words: {said:?}"
    );
    assert_eq!(
        words(&rows[0]),
        "",
        "the row that separates the exchange from the one above it is a blank row of the well, \
         with no spine and no sigil: {:?}",
        rows[0]
    );

    for (at, row) in rows[1..].iter().enumerate() {
        assert_eq!(
            drawn_at(row, 0),
            Some('┃'),
            "row {at} of the prompt's words opens on the spine every row of them is quoted by: \
             {said:?}"
        );
        assert_eq!(
            words_column(row),
            Some(2),
            "and its words begin in the column an answer's prose begins in: {row:?}"
        );
        assert_eq!(
            inks(row),
            [Ink::Accent, Ink::Plain],
            "the spine is drawn in the accent and the reader's own words in the plain ink: {row:?}"
        );
    }
    assert_eq!(
        drawn_at(&rows[1], 1),
        Some('›'),
        "the sigil stands in the column beside the spine on the row the prompt is asked on: {:?}",
        rows[1]
    );
    for (at, row) in rows[2..].iter().enumerate() {
        assert_eq!(
            drawn_at(row, 1),
            Some(' '),
            "and every row under it holds a blank in that column, so the prompt reads as one \
             quoted block: row {at} is {row:?}"
        );
    }
}

#[test]
fn no_row_of_an_answer_a_call_a_result_or_a_stop_draws_a_spine_in_its_first_column() {
    let entries = [
        answer(1),
        call(1),
        result(1, Exit::Code(0)),
        result(1, Exit::Code(1)),
        stop_entry(Stop::Cancelled),
        stop_entry(failed()),
    ];

    for entry in entries {
        for row in layout(&entry, 40) {
            assert_ne!(
                drawn_at(&row, 0),
                Some('┃'),
                "a row of {entry:?} draws the spine a prompt's words are quoted by, and the \
                 spine belongs to the reader's own words alone: {row:?}"
            );
        }
    }
}

#[test]
fn the_prompt_stands_on_the_prompt_band_and_no_other_row_stands_on_one() {
    let secrets = SecretSet::default();
    for cols in [40, 8, 3, 2] {
        let rows = layout(
            &Entry::Prompt {
                text: secrets.redact(
                    "triage the retry test, and say which line of the patch it disagrees with",
                ),
            },
            cols,
        );
        assert_eq!(
            rows[0].stands_on(),
            None,
            "the blank row that separates an exchange from the one above it is a row of the well \
             and never of the prompt at {cols} columns: {:?}",
            rows[0]
        );
        for row in &rows[1..] {
            assert_eq!(
                row.stands_on(),
                Some(Band::Prompt),
                "every row the prompt's words occupy stands on the prompt band at {cols} \
                 columns, a band too narrow for the gutter included: {row:?}"
            );
        }
    }

    for entry in every_kind(&secrets) {
        if matches!(entry, Entry::Prompt { .. }) {
            continue;
        }
        for row in layout(&entry, 40) {
            assert_eq!(
                row.stands_on(),
                None,
                "a row of {entry:?} stands on the ground the band it is read in lays under it, \
                 and a band of its own is what the reader's own words alone wear: {row:?}"
            );
        }
    }
}

fn band(entries: Vec<Entry>, cols: u16, rows: u16) -> Vec<String> {
    let mut view = View::of(
        Capabilities::default(),
        facts::Facts::default().asked(),
        Transcript::of(entries),
    );
    above_the_composer(&mut view, cols, rows)
}

fn above_the_composer(view: &mut View, cols: u16, rows: u16) -> Vec<String> {
    let frame = frame::painted(view, cols, rows);
    let composer = frame
        .told()
        .layout()
        .expect("a pass that drew a frame hands back the frame it laid out")
        .composer;
    frame.words()[..usize::from(composer.y)].to_vec()
}

#[test]
fn a_prompt_opens_under_a_blank_row_unless_it_opens_the_band() {
    let turn = |said: &str| Entry::Assistant {
        turn: 1,
        text: SecretSet::default().redact(said),
    };
    let drawn = band(
        vec![
            asked_for(1),
            turn("one answer"),
            asked_for(2),
            call(2),
            timed(2, 4_100),
            call(2),
            timed(2, 100),
            call(2),
            timed(2, 100),
            asked_for(3),
            turn("three answer"),
            stop_entry(Stop::Cancelled),
            asked_for(4),
            turn("four answer"),
        ],
        60,
        24,
    );
    let whole = drawn.join("\n");
    let prompt = |which: u32| {
        let said = format!("┃›prompt {which}");
        drawn
            .iter()
            .position(|row| row.contains(&said))
            .unwrap_or_else(|| panic!("the band draws {said:?}: {whole}"))
    };

    assert_eq!(
        prompt(1),
        0,
        "the first exchange of a conversation has nothing above it to be separated from: {whole}"
    );
    assert_eq!(
        drawn[0], "┃›prompt 1",
        "so the prompt's own words open the band: {whole}"
    );
    for (which, after) in [
        (2, "an answer"),
        (3, "a settled work of one row"),
        (4, "a stop"),
    ] {
        assert_eq!(
            drawn[prompt(which) - 1],
            "",
            "the prompt that stands after {after} has one blank row above it: {whole}"
        );
        assert_ne!(
            drawn[prompt(which) - 2],
            "",
            "and no more than one: {whole}"
        );
    }
    assert_eq!(
        drawn[prompt(2) + 1],
        "⋯ 3 calls · 4.3 s",
        "and no blank row stands between a prompt and the work it asked: {whole}"
    );
    assert_eq!(
        drawn[prompt(3) - 2],
        "⋯ 3 calls · 4.3 s",
        "the work the second prompt asked is the one row it settled as, and the blank row under \
         it is the third prompt's own: {whole}"
    );
    assert!(
        !drawn.iter().any(|row| row.starts_with('─')),
        "no row of the band opens on a rule of its own: {whole}"
    );
}

#[test]
fn a_turn_draws_no_row_at_any_width() {
    for cols in [120, 40, 20, 8, 3, 1] {
        let drawn = layout(&turn(3), cols);
        assert!(
            drawn.is_empty(),
            "a turn is no row of the exchange at {cols} columns: {drawn:?}"
        );
    }
}

fn settled_frame(entries: Vec<Entry>, stop: &Stop, cols: u16, rows: u16) -> Vec<String> {
    let mut view = View::of(
        Capabilities::default(),
        facts::Facts::default()
            .asked()
            .pulsed(Some(Pulse::settled(stop, 1_200))),
        Transcript::of(entries),
    );
    view.stopped(stop);
    above_the_composer(&mut view, cols, rows)
}

#[test]
fn three_exchanges_are_three_prompts_and_three_answers_and_no_row_saying_a_run_ended() {
    let secrets = SecretSet::default();
    let mut entries = Vec::new();
    for which in 1..=3 {
        entries.push(Entry::Prompt {
            text: secrets.redact(format!("prompt {which}")),
        });
        entries.push(turn(which));
        entries.push(Entry::Assistant {
            turn: which,
            text: secrets.redact(format!("answer {which}")),
        });
        entries.push(Entry::Stop { stop: Stop::Final });
    }
    let drawn = settled_frame(entries, &Stop::Final, 60, 20);
    let whole = drawn.join("\n");

    let asked = drawn
        .iter()
        .filter(|row| row.starts_with("┃›prompt "))
        .count();
    assert_eq!(
        asked, 3,
        "a conversation of three prompts opens on three prompts: {whole}"
    );
    assert!(
        !drawn.iter().any(|row| row.starts_with('─')),
        "and no row of the band opens on a rule of its own: {whole}"
    );
    for turn in 1..=3 {
        assert_eq!(
            drawn
                .iter()
                .filter(|row| row.contains(&format!("answer {turn}")))
                .count(),
            1,
            "and each answer the run gave stands once: {whole}"
        );
    }
    let ended = ["turn", "final", "cancelled", "max_turns", "budget", "error"];
    assert!(
        !drawn.iter().any(|row| ended
            .iter()
            .any(|word| row.contains(word) && row.starts_with(&['─', '✓', '✗'][..]))),
        "no row of the band says a run ended: {whole}"
    );
    let head = drawn
        .iter()
        .position(|row| row == "✓ 1.2s")
        .unwrap_or_else(|| panic!("the last answer wears the check the run ended on: {whole}"));
    assert_eq!(
        drawn[head + 1],
        "  answer 3",
        "and the answer it heads stands under it, in the answer's own gutter: {whole}"
    );
    assert_eq!(
        drawn[head..]
            .iter()
            .take_while(|row| !row.is_empty())
            .count(),
        2,
        "so the head and the answer under it are the last rows of the exchange: {whole}"
    );
}

#[test]
fn the_stop_row_and_the_mark_at_the_head_of_the_answer_say_one_word() {
    let secrets = SecretSet::default();
    for stop in [
        Stop::MaxTurns(Some(250)),
        Stop::Budget(Budget::Clock),
        Stop::Cancelled,
        failed(),
    ] {
        let entries = vec![
            Entry::Prompt {
                text: secrets.redact("triage this"),
            },
            Entry::Assistant {
                turn: 1,
                text: secrets.redact("the retry test is the question"),
            },
        ];
        let drawn = settled_frame(entries, &stop, 60, 12);
        let whole = drawn.join("\n");
        let word = stop.word();

        let head = drawn
            .iter()
            .position(|row| row == &format!("✗ {word} 1.2s"))
            .unwrap_or_else(|| panic!("{word} is on the head of the answer it ended: {whole}"));
        assert_eq!(
            drawn[head + 1],
            "  the retry test is the question",
            "and the answer it heads stands under it, in the answer's own gutter: {whole}"
        );
        assert!(
            drawn.iter().any(|row| row == &format!("✗ {word}")),
            "and under it the stop says the same word: {whole}"
        );
    }
}

#[test]
fn a_final_stop_lays_no_row_where_the_answer_it_ended_on_wears_the_check() {
    let secrets = SecretSet::default();
    let entries = vec![Entry::Assistant {
        turn: 1,
        text: secrets.redact("the retry test is the question"),
    }];
    let drawn = settled_frame(entries, &Stop::Final, 60, 8);
    let whole = drawn.join("\n");

    assert!(
        !drawn.iter().any(|row| row.contains("final")),
        "a run that ended on its answer says no row about ending: {whole}"
    );
    let head = drawn
        .iter()
        .position(|row| row == "✓ 1.2s")
        .unwrap_or_else(|| panic!("the check and the time the run took head the answer: {whole}"));
    assert_eq!(
        drawn[head + 1],
        "  the retry test is the question",
        "and the answer stands under it, in the answer's own gutter: {whole}"
    );
}

#[test]
fn a_run_that_drew_no_answer_draws_the_row_of_the_stop_it_ended_on() {
    let drawn = settled_frame(Vec::new(), &Stop::Cancelled, 60, 8);
    let whole = drawn.join("\n");

    assert!(
        drawn.iter().any(|row| row == "✗ cancelled"),
        "a run stopped before it answered has no answer to wear its mark, so the stop is a row \
         of its own: {whole}"
    );
}

fn words_column(row: &Row) -> Option<u16> {
    let cells = painted_row(row, row.width().max(1));
    (0..row.width()).find(|column| {
        glyph_at(&cells, *column)
            .is_some_and(|glyph| glyph.is_alphanumeric() || matches!(glyph, '•' | '·'))
    })
}

fn every_kind(secrets: &SecretSet) -> Vec<Entry> {
    vec![
        Entry::Prompt {
            text: secrets.redact("triage the retry test"),
        },
        Entry::Call {
            turn: 1,
            id: None,
            name: secrets.redact("bash"),
            arguments: secrets.redact("ls -la"),
        },
        result(1, Exit::Code(0)),
        Entry::Reasoning {
            turn: 2,
            text: secrets.redact("the fence is the question"),
        },
        Entry::Assistant {
            turn: 2,
            text: secrets
                .redact("Here is the rule:\n```rust\nfn main() {\n}\n```\nand the prose goes on."),
        },
    ]
}

#[test]
fn every_entrys_words_begin_in_one_column() {
    let secrets = SecretSet::default();
    for cols in [120, 80, 40, 20, 8, 3] {
        for entry in every_kind(&secrets) {
            let mut said = 0;
            for row in layout(&entry, cols) {
                let Some(column) = words_column(&row) else {
                    continue;
                };
                said += 1;
                assert_eq!(
                    column, 2,
                    "a row of {entry:?} at {cols} columns begins its words at {column}: {row:?}"
                );
            }
            assert!(said > 0, "{entry:?} at {cols} columns says no word at all");
        }
    }
}

fn drawn_at(row: &Row, column: u16) -> Option<char> {
    glyph_at(&painted_row(row, row.width().max(1)), column)
}

#[test]
fn the_marker_that_says_what_a_row_is_stands_in_the_gutter() {
    let secrets = SecretSet::default();
    let prompt = layout(
        &Entry::Prompt {
            text: secrets.redact("triage this"),
        },
        40,
    );
    let flight = layout(&call(1), 60);
    let ok = layout(&result(1, Exit::Code(0)), 60);
    let failed = layout(&result(1, Exit::Code(1)), 60);
    let thought = layout(
        &Entry::Reasoning {
            turn: 1,
            text: secrets.redact("a thought"),
        },
        60,
    );
    let answer = layout(
        &Entry::Assistant {
            turn: 2,
            text: secrets.redact("prose\n```rust\nfn main()\n```\n"),
        },
        60,
    );
    let block = answer
        .iter()
        .find(|row| drawn_at(row, 0) == Some('▏'))
        .expect("the fence is rows of its own");

    let marked = [
        (&flight[0], '…'),
        (&ok[0], '✓'),
        (&failed[0], '✗'),
        (&thought[0], '│'),
        (&answer[0], ' '),
        (block, '▏'),
    ];
    for (row, marker) in marked {
        assert_eq!(
            drawn_at(row, 0),
            Some(marker),
            "the marker {marker:?} is not the row's first column: {row:?}"
        );
        assert_eq!(
            drawn_at(row, 1),
            Some(' '),
            "the gutter is two cells, one glyph and one blank: {row:?}"
        );
        assert_eq!(
            words_column(row),
            Some(2),
            "and the words begin past it: {row:?}"
        );
    }

    assert_eq!(
        drawn_at(&prompt[1], 0),
        Some('┃'),
        "the reader's own words are quoted by a spine of their own rather than set in the gutter \
         an answer is: {:?}",
        prompt[1]
    );
    assert_eq!(
        drawn_at(&prompt[1], 1),
        Some('›'),
        "and the sigil stands in the column beside it: {:?}",
        prompt[1]
    );
    assert_eq!(
        words_column(&prompt[1]),
        Some(2),
        "so the prompt's words begin where an answer's prose does: {:?}",
        prompt[1]
    );
}

#[test]
fn a_row_too_narrow_for_a_marker_gives_up_the_marker_before_it_cuts_a_word() {
    let secrets = SecretSet::default();
    let thought = Entry::Reasoning {
        turn: 1,
        text: secrets.redact("thought"),
    };
    for (entry, marker) in [
        (result(1, Exit::Code(0)), '✓'),
        (result(1, Exit::Code(1)), '✗'),
        (call(1), '…'),
        (thought, '│'),
        (
            Entry::Assistant {
                turn: 1,
                text: secrets.redact("```rust\nfn main()\n```"),
            },
            '▏',
        ),
    ] {
        for row in layout(&entry, 2) {
            let said = words(&row);
            let Some(first) = said.chars().next() else {
                continue;
            };
            assert_eq!(
                glyph_at(&painted_row(&row, 2), 0),
                Some(first),
                "a band of two columns holds no gutter: {row:?}"
            );
            assert!(
                !said.contains(marker),
                "the marker {marker:?} is given up rather than the words: {row:?}"
            );
        }

        for row in layout(&entry, 2) {
            if row.fence().is_some() {
                continue;
            }
            assert!(
                row.width() <= 2,
                "a row of two columns holds no word past them: {row:?}"
            );
        }

        let narrow = layout(&entry, 3);
        let head = narrow
            .iter()
            .find(|row| !words(row).trim().is_empty())
            .unwrap_or_else(|| panic!("three columns hold a word: {narrow:?}"));
        assert_eq!(
            drawn_at(head, 0),
            Some(marker),
            "the first row of words holds the marker {marker:?}: {head:?}"
        );
        assert_eq!(drawn_at(head, 1), Some(' '), "and its blank: {head:?}");
        assert_eq!(
            head.width(),
            3,
            "with one column of words at 2 and no more: {head:?}"
        );
        assert_eq!(
            words_column(head),
            Some(2),
            "the words follow the marker: {head:?}"
        );
    }

    let prompt = Entry::Prompt {
        text: secrets.redact("prompt"),
    };
    for row in layout(&prompt, 2) {
        assert!(
            !words(&row).contains('┃') && !words(&row).contains('›'),
            "a band of two columns gives up the spine and the sigil rather than a word: {row:?}"
        );
    }
    let narrow = layout(&prompt, 3);
    let head = &narrow[1];
    assert_eq!(
        drawn_at(head, 0),
        Some('┃'),
        "three columns hold the spine of a prompt beside its sigil and one word: {head:?}"
    );
    assert_eq!(
        drawn_at(head, 1),
        Some('›'),
        "and the sigil stands in the column past the spine: {head:?}"
    );
    assert_eq!(
        words_column(head),
        Some(2),
        "so the words begin where an answer's prose does: {head:?}"
    );
}

#[test]
fn a_marker_takes_a_row_of_its_own_and_no_column_of_the_answer() {
    let head = Pulse::live(4_200).head();
    let mut rows = Rows::new();
    rows.text("the answer's own words");

    for cols in 4..=24 {
        rows.measure(Measure::new(cols, Surface::none(), None));
        rows.live(Some(&head));
        let marked: Vec<String> = rows.rows(0).iter().map(words).collect();
        rows.live(None);
        let bare: Vec<String> = rows.rows(0).iter().map(words).collect();
        assert_eq!(
            &marked[1..],
            &bare[..],
            "the marker of a {cols}-column band takes the head's own row and no column of the \
             answer, whose every row wraps where it wrapped without one"
        );
    }
}

#[test]
fn a_code_block_keeps_its_bar_in_the_gutter() {
    let rows = layout(
        &Entry::Assistant {
            turn: 1,
            text: SecretSet::default().redact(
                "The rule is one line:\n```rust\nfn main() {\nlet x = 1;\n}\n```\nand back to prose.",
            ),
        },
        40,
    );

    assert_eq!(
        rows.iter().map(words).collect::<Vec<String>>(),
        [
            String::from("  The rule is one line:"),
            String::new(),
            format!("▏ rust {}⧉", "─".repeat(32)),
            String::from("▏ fn main() {"),
            String::from("▏ let x = 1;"),
            String::from("▏ }"),
            format!("▏ {}", "─".repeat(38)),
            String::new(),
            String::from("  and back to prose."),
        ],
        "the bar of a block stands in the answer's gutter and never past it"
    );
    for row in &rows[2..6] {
        assert_eq!(drawn_at(row, 0), Some('▏'), "the block's own bar: {row:?}");
        assert_eq!(drawn_at(row, 1), Some(' '), "and its blank: {row:?}");
        assert!(
            drawn_at(row, 2).is_some(),
            "so the code's words begin where the answer's do: {row:?}"
        );
    }
    assert_eq!(
        words_column(&rows[8]),
        Some(2),
        "and the prose the fence closed under begins there too: {:?}",
        rows[8]
    );
}

#[test]
fn a_thought_keeps_its_bar_in_the_gutter_and_its_own_ink() {
    let rows = layout(
        &Entry::Reasoning {
            turn: 1,
            text: SecretSet::default()
                .redact("the fence is the question: a fence still open is code"),
        },
        24,
    );

    assert!(rows.len() > 1, "a thought wider than the band is rows");
    for row in &rows {
        assert_eq!(drawn_at(row, 0), Some('│'), "the bar of a thought: {row:?}");
        assert_eq!(drawn_at(row, 1), Some(' '), "and its blank: {row:?}");
        assert_eq!(
            words_column(row),
            Some(2),
            "the thought's words stand behind the bar and not past it: {row:?}"
        );
        assert_eq!(
            inks(row),
            [Ink::Dim, Ink::Muted],
            "the bar is dim and the words it holds are muted: {row:?}"
        );
    }
}

#[test]
fn an_entry_with_nothing_to_say_is_still_one_row() {
    let secrets = SecretSet::default();
    for entry in [
        Entry::Assistant {
            turn: 1,
            text: secrets.redact(""),
        },
        Entry::Call {
            turn: 1,
            id: None,
            name: secrets.redact("bash"),
            arguments: secrets.redact(""),
        },
    ] {
        let rows: Vec<Row> = layout(&entry, 4);
        assert!(!rows.is_empty(), "{entry:?} laid out as no row at all");
    }
}

fn painted_cells(row: &Row) -> Vec<(char, Look)> {
    let buffer = painted_row(row, row.width().saturating_add(MARGIN));
    let mut cells = Vec::new();
    let mut column = 0u16;
    while column < row.width() {
        let cell = buffer
            .cell((column, 0))
            .unwrap_or_else(|| panic!("column {column} is outside the row"));
        let Some(look) = Look::of(cell, &Palette::TRUECOLOR) else {
            column = column.saturating_add(1);
            continue;
        };
        let glyph = glyph_at(&buffer, column).expect("one glyph a cell");
        cells.push((glyph, look));
        column = column.saturating_add(pen::cell(glyph).max(1));
    }
    cells
}

fn words(row: &Row) -> String {
    painted_cells(row)
        .into_iter()
        .map(|(glyph, _)| glyph)
        .collect()
}

fn inks(row: &Row) -> Vec<Ink> {
    let mut inks: Vec<Ink> = Vec::new();
    for (_, look) in painted_cells(row) {
        if inks.last() != Some(&look.ink()) {
            inks.push(look.ink());
        }
    }
    inks
}

#[test]
fn a_thought_and_an_answer_each_keep_their_own_gutter_and_ink() {
    let secrets = SecretSet::default();
    let thought = layout(
        &Entry::Reasoning {
            turn: 1,
            text: secrets.redact("the fence is the question: a fence still open is code"),
        },
        60,
    );
    assert!(!thought.is_empty(), "a thought is rows like anything else");
    for row in &thought {
        assert!(
            words(row).starts_with("│ "),
            "a thought opens with its own rule: {row:?}"
        );
        assert_eq!(
            inks(row),
            [Ink::Dim, Ink::Muted],
            "a thought is read in the ink reasoning is read in: {row:?}"
        );
    }

    let answer = layout(
        &Entry::Assistant {
            turn: 1,
            text: secrets.redact("the fence is the question"),
        },
        60,
    );
    for row in &answer {
        assert_eq!(
            words(row).chars().take(2).collect::<String>(),
            String::from("  "),
            "an answer is printed from its own gutter: {row:?}"
        );
        assert!(
            inks(row).iter().all(|ink| *ink == Ink::Plain),
            "and in the frame's own ink: {row:?}"
        );
    }

    assert_eq!(
        words_column(&thought[0]),
        Some(2),
        "a thought's gutter is the width of an answer's"
    );
}

#[test]
fn a_fenced_block_is_guttered_by_its_language_and_the_prose_resumes_after_it() {
    let rows = layout(
        &Entry::Assistant {
            turn: 1,
            text: SecretSet::default().redact(
                "The closing fence is what ends a block:\n```rust\nfn main() {\n    let  x = 1;\n}\n```\nand the prose goes on.",
            ),
        },
        60,
    );

    let drawn: Vec<String> = rows.iter().map(words).collect();
    assert_eq!(
        drawn,
        [
            String::from("  The closing fence is what ends a block:"),
            String::new(),
            format!("▏ rust {}⧉", "─".repeat(52)),
            String::from("▏ fn main() {"),
            String::from("▏ │   let  x = 1;"),
            String::from("▏ }"),
            format!("▏ {}", "─".repeat(58)),
            String::new(),
            String::from("  and the prose goes on."),
        ],
        "the tag stands over the code, the code is the code it was written as behind a guide, \
         and the answer's own prose resumes after the closing fence"
    );
    assert_eq!(
        inks(&rows[2])[..2],
        [Ink::Dim, Ink::Accent],
        "the bar is the dim ink of a fact and the language tag the accent drawn faint: {:?}",
        rows[2]
    );
    assert_eq!(
        (drawn_at(&rows[3], 0), words_column(&rows[3])),
        (Some('▏'), Some(2)),
        "every row of the block keeps the block's bar in the answer's gutter: {:?}",
        rows[3]
    );
    assert_eq!(
        inks(&rows[8]),
        [Ink::Plain],
        "and the prose under the rule the fence is closed by is the answer's own ink again: {:?}",
        rows[8]
    );
}

#[test]
fn a_fence_copied_whole_is_its_source_and_no_row_of_its_chrome() {
    let mut rows = Rows::new();
    rows.push(answered(
        "a fence under prose\n```rust\nfn main() {}\n```\n",
    ));
    rows.measure(Measure::new(60, Surface::none(), None));
    rows.window(Scroll::Tail, 20);

    let copied = rows
        .source(0, 0)
        .expect("the fence the answer holds is copied whole");

    assert_eq!(
        copied, "fn main() {}",
        "a copy of a fence is the fence's own source, line for line"
    );
    for chrome in ['⧉', '─'] {
        assert!(
            !copied.contains(chrome),
            "the mark and the hairline the tag row is ruled with are the block's chrome, and \
             neither reaches the clipboard: {copied:?}"
        );
    }
}

#[test]
fn a_fence_that_is_still_open_draws_the_rest_of_the_answer_as_code() {
    let rows = layout(
        &Entry::Assistant {
            turn: 1,
            text: SecretSet::default()
                .redact("Here is the rule:\n```\na fence still open\n    is a code block"),
        },
        40,
    );

    let drawn: Vec<String> = rows.iter().map(words).collect();
    assert_eq!(
        drawn,
        [
            String::from("  Here is the rule:"),
            String::new(),
            format!("▏ {}⧉", "─".repeat(37)),
            String::from("▏ a fence still open"),
            String::from("▏ │   is a code block"),
            format!("▏ {}", "─".repeat(38)),
        ],
        "the tail is drawn as code rather than swallowed as prose"
    );
    for row in &rows[2..] {
        assert!(
            words(row).starts_with("▏ ") && inks(row)[0] == Ink::Dim,
            "every row under an open fence is a code row: {row:?}"
        );
    }
}

#[test]
fn a_live_entry_is_laid_out_alone_as_its_fragments_land() {
    let mut rows = Rows::new();
    for entry in transcript() {
        rows.push(entry);
    }
    rows.measure(Measure::new(60, Surface::none(), None));

    rows.window(Scroll::Tail, 20);
    let settled = rows.lays();
    assert!(
        settled > 0,
        "the entries on screen were laid out to draw them"
    );
    let held = rows.len();

    for fragment in [
        "a fence ", "still ", "open ", "is ", "a ", "code ", "block. ",
    ]
    .repeat(15)
    {
        rows.text(fragment);
        rows.live(None);
        rows.window(Scroll::Tail, 20);
    }

    assert_eq!(
        rows.len(),
        held + 1,
        "one live entry, however many fragments landed in it"
    );
    assert_eq!(
        rows.lays(),
        settled + 105,
        "one layout per fragment, and the settled entries never laid out again"
    );
}

#[test]
fn the_rows_module_lays_the_turn_in_flight_from_the_words_it_has_said() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(60, Surface::none(), None));
    rows.reasoning("the fence is the question. ");
    rows.text("A fence still open ");
    rows.reasoning("so its tail is code. ");
    rows.text("is a code block.");
    rows.live(None);

    let laid = rows.rows(0);
    assert_eq!(
        laid.iter().map(words).collect::<Vec<String>>(),
        [
            "│ the fence is the question.",
            "  A fence still open",
            "│ so its tail is code.",
            "  is a code block.",
        ],
        "the turn in flight is laid in the order its fragments landed, each under its own gutter"
    );
    assert_eq!(
        laid.iter().map(inks).collect::<Vec<_>>(),
        [
            vec![Ink::Dim, Ink::Muted],
            vec![Ink::Plain],
            vec![Ink::Dim, Ink::Muted],
            vec![Ink::Plain],
        ],
        "a thought is read in reasoning's ink, inside its rule; an answer in the frame's"
    );
}

#[test]
fn a_streaming_answer_adds_rows_and_a_fence_still_open_is_code() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(40, Surface::none(), None));
    rows.reasoning("read the fence rule first. ");
    rows.text("The rule is one line: ");
    rows.live(None);
    let drawn = rows.rows(0).to_vec();
    assert!(!drawn.is_empty(), "a fragment of prose is rows");

    rows.text("a fence still open is a code block, never prose.\n```rust\nfn main() {");
    rows.live(None);
    let more = rows.rows(0).to_vec();
    assert_eq!(
        &more[..drawn.len() - 1],
        &drawn[..drawn.len() - 1],
        "every row above the one the fragment landed on stands still"
    );
    assert!(
        more.len() > drawn.len(),
        "the answer grew rows as it streamed: {} then {}",
        drawn.len(),
        more.len()
    );
    let tail: Vec<String> = more[drawn.len()..].iter().map(words).collect();
    assert_eq!(
        tail,
        [
            String::from("  open is a code block, never prose."),
            String::new(),
            format!("▏ rust {}⧉", "─".repeat(32)),
            String::from("▏ fn main() {"),
            format!("▏ {}", "─".repeat(38)),
        ],
        "the fence and its still-streaming contents are drawn as the block they opened"
    );
    let line = more
        .len()
        .checked_sub(2)
        .and_then(|at| more.get(at))
        .expect("a row of the fence above the rule that closes it");
    assert_eq!(
        inks(line)[..2],
        [Ink::Dim, Ink::Accent],
        "and behind the bar a code block is set behind, not as prose"
    );
}

#[test]
fn the_marker_heads_the_newest_answer_from_a_row_of_its_own_and_no_other() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(60, Surface::none(), None));
    rows.text("the first thing said. ");
    rows.reasoning("and then a thought. ");
    rows.text("and the answer being read now.");

    let head = Pulse::live(4_200).head();
    rows.live(Some(&head));
    let drawn: Vec<String> = rows.rows(0).iter().map(words).collect();

    assert_eq!(
        drawn,
        [
            "  the first thing said.",
            "│ and then a thought.",
            "⠹ 4.2s",
            "  and the answer being read now.",
        ],
        "the marker heads the newest answer from a row of its own, and the answer under it \
         keeps the answer's own gutter"
    );
}

#[test]
fn a_turn_that_has_only_reasoned_opens_the_answers_row_under_its_thought() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(60, Surface::none(), None));
    rows.reasoning("thinking it over.");

    let head = Pulse::live(4_200).head();
    rows.live(Some(&head));
    let drawn: Vec<String> = rows.rows(0).iter().map(words).collect();

    assert_eq!(drawn, ["│ thinking it over.", "⠹ 4.2s"]);
}

#[test]
fn a_settled_turn_is_drawn_from_its_facts_and_never_twice() {
    let secrets = SecretSet::default();
    let mut rows = Rows::new();
    rows.push(thought(1));
    rows.measure(Measure::new(40, Surface::none(), None));

    rows.text("a fence still open is a code block.");
    rows.live(None);
    let live = rows.window(Scroll::Tail, 20);
    assert_eq!(
        rows.len(),
        2,
        "the entry above it and the live one under it"
    );
    assert!(
        !live.pieces().is_empty(),
        "the live entry is drawn while it is live"
    );

    rows.push(Entry::Assistant {
        turn: 1,
        text: secrets.redact("a fence still open is a code block."),
    });
    let settled = rows.window(Scroll::Tail, 20);
    assert_eq!(rows.len(), 2, "the fact took the live entry's place");
    assert_eq!(
        rows_shown(&settled),
        2,
        "one row for the turn and one for the answer, and no third for a block that was never a fact"
    );

    rows.live(None);
    assert_eq!(
        rows.len(),
        2,
        "a turn the record holds as entries adds nothing to the transcript"
    );
    assert_eq!(rows_shown(&rows.window(Scroll::Tail, 20)), 2);
}

#[test]
fn a_live_entry_is_laid_out_again_when_the_marker_moves() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(40, Surface::none(), None));
    rows.text("an answer arriving");
    rows.live(Some(&Pulse::live(4_200).head()));
    let laid = rows.lays();
    assert_eq!(laid, 1, "the live entry, laid out once to be drawn");

    rows.live(Some(&Pulse::live(4_200).head()));
    assert_eq!(
        rows.lays(),
        laid,
        "the same mark at the same time is the same picture"
    );

    rows.live(Some(&Pulse::live(4_280).head()));
    assert_eq!(
        rows.lays(),
        laid + 1,
        "a moved marker is one layout of the live entry"
    );

    rows.text(" and settling");
    rows.live(Some(&Pulse::live(4_280).head()));
    assert_eq!(
        rows.lays(),
        laid + 2,
        "a fragment and a moved marker are one layout each, and never two for one"
    );
}

#[test]
fn a_markers_step_lays_the_row_it_heads_and_no_other() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(60, Surface::none(), None));
    rows.text("a short answer.");
    rows.live(Some(&Pulse::live(4_200).head()));

    let before: Vec<Row> = rows.rows(0).to_vec();
    let laid = rows.laid();
    rows.live(Some(&Pulse::live(4_280).head()));
    let stepped: Vec<Row> = rows.rows(0).to_vec();
    assert_eq!(
        rows.laid(),
        laid + 1,
        "a marker's step lays the row it heads"
    );
    assert_eq!(words(&before[0]), "⠹ 4.2s");
    assert_eq!(words(&stepped[0]), "⠸ 4.2s");
    let mut once = Rows::new();
    once.measure(Measure::new(60, Surface::none(), None));
    once.text("a short answer.");
    once.live(Some(&Pulse::live(4_280).head()));
    assert_eq!(
        once.rows(0)[0],
        stepped[0],
        "the row a step lays is the row a first pass lays, cell for cell"
    );
    assert_eq!(
        before[1..],
        stepped[1..],
        "every row under it stands as it was laid"
    );
}

#[test]
fn a_markers_step_lays_one_row_however_long_the_answer_under_it_is() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(60, Surface::none(), None));
    rows.text(&"word ".repeat(4_000));
    rows.live(Some(&Pulse::live(4_200).head()));
    let deep = rows.rows(0).len();
    assert!(deep > 200, "the answer is {deep} rows deep");
    let before: Vec<Row> = rows.rows(0).to_vec();

    let laid = rows.laid();
    rows.live(Some(&Pulse::live(4_280).head()));
    let stepped: Vec<Row> = rows.rows(0).to_vec();
    assert_eq!(
        rows.laid(),
        laid + 1,
        "a step of the marker costs one row however long the answer under it is"
    );
    assert_eq!(words(&stepped[0]), "⠸ 4.2s", "the row the step moved");
    assert_eq!(
        before[1..],
        stepped[1..],
        "and the answer's rows under it are the same rows before and after the step"
    );
}

#[test]
fn a_fragment_that_lands_lays_the_answers_rows_and_leaves_the_markers_cells() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(40, Surface::none(), None));
    rows.text("an answer arriving");
    let head = Pulse::live(4_200).head();
    rows.live(Some(&head));
    let marker: Vec<(char, Look)> = painted_cells(&rows.rows(0)[0])[..3].to_vec();
    let laid = rows.laid();

    rows.text(" one word at a time, and the wrap under it moves with them");
    rows.live(Some(&head));

    let drawn: Vec<Row> = rows.rows(0).to_vec();
    assert_eq!(drawn.len(), 3, "the answer is three rows now");
    assert_eq!(
        rows.laid(),
        laid + drawn.len(),
        "its rows are laid again, the one the marker heads among them"
    );
    assert_eq!(
        painted_cells(&drawn[0])[..3],
        marker[..],
        "and the marker's own cells stand where they stood"
    );

    let laid = rows.laid();
    rows.live(Some(&Pulse::live(4_280).head()));
    assert_eq!(
        rows.laid(),
        laid + 1,
        "a marker still steps in one row over an answer it landed under"
    );
}

#[test]
fn a_marker_wider_than_the_band_steps_on_the_row_it_stands_on_and_no_row_of_the_answer() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(5, Surface::none(), None));
    rows.text("an answer too wide for a marker beside it");
    rows.live(Some(&Pulse::live(4_200).head()));
    let first: Vec<Row> = rows.rows(0).to_vec();
    assert_eq!(
        words(&first[0]),
        "⠹ 4.2s",
        "a band five columns wide holds the marker on a row of its own: {first:?}"
    );
    assert!(
        first[0].cut(5),
        "and the row is cut at the band's edge rather than given a word of the answer: {first:?}"
    );

    let laid = rows.laid();
    rows.live(Some(&Pulse::live(4_280).head()));
    let stepped: Vec<Row> = rows.rows(0).to_vec();
    assert_eq!(
        rows.laid(),
        laid + 1,
        "a step lays the row the marker stands on, and no row of the answer"
    );
    assert_eq!(words(&stepped[0]), "⠸ 4.2s", "the row the step moved");
    assert_eq!(
        &stepped[1..],
        &first[1..],
        "and no word of the answer moved with it"
    );
}

#[test]
fn a_marker_whose_words_widen_lays_the_row_it_stands_on_and_no_row_of_the_answer() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(40, Surface::none(), None));
    rows.text("aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii");
    rows.live(Some(&Pulse::live(9_900).head()));
    let narrow: Vec<Row> = rows.rows(0).to_vec();
    assert!(
        words(&narrow[0]).contains("9.9s"),
        "the marker says the time it stands on"
    );
    let laid = rows.laid();

    rows.live(Some(&Pulse::live(10_000).head()));

    let wide: Vec<Row> = rows.rows(0).to_vec();
    assert_eq!(
        rows.laid(),
        laid + 1,
        "a wider marker lays the row it stands on, because no row of the answer depends on it"
    );
    assert_eq!(
        words(&wide[0]),
        "⠴ 10s",
        "and that row says the step and the time it stands on"
    );
    assert_eq!(
        &wide[1..],
        &narrow[1..],
        "while every row of the answer under it wraps where it wrapped before"
    );
}

#[test]
fn the_recorded_answers_marker_moves_the_row_it_heads_and_no_other_entries() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(60, Surface::none(), None));
    for entry in transcript() {
        rows.push(entry);
    }
    rows.heading(Some(Pulse::live(4_200).head()));
    let newest = rows.len() - 1;
    for at in 0..rows.len() {
        rows.rows(at);
    }
    let before: Vec<Row> = rows.rows(newest).to_vec();
    assert_eq!(
        words(&before[0]),
        "⠹ 4.2s",
        "the marker stands on a row of its own, above the recorded answer it heads"
    );
    let laid = rows.laid();

    rows.heading(Some(Pulse::live(4_280).head()));
    for at in 0..rows.len() {
        rows.rows(at);
    }

    let stepped: Vec<Row> = rows.rows(newest).to_vec();
    assert_eq!(
        rows.laid(),
        laid + before.len(),
        "the answer the marker heads is the only entry of the band laid again"
    );
    assert_ne!(before[0], stepped[0], "and that row is what moved");
    assert_eq!(
        before[1..],
        stepped[1..],
        "every row under it stands as it was laid"
    );
}

#[test]
fn a_reflow_lays_the_live_entry_once_and_a_pass_that_moved_nothing_lays_none() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(40, Surface::none(), None));
    rows.text("an answer arriving");
    let head = Pulse::live(4_200).head();
    rows.live(Some(&head));
    let laid = rows.lays();
    assert_eq!(laid, 1, "the live entry, laid out once to be drawn");

    rows.measure(Measure::new(30, Surface::none(), None));
    rows.live(Some(&head));
    rows.window(Scroll::Tail, 20);

    assert_eq!(
        rows.lays(),
        laid + 1,
        "a new width lays the live entry once, and the pass over it lays nothing"
    );

    rows.live(Some(&head));
    rows.window(Scroll::Tail, 20);

    assert_eq!(
        rows.lays(),
        laid + 1,
        "a pass that moved neither the fragments nor the mark lays nothing"
    );
}

#[test]
fn a_live_run_opens_the_answers_row_before_it_has_said_anything() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(40, Surface::none(), None));
    rows.live(Some(&Pulse::live(0).head()));

    assert_eq!(rows.len(), 1, "the answer's row, opened by its marker");
    assert_eq!(rows_shown(&rows.window(Scroll::Tail, 20)), 1);
    assert_eq!(said(&painted(&rows.rows(0)[0], 40)), "⠋ 0.0s");

    rows.live(None);
    assert_eq!(rows.len(), 0);
}

fn turn(which: u32) -> Entry {
    Entry::Turn {
        turn: which,
        usage: Usage::default(),
    }
}

fn call(which: u32) -> Entry {
    call_of(which, None)
}

fn call_of(which: u32, identity: Option<&str>) -> Entry {
    Entry::Call {
        turn: which,
        id: identity.map(|identity| SecretSet::default().redact(identity)),
        name: SecretSet::default().redact("bash"),
        arguments: SecretSet::default().redact(r#"{"command": "ls"}"#),
    }
}

fn result(which: u32, exit: Exit) -> Entry {
    result_of(which, None, exit)
}

fn result_of(which: u32, identity: Option<&str>, exit: Exit) -> Entry {
    Entry::Result {
        turn: which,
        id: identity.map(|identity| SecretSet::default().redact(identity)),
        name: SecretSet::default().redact("bash"),
        text: SecretSet::default().redact("exit 0\na.txt\n"),
        bytes: 7,
        elapsed_ms: 2,
        exit: Some(exit),
    }
}

fn long_result(which: u32) -> Entry {
    let text: String = (1..=20)
        .map(|line| format!("test rows::a_row_of_output_{line} ... ok"))
        .collect::<Vec<String>>()
        .join("\n");
    Entry::Result {
        turn: which,
        id: None,
        name: SecretSet::default().redact("bash"),
        text: SecretSet::default().redact(&text),
        bytes: 640,
        elapsed_ms: 1_800,
        exit: Some(Exit::Code(0)),
    }
}

fn drawn_inks(laid: &[Row], cols: u16) -> Vec<Ink> {
    laid.iter()
        .flat_map(|row| cell_inks(&painted(row, cols)))
        .collect()
}

fn named(which: u32, name: &str, arguments: &str) -> Entry {
    Entry::Call {
        turn: which,
        id: None,
        name: SecretSet::default().redact(name),
        arguments: SecretSet::default().redact(arguments),
    }
}

fn ground(workspace: &std::path::Path) -> Ground {
    let boundary = Boundary::from_config(&Config::default(), workspace, Enforcement::Bubblewrap)
        .expect("the boundary holds");
    Ground::new(&boundary, workspace, workspace).expect("the ground resolves")
}

fn way() -> Look {
    Look::plain(Ink::Plain).underlined(Ink::Dim)
}

#[test]
fn a_path_a_call_names_is_a_way_to_the_file_the_run_judged_it_openable_as() {
    let tree = tempfile::tempdir().expect("a temp workspace");
    std::fs::write(tree.path().join("notes.html"), "body").expect("the file");
    let entry = named(1, "open_in_browser", r#"{"path":"notes.html"}"#);

    let rows = layout_on(&entry, 40, &Surface::none(), Some(&ground(tree.path())));

    assert_eq!(
        said(&painted(&rows[0], 40)),
        "… open_in_browser running notes.html",
        "the call's arguments spell the path, so the row says the path and nothing around it"
    );
    let start =
        u16::try_from("… open_in_browser running ".chars().count()).expect("the head is a column");
    assert!(
        painted(&rows[0], 40)[usize::from(start)..]
            .iter()
            .all(|(_, look)| *look == way()),
        "the path's own cells wear the line a way wears: {:?}",
        painted(&rows[0], 40)
    );

    let resolved = std::fs::canonicalize(tree.path().join("notes.html")).expect("the file");
    let destination = format!("file://{}", resolved.display());
    let (_, links) = laid(&rows[0], Rect::new(0, 0, 40, 1));
    assert_eq!(
        links.at(0, start),
        Some(destination.as_str()),
        "the path's first cell opens the file the judgement resolved it to"
    );
    assert_eq!(
        links.at(0, start + 9),
        Some(destination.as_str()),
        "and so does its last"
    );
    assert_eq!(
        links.at(0, start + 10),
        None,
        "and no cell past the path is a way to the file"
    );
    assert_eq!(
        links.at(0, start - 1),
        None,
        "nor the blank the gutter sets before it"
    );
}

#[test]
fn a_path_wider_than_the_body_is_one_destination_on_each_row() {
    let tree = tempfile::tempdir().expect("a temp workspace");
    let long = "a-note-on-the-ways-a-row-is-drawn-and-the-file-it-names.html";
    std::fs::write(tree.path().join(long), "body").expect("the file");
    let entry = named(1, "open_in_browser", &format!(r#"{{"path":"{long}"}}"#));

    let mut cache = Rows::new();
    cache.measure(Measure::new(
        30,
        Surface::none(),
        Some(&ground(tree.path())),
    ));
    cache.push(entry);
    cache.push(result(1, Exit::Code(0)));
    assert!(
        cache.open(0),
        "the reader opens the call to read the full path"
    );
    let rows: Vec<Row> = cache.rows(0)[..3].to_vec();

    assert!(
        rows.len() > 2,
        "a path wider than the body is broken over two rows: {:?}",
        rows.iter().map(words).collect::<Vec<String>>()
    );
    let resolved = std::fs::canonicalize(tree.path().join(long)).expect("the file");
    let destination = format!("file://{}", resolved.display());
    let area = Rect::new(0, 0, 30, u16::try_from(rows.len()).unwrap());
    let mut buffer = Buffer::empty(area);
    let mut links = Links::none();
    for (at, row) in rows[1..].iter().enumerate() {
        row.paint(
            Rect {
                y: u16::try_from(at).unwrap(),
                height: 1,
                ..area
            },
            &mut buffer,
            &Palette::TRUECOLOR,
            &mut links,
            &mut Sizes::none(),
        );
    }
    let destinations: Vec<&str> = (0..u16::try_from(rows.len() - 1).unwrap())
        .filter_map(|y| links.at(y, 4))
        .collect();
    assert!(
        destinations.len() > 1,
        "the path is drawn over more than one row: {destinations:?}"
    );
    assert!(
        destinations
            .iter()
            .all(|said| *said == destination.as_str()),
        "and each row it was broken over carries the whole destination, never half of it: \
         {destinations:?}"
    );
}

#[test]
fn every_cell_of_the_path_a_call_names_is_a_way_to_the_file() {
    let tree = tempfile::tempdir().expect("a temp workspace");
    std::fs::write(tree.path().join("notes.html"), "body").expect("the file");
    let entry = named(
        1,
        "open_in_browser",
        r#"{"note": "notes.html", "path": "notes.html"}"#,
    );

    let rows = layout_on(&entry, 50, &Surface::none(), Some(&ground(tree.path())));

    assert_eq!(
        said(&painted(&rows[0], 50)),
        "… open_in_browser running notes.html",
        "the arguments spell the path once, so the row says it once"
    );

    let start =
        u16::try_from("… open_in_browser running ".chars().count()).expect("the head is a column");
    let resolved = std::fs::canonicalize(tree.path().join("notes.html")).expect("the file");
    let destination = format!("file://{}", resolved.display());
    let (_, links) = laid(&rows[0], Rect::new(0, 0, 50, 1));
    for column in start..start + 10 {
        assert_eq!(
            links.at(0, column),
            Some(destination.as_str()),
            "column {column} is the path the run read, and every cell of it is a way there"
        );
    }
    assert_eq!(
        links.at(0, start + 10),
        None,
        "and no cell past the path is a way anywhere"
    );
}

#[test]
fn a_path_a_call_names_that_the_run_would_have_refused_is_drawn_as_it_is_today() {
    let tree = tempfile::tempdir().expect("a temp workspace");
    let entry = named(1, "open_in_browser", r#"{"path":"outside.html"}"#);

    let judged = layout_on(&entry, 40, &Surface::none(), Some(&ground(tree.path())));
    let plain = layout(&entry, 40);

    assert_eq!(
        said(&painted(&judged[0], 40)),
        "… open_in_browser running outside.html",
        "the refused call still says the path it named, and nothing around it"
    );
    assert_eq!(
        painted(&judged[0], 40),
        painted(&plain[0], 40),
        "a file the run would have refused is drawn exactly as the frame draws it with no \
         judgement at all: the words and no line under them"
    );
    let (_, links) = laid(&judged[0], Rect::new(0, 0, 40, 1));
    assert!(
        links.is_empty(),
        "and no cell of the row is a way to anywhere"
    );
}

#[test]
fn a_bash_call_is_drawn_as_the_command_line_a_reader_would_type() {
    let rows = layout(&named(1, "bash", r#"{"command": "rg -n 'fence' src"}"#), 60);
    let drawn: Vec<String> = rows.iter().map(words).collect();

    assert_eq!(
        drawn,
        ["… bash running rg -n 'fence' src"],
        "the call names the tool in the gutter and the command line a reader would type beside it: \
         {drawn:?}"
    );
    assert!(
        drawn.iter().all(|row| unpunctuated(row)),
        "no cell of a call's row is punctuation the model wrote around its arguments: {drawn:?}"
    );
}

#[test]
fn a_skill_call_is_drawn_as_the_skills_own_name() {
    let rows = layout(&named(1, "skill", r#"{"name": "rust-review"}"#), 60);
    let drawn: Vec<String> = rows.iter().map(words).collect();

    assert_eq!(
        drawn,
        ["… skill running rust-review"],
        "the row says the skill a reader would ask for by that name: {drawn:?}"
    );
}

#[test]
fn an_argument_no_tool_spells_is_drawn_as_words_and_never_as_punctuation() {
    let rows = layout(
        &named(1, "grep", r#"{"glob": "*.rs", "pattern": "fn main"}"#),
        60,
    );

    assert_eq!(
        words(&rows[0]),
        "… grep running glob *.rs pattern fn main",
        "a call this product has no tool for says each key and the value under it"
    );
    assert!(
        unpunctuated(&words(&rows[0])),
        "and it says them as words: no brace, bracket, quote, comma or colon survives: {:?}",
        words(&rows[0])
    );
}

#[test]
fn a_closed_calls_row_states_the_count_alone_and_never_the_words_a_fold_says() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(call(1));
    rows.push(result(1, Exit::Code(1)));

    let drawn = painted(&rows.rows(0)[0], 80);
    assert_eq!(
        said(&drawn),
        "! │ ✗ bash exit 1 ls 2 ms ⋯4",
        "a closed call says how many rows it holds back in one glyph and its number, so the \
         command is the widest thing on the row"
    );
    assert_eq!(
        cell_inks(&drawn)[drawn.len() - 2..],
        [Ink::Dim, Ink::Dim],
        "and the count wears the dim ink of the fold's own note, in the place on the row it wore it"
    );
    assert!(
        !said(&drawn).contains("rows"),
        "the words a fold's count row says are no part of a call's own row: {:?}",
        said(&drawn)
    );
}

fn closed_and_kept_nothing(cols: u16, exit: Exit) -> Vec<Row> {
    let mut rows = Rows::new();
    rows.measure(Measure::new(cols, Surface::none(), None));
    rows.push(call(1));
    rows.push(Entry::Result {
        turn: 1,
        id: None,
        name: SecretSet::default().redact("bash"),
        text: SecretSet::default().redact(""),
        bytes: 0,
        elapsed_ms: 2,
        exit: Some(exit),
    });
    rows.rows(0).to_vec()
}

#[test]
fn a_call_that_keeps_nothing_back_states_no_count_at_all() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(call(1));

    assert_eq!(
        said(&painted(&rows.rows(0)[0], 80)),
        "  │ … bash running ls",
        "a call still out holds nothing back, so it says no count and keeps the words it said"
    );

    for cols in 1..=80 {
        for exit in [Exit::Code(0), Exit::Code(1), Exit::Signalled] {
            let drawn: Vec<String> = closed_and_kept_nothing(cols, exit)
                .iter()
                .map(|row| said(&painted(row, row.width().max(cols))))
                .collect();
            assert!(
                !drawn.iter().any(|row| row.contains("⋯0")),
                "a call that closed and kept nothing back states no count at all, where a count \
                 of none is the row saying it hides nothing: {cols} columns, {exit:?}, {drawn:?}"
            );
        }
    }
}

#[test]
fn a_band_too_narrow_for_the_glyph_states_the_number_alone_and_then_nothing() {
    let drawn_at = |cols: u16| {
        let mut rows = Rows::new();
        rows.measure(Measure::new(cols, Surface::none(), None));
        rows.push(call(1));
        rows.push(result(1, Exit::Code(1)));
        painted(&rows.rows(0)[0], cols)
    };

    assert_eq!(
        said(&drawn_at(20)),
        "! │ ✗ exit 1 ls ⋯4",
        "a band that holds the count after a clipped command states the glyph and its number"
    );
    assert_eq!(
        said(&drawn_at(10)),
        "✗!⋯6",
        "a band with room for the count alone states the glyph and its number, and the mark a \
         failed call wears takes the one space it had"
    );
    assert_eq!(
        said(&drawn_at(4)),
        "✗!15",
        "one with no room for the glyph states the number alone, and the mark takes the space \
         before it"
    );
    assert_eq!(
        said(&drawn_at(3)),
        "✗!",
        "and one with room for the number either states no count at all, never the words that \
         say how much it hides, and the mark alone is what it has room for"
    );

    for cols in 0..=40 {
        let drawn = drawn_at(cols);
        let said = said(&drawn);
        assert!(
            !said.contains("rows") && !said.contains("kept back"),
            "no width a call's row is laid at wraps to say how much it hides: {cols} columns, \
             {said:?}"
        );
        assert!(
            drawn.len() <= usize::from(cols),
            "and no width is drawn past by the count it states: {cols} columns, {said:?}"
        );
    }
}

fn unpunctuated(row: &str) -> bool {
    !row.chars()
        .any(|glyph| matches!(glyph, '{' | '}' | '[' | ']' | '"' | ':' | ','))
}

#[test]
fn a_call_wears_the_mark_its_verdict_settled_on_and_no_mark_before_one() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(call(1));
    let opened = painted(&rows.rows(0)[0], 80);
    assert_eq!(
        said(&opened),
        "  │ … bash running ls",
        "a call still out wears its ellipsis"
    );
    assert_eq!(
        cell_inks(&opened)[0],
        Ink::Dim,
        "and the ink of a row that claims nothing"
    );

    rows.push(result(1, Exit::Code(1)));
    let settled = painted(&rows.rows(0)[0], 80);
    assert_eq!(
        said(&settled),
        "! │ ✗ bash exit 1 ls 2 ms ⋯4",
        "a call a result settled on wears the cross of its verdict and the name it was called by"
    );
    assert_eq!(cell_inks(&settled)[4], Ink::Err);
}

#[test]
fn a_result_the_cache_reads_on_its_own_still_says_the_tool_it_came_from() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(result(1, Exit::Code(0)));

    assert_eq!(
        said(&painted(&rows.rows(0)[0], 80)),
        "  │ ✓ bash 2 ms",
        "a result with no call above it names the tool, because no call row holds that name for it"
    );
}

#[test]
fn a_result_row_says_the_verdict_the_duration_and_the_size_and_repeats_no_name_the_call_row_holds()
{
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(call(1));

    rows.push(result(1, Exit::Code(0)));
    assert!(rows.open(0), "the reader opens the call to read its result");
    let settled: Vec<String> = rows.rows(0).iter().map(words).collect();
    assert_eq!(
        settled[..2],
        ["  │ ✓ bash 2 ms", "  │ ls"],
        "the call keeps the row it opened and the words it was called with: {settled:?}"
    );
    assert_eq!(
        settled.last().unwrap(),
        "  │ exit 0 · 7 bytes",
        "and under them the result says the verdict, how long the call took and how much it \
         wrote: {settled:?}"
    );
    assert!(
        settled[2..].iter().all(|row| !row.contains("bash")),
        "repeating no name the call row already held: {settled:?}"
    );
}

#[test]
fn a_result_with_no_verdict_says_the_numbers_and_guesses_no_exit() {
    let entry = Entry::Result {
        turn: 1,
        id: None,
        name: SecretSet::default().redact("bash"),
        text: SecretSet::default().redact("a.txt"),
        bytes: 7,
        elapsed_ms: 2,
        exit: None,
    };

    let rows = layout(&entry, 40);

    assert_eq!(
        said(&painted(&rows[0], 40)),
        "… bash 2 ms",
        "a result with no verdict claims none: the name stands in a body's gutter and the numbers \
         it holds, with no `exit 0` guessed from the text beside them"
    );
}

fn painted_row(row: &Row, cols: u16) -> Buffer {
    let area = Rect::new(0, 0, cols, 1);
    let mut buffer = Buffer::empty(area);
    row.paint(
        area,
        &mut buffer,
        &Palette::TRUECOLOR,
        &mut Links::none(),
        &mut Sizes::none(),
    );
    buffer
}

fn glyph_at(cells: &Buffer, column: u16) -> Option<char> {
    cells
        .cell((column, 0))
        .and_then(|cell| cell.symbol().chars().next())
}

fn painted(row: &Row, cols: u16) -> Vec<(char, Look)> {
    let buffer = painted_row(row, cols);
    (0..row.width())
        .map(|x| {
            let cell = buffer
                .cell((x, 0))
                .unwrap_or_else(|| panic!("column {x} is outside the row"));
            let look = Look::of(cell, &Palette::TRUECOLOR)
                .unwrap_or_else(|| panic!("column {x} is drawn in a style that is not a look"));
            let glyph = glyph_at(&buffer, x).expect("one glyph a cell");
            (glyph, look)
        })
        .collect()
}

fn spelled(row: &Row, cols: u16) -> String {
    let band = Rect::new(0, 0, cols, 4);
    let mut buffer = Buffer::empty(band);
    let mut sizes = Sizes::none();
    row.paint(
        Rect { height: 1, ..band },
        &mut buffer,
        &Palette::TRUECOLOR,
        &mut Links::none(),
        &mut sizes,
    );
    sizes.settle(band, &mut buffer, &Palette::TRUECOLOR);
    (0..row.width().min(cols))
        .filter_map(|x| buffer.cell((x, 0)))
        .map(|cell| cell.symbol())
        .collect::<String>()
        .trim_end()
        .to_owned()
}

#[test]
fn a_live_answer_that_opens_on_a_large_heading_keeps_the_cells_the_sizing_leaves() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(
        40,
        Surface::of(None, CellSize::new(10, 20), false, true),
        None,
    ));
    rows.text("# A gate rule");
    rows.live(Some(&Pulse::live(4_200).head()));

    let heading = rows.rows(0)[2].clone();
    assert_eq!(
        spelled(&heading, 40),
        "  A   g a t e   r u l e",
        "the heading under the marker's row is drawn at twice the cell: {heading:?}"
    );
    assert_eq!(
        words(&heading).trim_start(),
        "A gate rule",
        "and the row is copied as its words: {heading:?}"
    );
}

fn said(row: &[(char, Look)]) -> String {
    row.iter()
        .map(|(glyph, _)| *glyph)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

fn cell_inks(row: &[(char, Look)]) -> Vec<Ink> {
    row.iter().map(|(_, look)| look.ink()).collect()
}

#[test]
fn a_result_longer_than_its_fold_draws_its_head_and_the_count_of_rows_kept_back() {
    let rows = layout(&long_result(1), 80);
    let drawn: Vec<String> = rows.iter().map(words).collect();

    assert_eq!(
        rows.len(),
        5,
        "a folded result is the four rows of its head and the row counting what is kept back: {drawn:?}"
    );
    assert_eq!(
        drawn[0], "✓ bash 1.8 s",
        "the head opens with the verdict row, which a fold never takes away"
    );
    assert_eq!(
        drawn[1..4],
        [
            "  test rows::a_row_of_output_1 ... ok",
            "  test rows::a_row_of_output_2 ... ok",
            "  test rows::a_row_of_output_3 ... ok",
        ],
        "and the rows of output under it are the first rows the command wrote: {drawn:?}"
    );
    assert_eq!(
        drawn[4], "⋯ 18 rows kept back",
        "the count includes every withheld output and detail row: {drawn:?}"
    );
    assert!(!drawn.iter().any(|row| row.contains("bytes")));
    assert_eq!(
        inks(&rows[4])[0],
        Ink::Dim,
        "the marker the count opens with is the gutter's own faded mark"
    );
    assert!(
        inks(&rows[4])[2..].iter().all(|ink| *ink == Ink::Dim),
        "and its words are the dim ink of the fold's own note, a rung under the output it counts"
    );
}

#[test]
fn a_result_its_whole_fold_holds_is_drawn_whole() {
    let entry = Entry::Result {
        turn: 1,
        id: None,
        name: SecretSet::default().redact("bash"),
        text: SecretSet::default().redact("a.txt\nb.txt\nc.txt\nd.txt"),
        bytes: 40,
        elapsed_ms: 3,
        exit: Some(Exit::Code(0)),
    };
    let rows = layout(&entry, 80);
    let drawn: Vec<String> = rows.iter().map(words).collect();

    assert_eq!(
        rows.len(),
        6,
        "four rows of a command's output are a body a fold would not hold back, so every one of \
         them is drawn: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|row| row.contains("kept back")),
        "a result with no fold says nothing about rows kept back: {drawn:?}"
    );
}

fn kept_back_row(laid: &[Row]) -> Option<String> {
    laid.iter().map(words).find(|row| row.contains("kept back"))
}

#[test]
fn a_results_fold_inside_an_opened_work_survives_a_reflow_and_a_new_entry_beside_it() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(long_result(1));
    rows.push(answer(1));
    rows.push(stop_entry(Stop::Final));
    assert!(
        rows.toggle_newest(),
        "the work the result stands in is one the reader opens"
    );
    assert!(
        rows.open(0),
        "and the result inside that work keeps a fold of its own to open"
    );
    let opened: Vec<String> = rows.rows(0).iter().map(words).collect();
    assert_eq!(
        opened.len(),
        22,
        "the fold is open, so the whole result is drawn: {opened:?}"
    );
    let laid = rows.lays();

    rows.measure(Measure::new(30, Surface::none(), None));
    let reflowed: Vec<String> = rows.rows(0).iter().map(words).collect();
    assert_eq!(
        rows.lays(),
        laid + 1,
        "the narrower band re-lays the opened work once"
    );
    assert!(
        reflowed.len() > 21,
        "the same output takes more rows at thirty columns than at eighty: {}",
        reflowed.len()
    );
    assert_eq!(
        kept_back_row(rows.rows(0)),
        None,
        "a resize is no reader's hand on the fold, so it stays open and counts nothing back"
    );

    rows.push(thought(2));
    let beside: Vec<String> = rows.rows(3).iter().map(words).collect();
    assert_eq!(
        beside,
        vec![String::from("│ turn 2")],
        "the entry beside it is the one row it is drawn as, and no row of the fold's: {beside:?}"
    );
    assert_eq!(
        rows.lays(),
        laid + 2,
        "a new entry beside an opened work lays itself out and leaves the work alone"
    );
    assert!(
        rows.rows(0)
            .iter()
            .map(words)
            .any(|row| row.contains("a_row_of_output_20")),
        "the result the reader opened is still open with a new entry beside it"
    );
}

#[test]
fn a_session_read_back_is_folded_again() {
    let directory = tempfile::tempdir().expect("a session directory");
    let lines: Vec<String> = [thought(1), long_result(1)]
        .iter()
        .map(|entry| serde_json::to_string(entry).expect("an entry is one line of a transcript"))
        .collect();
    std::fs::write(
        transcript_path(directory.path()),
        format!("{}\n", lines.join("\n")),
    )
    .expect("a transcript a run wrote");
    let read = read_transcript(directory.path()).expect("the transcript reads back");
    assert_eq!(
        read.entries().len(),
        2,
        "the session holds the turn and the result the run recorded"
    );

    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    for entry in read.entries().iter().cloned() {
        rows.push(entry);
    }
    let drawn: Vec<String> = rows.rows(1).iter().map(words).collect();

    assert_eq!(
        kept_back_row(rows.rows(1)).as_deref(),
        Some("  │ ⋯ 18 rows kept back"),
        "a result read back from a session is a fold again, because a fold is a fact of the \
         layout and never a state the session carries: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|row| row.contains("a_row_of_output_12")),
        "and the rows it keeps back are kept back on the way in: {drawn:?}"
    );
}

fn timed(which: u32, elapsed_ms: u64) -> Entry {
    Entry::Result {
        turn: which,
        id: None,
        name: SecretSet::default().redact("bash"),
        text: SecretSet::default().redact("exit 0\na.txt\n"),
        bytes: 7,
        elapsed_ms,
        exit: Some(Exit::Code(0)),
    }
}

fn reading(which: u32, path: &str) -> Entry {
    named(
        which,
        "open_in_browser",
        &format!(r#"{{"path": "{path}"}}"#),
    )
}

fn asked_for(which: u32) -> Entry {
    Entry::Prompt {
        text: SecretSet::default().redact(format!("prompt {which}")),
    }
}

fn spending(which: u32, input: u64, output: u64) -> Entry {
    Entry::Turn {
        turn: which,
        usage: Usage {
            input: Some(input),
            output: Some(output),
            ..Usage::default()
        },
    }
}

fn one_row_of(work: Vec<Entry>) -> Row {
    one_row_of_at(work, 80)
}

fn one_row_of_at(work: Vec<Entry>, cols: u16) -> Row {
    let mut rows = Rows::new();
    rows.measure(Measure::new(cols, Surface::none(), None));
    rows.push(asked_for(1));
    for entry in work {
        rows.push(entry);
    }
    rows.push(answer(1));
    rows.push(stop_entry(Stop::Final));
    let laid: Vec<String> = rows.rows(1).iter().map(words).collect();
    assert_eq!(
        laid.len(),
        1,
        "a settled work is drawn as exactly one row: {laid:?}"
    );
    rows.rows(1)[0].clone()
}

#[test]
fn a_settled_exchanges_work_is_one_row() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(Entry::Prompt {
        text: SecretSet::default().redact("triage the retry test"),
    });
    rows.push(turn(1));
    rows.push(thought(1));
    rows.push(call(1));
    rows.push(timed(1, 4_100));
    rows.push(answer(1));
    rows.push(stop_entry(Stop::Final));

    let work: Vec<String> = rows.rows(1).iter().map(words).collect();
    assert_eq!(
        work,
        ["⋯ 1 call · 4.1 s"],
        "a settled exchange's work is one row standing where its work stood, between the prompt \
         and the answer: {work:?}"
    );
    assert_eq!(
        inks(&rows.rows(1)[0]),
        vec![Ink::Dim, Ink::Plain, Ink::Dim],
        "the mark and the words are in the dim ink of a fact"
    );
    for at in [2, 3] {
        assert!(
            rows.rows(at).is_empty(),
            "the thought and the call under the work are drawn as its one row and no row of \
             their own: {:?}",
            rows.rows(at).iter().map(words).collect::<Vec<String>>()
        );
    }
    assert_eq!(
        rows.len(),
        6,
        "the prompt, the three entries of the work the result settled into, the answer and the \
         stop the run ended on"
    );
}

#[test]
fn a_settled_works_row_counts_its_calls_its_files_and_its_time() {
    let mut work = Vec::new();
    for which in 0..12 {
        work.push(reading(1, ["a.rs", "b.rs", "c.rs"][which % 3]));
        work.push(timed(1, if which == 0 { 4_100 } else { 0 }));
    }

    assert_eq!(
        words(&one_row_of(work)),
        "⋯ 12 calls · 3 files · 4.1 s",
        "the work's row says how many calls it made, how many files it read and how long they \
         took, in that order"
    );
}

#[test]
fn a_settled_works_row_states_the_bill_its_turns_spent() {
    let work = vec![
        spending(1, 30_000, 2_000),
        reading(1, "a.rs"),
        timed(1, 1_000),
        spending(2, 18_200, 1_100),
        call(2),
        timed(2, 1_400),
    ];

    assert_eq!(
        words(&one_row_of(work)),
        "⋯ 2 calls · 1 file · 2.4 s · 48.2k in · 3.1k out",
        "a settled work states what its turns spent, after everything they did, in the figures \
         the rail spells its own spend in"
    );
}

#[test]
fn a_narrow_band_gives_up_the_bill_then_the_time_then_the_files_and_never_a_count() {
    let work = || {
        vec![
            spending(1, 30_000, 2_000),
            reading(1, "a.rs"),
            timed(1, 1_000),
            spending(2, 18_200, 1_100),
            call(2),
            timed(2, 1_400),
        ]
    };

    let said: Vec<String> = [48, 36, 20, 10]
        .into_iter()
        .map(|cols| words(&one_row_of_at(work(), cols)))
        .collect();

    assert_eq!(
        said,
        [
            "⋯ 2 calls · 1 file · 2.4 s · 48.2k in · 3.1k out",
            "⋯ 2 calls · 1 file · 2.4 s",
            "⋯ 2 calls · 1 file",
            "⋯ 2 calls",
        ],
        "the row gives up its bill before its time and its time before its files, and never a \
         count of calls or of failures: {said:?}"
    );
}

#[test]
fn a_narrow_band_keeps_a_failure_it_gives_up_the_time_and_the_bill_for() {
    let work = vec![
        spending(1, 48_200, 3_100),
        call(1),
        Entry::Result {
            turn: 1,
            id: None,
            name: SecretSet::default().redact("bash"),
            text: SecretSet::default().redact("exit 1\n"),
            bytes: 7,
            elapsed_ms: 2_400,
            exit: Some(Exit::Code(1)),
        },
    ];

    assert_eq!(
        words(&one_row_of_at(work, 20)),
        "⋯!1 call · 1 failed",
        "a band too narrow for the time and the bill states the failure it holds, because a \
         failure count is never the fact a row gives up"
    );
}

#[test]
fn a_work_whose_turns_record_no_usage_bills_nothing() {
    let work = vec![
        turn(1),
        reading(1, "a.rs"),
        timed(1, 4_100),
        turn(2),
        call(2),
    ];

    assert_eq!(
        words(&one_row_of(work)),
        "⋯ 2 calls · 1 file · 4.1 s",
        "a record written before a turn carried its spend states the counts and the time it \
         states today, and no bill"
    );
}

#[test]
fn a_bill_of_one_figure_says_the_one_figure_the_record_holds() {
    let work = vec![
        Entry::Turn {
            turn: 1,
            usage: Usage {
                input: Some(48_200),
                ..Usage::default()
            },
        },
        call(1),
        timed(1, 4_100),
    ];

    assert_eq!(
        words(&one_row_of(work)),
        "⋯ 1 call · 4.1 s · 48.2k in",
        "a turn the wire reported no output for bills the input alone rather than an output of \
         nothing"
    );
}

#[test]
fn the_bill_a_row_states_is_the_records_figures_whatever_width_it_is_laid_at() {
    let work = || {
        vec![
            spending(1, 30_000, 2_000),
            call(1),
            timed(1, 1_000),
            spending(2, 18_200, 1_100),
            call(2),
            timed(2, 1_400),
        ]
    };

    let wide = words(&one_row_of_at(work(), 120));
    let narrow = words(&one_row_of_at(work(), 48));

    assert_eq!(
        wide, narrow,
        "a relaid row claims what it claimed, because its facts are read from the record and \
         never from the rows the band drew"
    );
    assert!(
        wide.ends_with("· 48.2k in · 3.1k out"),
        "the bill is the sum of the two turns' spend, spelled the way the rail spells its own: \
         {wide}"
    );
}

#[test]
fn a_work_holding_no_file_says_no_file() {
    let work = vec![call(1), timed(1, 4_100)];

    assert_eq!(
        words(&one_row_of(work)),
        "⋯ 1 call · 4.1 s",
        "a work that read no file says nothing of a file it does not hold"
    );
}

#[test]
fn a_count_of_one_is_a_singular() {
    let work = vec![reading(1, "notes.md"), timed(1, 4_100)];

    assert_eq!(
        words(&one_row_of(work)),
        "⋯ 1 call · 1 file · 4.1 s",
        "one call and one file are said in the singular, the way a count of one is read"
    );
}

#[test]
fn two_calls_naming_one_path_count_one_file() {
    let work = vec![
        reading(1, "notes.html"),
        timed(1, 0),
        reading(1, "notes.html"),
        timed(1, 2_000),
    ];

    assert_eq!(
        words(&one_row_of(work)),
        "⋯ 2 calls · 1 file · 2.0 s",
        "the same path named twice is one file, however many calls read it"
    );
}

#[test]
fn a_work_under_a_second_says_the_milliseconds_it_took() {
    let work = vec![call(1), timed(1, 23)];

    assert_eq!(
        words(&one_row_of(work)),
        "⋯ 1 call · 23 ms",
        "a work under a second says the milliseconds it took, and never a tenth of a second that \
         reads as none"
    );
}

#[test]
fn a_work_taking_longer_than_a_minute_says_its_minutes_and_seconds() {
    let work = vec![call(1), timed(1, 90_000)];

    assert_eq!(
        words(&one_row_of(work)),
        "⋯ 1 call · 1m 30s",
        "a work that took longer than a minute says its minutes and the seconds under them"
    );
}

#[test]
fn a_url_an_open_names_is_no_file() {
    let work = vec![
        named(
            1,
            "open_in_browser",
            r#"{"url": "https://example.test/notes.html"}"#,
        ),
        timed(1, 4_100),
    ];

    assert_eq!(
        words(&one_row_of(work)),
        "⋯ 1 call · 4.1 s",
        "an open call that names a url read no file of this workspace, so the work counts none"
    );
}

#[test]
fn a_work_whose_results_carry_no_time_says_no_time() {
    let work = vec![call(1), timed(1, 0)];

    assert_eq!(
        words(&one_row_of(work)),
        "⋯ 1 call",
        "a work whose results carry no time says no time rather than a time of nothing"
    );
}

#[test]
fn the_run_in_flight_draws_its_calls_and_results_and_no_work_row() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(Entry::Prompt {
        text: SecretSet::default().redact("triage the retry test"),
    });
    rows.push(turn(1));
    rows.push(thought(1));
    rows.push(call(1));
    rows.push(timed(1, 4_100));

    rows.text("the retry test is the one to read");
    rows.live(None);

    let laid: Vec<String> = rows
        .window(Scroll::Back(0), 40)
        .pieces()
        .iter()
        .flat_map(|piece| (0..piece.rows).map(move |row| (piece.entry, row)))
        .map(|(entry, row)| words(&rows.rows(entry)[usize::from(row)]))
        .collect();
    assert!(
        laid.iter().any(|row| row == "│ turn 1"),
        "the run in flight draws its thought as it lands: {laid:?}"
    );
    assert!(
        laid.iter().any(|row| row.starts_with("  │ ✓ bash ls")),
        "and the call the result settled: {laid:?}"
    );
    assert!(
        laid.iter().any(|row| row == "  │ ✓ bash ls 4.1 s ⋯5"),
        "and the closed call counts its withheld result: {laid:?}"
    );
    assert!(
        !laid
            .iter()
            .any(|row| row.starts_with("⋯") && row.contains("call")),
        "and no work row of its own, because the work is not settled: {laid:?}"
    );
}

#[test]
fn a_run_of_two_turns_leaves_one_row_for_the_work_of_both() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    for entry in [
        asked_for(1),
        turn(1),
        call(1),
        timed(1, 4_000),
        answer(1),
        turn(2),
        call(2),
        timed(2, 100),
        answer(2),
        stop_entry(Stop::Final),
    ] {
        rows.push(entry);
    }
    let work: Vec<String> = rows.rows(1).iter().map(words).collect();
    assert_eq!(
        work,
        ["⋯ 2 calls · 4.1 s"],
        "the work of a run that took two turns is one row, counted across both of them: {work:?}"
    );
    for at in [2, 3, 4] {
        assert!(
            rows.rows(at).is_empty(),
            "the answer the run went past and the second turn's call are drawn in that one row: \
             {:?}",
            rows.rows(at).iter().map(words).collect::<Vec<String>>()
        );
    }
    let answer: Vec<String> = rows.rows(6).iter().map(words).collect();
    assert!(
        answer
            .iter()
            .any(|row| row.trim_start().starts_with("The closing fence")),
        "and the answer the run ended on stands under it as the answer it is: {answer:?}"
    );
}

#[test]
fn the_run_in_flight_draws_its_work_whole_as_each_turn_ends() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    for entry in [
        asked_for(1),
        turn(1),
        call(1),
        timed(1, 4_000),
        answer(1),
        turn(2),
        call(2),
        timed(2, 100),
    ] {
        rows.push(entry);
    }

    let laid: Vec<(usize, String)> = rows
        .window(Scroll::Back(0), 40)
        .pieces()
        .iter()
        .flat_map(|piece| (0..piece.rows).map(move |row| (piece.entry, row)))
        .map(|(entry, row)| (entry, words(&rows.rows(entry)[usize::from(row)])))
        .collect();
    let said: Vec<&String> = laid.iter().map(|(_, row)| row).collect();
    assert!(
        said.iter().any(|row| row.starts_with("  │ ✓ bash ls")),
        "the run in flight draws the call of the turn that ended: {said:?}"
    );
    assert!(
        said.iter().any(|row| row
            .trim_start()
            .starts_with("The closing fence is what ends")),
        "and the answer that turn wrote stands under it: {said:?}"
    );
    assert!(
        !said.iter().any(|row| row.starts_with("⋯")),
        "and no work row stands anywhere, because the exchange is the one being watched: {said:?}"
    );
}

#[test]
fn a_work_settles_under_the_answer_that_ended_it() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    for entry in [asked_for(1), turn(1), call(1), timed(1, 4_100), answer(1)] {
        rows.push(entry);
    }
    assert!(
        !rows.rows(2).is_empty(),
        "the exchange is the one being watched, so its work is drawn whole under the answer"
    );

    rows.push(stop_entry(Stop::Final));
    let work: Vec<String> = rows.rows(1).iter().map(words).collect();
    assert_eq!(
        work,
        ["⋯ 1 call · 4.1 s"],
        "the stop that lands under the answer settles the work above it, and the rows the work was \
         drawn as are laid again as its one row: {work:?}"
    );
}

#[test]
fn one_key_opens_the_newest_settled_works_row_and_the_same_key_closes_it_again() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(Entry::Prompt {
        text: SecretSet::default().redact("triage the retry test"),
    });
    rows.push(call(1));
    rows.push(timed(1, 4_100));
    rows.push(answer(1));
    rows.push(stop_entry(Stop::Final));

    let closed: Vec<String> = rows.rows(1).iter().map(words).collect();
    assert_eq!(
        closed,
        ["⋯ 1 call · 4.1 s"],
        "the settled work begins as its one row: {closed:?}"
    );
    let laid = rows.lays();

    assert!(
        rows.toggle_newest(),
        "the newest settled work has a row for the key to open"
    );
    assert_eq!(
        rows.lays(),
        laid,
        "opening a work lays nothing by itself: the next paint lays the one entry it opened"
    );

    let opened: Vec<String> = rows.rows(1).iter().map(words).collect();
    assert_eq!(
        opened[0], "  │ ✓ bash ls 4.1 s ⋯5",
        "the opened work is drawn under the prompt as its entries are: {opened:?}"
    );
    assert_eq!(
        rows.lays(),
        laid + 1,
        "the entry was laid out once, at the fold it was opened to"
    );

    assert!(
        rows.toggle_newest(),
        "the same key closes it again, because the work it opened is the one it closes"
    );
    assert!(rows.rows(1).iter().any(|row| words(row).contains("ls")));
    assert!(rows.toggle_newest());
    rows.rows(1);
    assert!(rows.toggle(1));
    let reclosed: Vec<String> = rows.rows(1).iter().map(words).collect();
    assert_eq!(
        reclosed, closed,
        "and the rows it closes to are the row the reader was handed before: {reclosed:?}"
    );

    let mut short = Rows::new();
    short.measure(Measure::new(80, Surface::none(), None));
    short.push(result(1, Exit::Code(0)));
    assert!(
        !short.toggle_newest(),
        "a work the record has not written past is no row, so the key answers nothing"
    );
}

#[test]
fn a_work_a_reader_opened_stays_open_through_a_resize_and_the_entry_after_it() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(Entry::Prompt {
        text: SecretSet::default().redact("triage the retry test"),
    });
    rows.push(named(
        1,
        "bash",
        r#"{"command": "cargo test -p sindri --test rows -- --nocapture"}"#,
    ));
    rows.push(long_result(1));
    rows.push(answer(1));
    rows.push(stop_entry(Stop::Final));
    assert!(
        rows.toggle_newest(),
        "the settled work is one the key opens"
    );
    rows.rows(1);
    assert!(rows.toggle_newest());
    let opened = rows.rows(1).len();
    let laid = rows.lays();

    rows.measure(Measure::new(30, Surface::none(), None));
    let reflowed = rows.rows(1).len();
    assert_eq!(
        rows.lays(),
        laid + 1,
        "the narrower band re-lays the opened work once"
    );
    assert!(
        reflowed > opened,
        "the same work takes more rows at thirty columns than at eighty: {reflowed} against \
         {opened}"
    );

    rows.push(thought(2));
    let beside: Vec<String> = rows.rows(4).iter().map(words).collect();
    assert_eq!(
        beside,
        vec![String::from("│ turn 2")],
        "the entry beside it is the one row it is drawn as: {beside:?}"
    );
    let still: Vec<String> = rows.rows(1).iter().map(words).collect();
    assert_eq!(
        still[0], "  │ ✓ bash 1.8 s",
        "the work the reader opened is still open with an entry landing after it: {still:?}"
    );

    rows.push(Entry::Prompt {
        text: SecretSet::default().redact("and the prompt after it"),
    });
    let after: Vec<String> = rows.rows(1).iter().map(words).collect();
    assert_eq!(
        after[0], "  │ ✓ bash 1.8 s",
        "and the prompt after it is a word of the exchange below, so the work stands as open as \
         the reader left it: {after:?}"
    );
}

fn the_long_call() -> Rows {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(asked_for(1));
    rows.push(call(1));
    rows.push(long_result(1));
    rows.push(answer(1));
    rows.push(stop_entry(Stop::Final));
    rows
}

#[test]
fn a_row_the_mark_is_grown_over_opens_the_work_it_stands_on() {
    let mut rows = the_long_call();
    assert_eq!(
        rows.rows(1).len(),
        1,
        "the settled work is one row before the reader opens it"
    );
    assert!(
        rows.open(1),
        "a row the mark is grown over opens the work it stands on"
    );

    rows.rows(1);
    assert!(rows.open(1));
    let opened: Vec<String> = rows.rows(1).iter().map(words).collect();
    assert_eq!(
        opened[..2],
        ["  │ ✓ bash 1.8 s", "  │ ls"],
        "the opened work keeps the call's head and the words it was called with: {opened:?}"
    );
    assert_eq!(
        kept_back_row(rows.rows(1)).as_deref(),
        Some("  │ ⋯ 17 rows kept back"),
        "and the result inside it keeps its own fold, its count and the head it is handed by: \
         {opened:?}"
    );
    assert_eq!(
        opened.len(),
        8,
        "two rows of the call, four of the head and the count: {opened:?}"
    );
}

#[test]
fn a_result_inside_an_opened_work_keeps_its_own_fold() {
    let mut rows = the_long_call();
    assert!(rows.open(1), "the work the result stands in is open");
    assert!(
        rows.open(1),
        "a row inside the opened work opens the fold of the result it stands on"
    );

    let whole: Vec<String> = rows.rows(1).iter().map(words).collect();
    assert_eq!(
        kept_back_row(rows.rows(1)),
        Some(String::from("  │ ⋯ 17 rows kept back")),
        "an opened call still bounds its result: {whole:?}"
    );
    assert!(
        whole.iter().any(|row| row.contains("a_row_of_output_1")),
        "and every row the fold kept back is drawn: {whole:?}"
    );
}

#[test]
fn an_exchange_that_did_no_work_draws_no_work_row() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(Entry::Prompt {
        text: SecretSet::default().redact("triage the retry test"),
    });
    rows.push(turn(1));
    rows.push(thought(1));
    rows.push(answer(1));
    rows.push(stop_entry(Stop::Final));

    assert!(
        rows.rows(1).is_empty(),
        "the turn of an exchange that did no work draws no row, and no work row stands in its \
         place: {:?}",
        rows.rows(1).iter().map(words).collect::<Vec<String>>()
    );
    assert_eq!(
        rows.rows(2).iter().map(words).collect::<Vec<String>>(),
        ["│ turn 1"],
        "its thought stands where it did, because a work that made no call and read no file has no \
         number to count"
    );
    assert!(
        !rows.open(1),
        "a work that counts nothing is drawn as no row, so a row grown over it opens nothing"
    );
    assert!(
        !rows.toggle_newest(),
        "and the newest work's fold is no key's either"
    );
}

#[test]
fn a_reasoning_entry_a_run_wrote_is_drawn_from_the_transcript_it_left() {
    let root = tempfile::tempdir().expect("a temp ground");
    let workspace = root.path().join("workspace");
    let state = root.path().join("state");
    for path in [&workspace, &state] {
        std::fs::create_dir_all(path).expect("a directory");
    }
    let boundary = Boundary::from_config(&Config::default(), &workspace, Enforcement::Unsafe)
        .expect("the boundary holds");
    let limits = Limits::default();
    let secrets = SecretSet::default();
    let session = Session::create(&state).expect("a session");
    let mut record = Record::open(
        &session,
        Facts {
            wire: Wire::Anthropic,
            model: "claude-sonnet-4",
            route: None,
            thinking: false,
            boundary: &boundary,
            limits: &limits,
            workspace: &workspace,
            secrets: &secrets,
        },
    )
    .expect("a record");
    record
        .wrote(&Turn {
            reasoning: Some(String::from(
                "the fence is the question: a fence still open is code",
            )),
            ..Turn::answered(1, "read the fence rule", "a fence still open is code")
        })
        .expect("a turn is written whole");
    drop(record);

    let read = read_transcript(session.directory()).expect("the transcript reads back");
    assert!(
        matches!(read.entries().get(1), Some(Entry::Reasoning { .. })),
        "the run's own record holds the thought its turn was thought through: {:?}",
        read.entries()
    );

    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    for entry in read.entries().iter().cloned() {
        rows.push(entry);
    }

    let thought = &rows.rows(1)[0];
    assert_eq!(
        drawn_at(thought, 0),
        Some('│'),
        "the bar of a thought is drawn from the entry the record holds: {thought:?}"
    );
    assert!(
        words(thought).contains("the fence is the question"),
        "and the words behind it are the reasoning the run wrote: {thought:?}"
    );
    assert_eq!(
        inks(thought),
        [Ink::Dim, Ink::Muted],
        "in the ink reasoning is read in: {thought:?}"
    );

    let answer = &rows.rows(2)[0];
    assert!(
        said(&painted(answer, 80)).starts_with("  a fence still open is code"),
        "an answer read back is drawn after the thought of its own turn: {answer:?}"
    );
}

#[test]
fn the_record_writes_a_turn_for_every_turn_while_the_band_draws_no_row_for_one() {
    let root = tempfile::tempdir().expect("a temp ground");
    let workspace = root.path().join("workspace");
    let state = root.path().join("state");
    for path in [&workspace, &state] {
        std::fs::create_dir_all(path).expect("a directory");
    }
    let boundary = Boundary::from_config(&Config::default(), &workspace, Enforcement::Unsafe)
        .expect("the boundary holds");
    let limits = Limits::default();
    let secrets = SecretSet::default();
    let session = Session::create(&state).expect("a session");
    let mut record = Record::open(
        &session,
        Facts {
            wire: Wire::Anthropic,
            model: "claude-sonnet-4",
            route: None,
            thinking: false,
            boundary: &boundary,
            limits: &limits,
            workspace: &workspace,
            secrets: &secrets,
        },
    )
    .expect("a record");
    for (turn, prompt, answer) in [
        (1, "read the fence rule", "a fence still open is code"),
        (2, "and the retry rule", "a retry is the run's own word"),
    ] {
        record
            .wrote(&Turn::answered(turn, prompt, answer))
            .expect("a turn is written whole");
    }
    drop(record);

    let read = read_transcript(session.directory()).expect("the transcript reads back");
    let turns: Vec<u32> = read
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            Entry::Turn { turn, .. } => Some(*turn),
            _ => None,
        })
        .collect();
    assert_eq!(
        turns,
        vec![1, 2],
        "the record writes a turn for every turn the run took: {:?}",
        read.entries()
    );

    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    for entry in read.entries().iter().cloned() {
        rows.push(entry);
    }
    for (at, entry) in read.entries().iter().enumerate() {
        if matches!(entry, Entry::Turn { .. }) {
            assert_eq!(
                rows.rows(at).len(),
                0,
                "and the band draws no row of any of them: {:?}",
                rows.rows(at)
            );
        }
    }
}

#[test]
fn a_transcript_whose_calls_hold_no_identity_pairs_each_result_with_the_call_before_it() {
    let directory = tempfile::tempdir().expect("a session directory");
    let written = [
        thought(1),
        call(1),
        call(1),
        result(1, Exit::Code(0)),
        result(1, Exit::Code(1)),
    ];
    let lines: Vec<String> = written
        .iter()
        .map(|entry| serde_json::to_string(entry).expect("an entry is one line of a transcript"))
        .collect();
    assert!(
        !lines.iter().any(|line| line.contains("\"id\"")),
        "an entry holding no identity is the line this product wrote before identities existed: \
         {lines:?}"
    );
    std::fs::write(
        transcript_path(directory.path()),
        format!("{}\n", lines.join("\n")),
    )
    .expect("a transcript a run wrote");
    let read = read_transcript(directory.path()).expect("the transcript reads back");

    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    for entry in read.entries().iter().cloned() {
        rows.push(entry);
    }

    assert_eq!(rows.len(), 3, "the turn and the two calls it holds");
    assert_eq!(
        said(&painted(&rows.rows(1)[1], 80)),
        "  │ ✓ bash ls 2 ms ⋯5",
        "with no identity to pair by, the first result settles the first call"
    );
    assert_eq!(
        said(&painted(&rows.rows(2)[0], 80)),
        "! │ ✗ bash exit 1 ls 2 ms ⋯4",
        "and the second settles the second, so a session from either side of this change draws"
    );
}

#[test]
fn a_transcript_of_two_calls_pairs_them_by_identity_when_it_is_read_back() {
    let directory = tempfile::tempdir().expect("a session directory");
    let written = [
        thought(1),
        call_of(1, Some("toolu_1")),
        call_of(1, Some("toolu_2")),
        result_of(1, Some("toolu_2"), Exit::Code(1)),
        result_of(1, Some("toolu_1"), Exit::Code(0)),
    ];
    let lines: Vec<String> = written
        .iter()
        .map(|entry| serde_json::to_string(entry).expect("an entry is one line of a transcript"))
        .collect();
    std::fs::write(
        transcript_path(directory.path()),
        format!("{}\n", lines.join("\n")),
    )
    .expect("a transcript a run wrote");
    let read = read_transcript(directory.path()).expect("the transcript reads back");

    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    for entry in read.entries().iter().cloned() {
        rows.push(entry);
    }

    assert_eq!(rows.len(), 3, "the turn and the two calls it holds");
    assert_eq!(
        said(&painted(&rows.rows(1)[1], 80)),
        "  │ ✓ bash ls 2 ms ⋯5",
        "the identity survives the file it is written to, so the call it names settles here"
    );
    assert_eq!(
        said(&painted(&rows.rows(2)[0], 80)),
        "! │ ✗ bash exit 1 ls 2 ms ⋯4",
        "and the call below it takes its own result, read back in the other order"
    );
}

#[test]
fn an_answer_is_never_folded_however_long_it_runs() {
    let text: String = (1..=40)
        .map(|line| format!("line {line} of the answer.\n"))
        .collect();
    let entry = Entry::Assistant {
        turn: 1,
        text: SecretSet::default().redact(&text),
    };
    let rows = layout(&entry, 80);
    let drawn: Vec<String> = rows.iter().map(words).collect();

    assert!(
        rows.len() > 7,
        "the answer runs longer than any fold, so it has the rows a fold would cut: {drawn:?}"
    );
    assert!(
        drawn
            .iter()
            .any(|row| row.contains("line 40 of the answer")),
        "an answer is the reader's own, so it is drawn whole however long it runs and its last \
         words are drawn: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|row| row.contains("kept back")),
        "no row of an answer counts what is kept back, because none of it is: {drawn:?}"
    );
}

#[test]
fn a_call_that_exited_zero_settles_on_a_check_and_its_code() {
    let rows = layout(&result(1, Exit::Code(0)), 40);
    let header = painted(&rows[0], 40);

    assert_eq!(said(&header), "✓ bash 2 ms");
    assert_eq!(cell_inks(&header)[0], Ink::Ok, "the check is the good ink");
    assert!(
        cell_inks(&header)[2..6]
            .iter()
            .all(|ink| *ink == Ink::Plain),
        "and the facts beside it are faded: {:?}",
        cell_inks(&header)
    );
    assert!(
        cell_inks(&header)[6..].iter().all(|ink| *ink == Ink::Dim),
        "the duration keeps its quieter ink"
    );
}

#[test]
fn a_call_that_failed_settles_on_a_cross_and_the_code_it_exited_with() {
    let rows = layout(&result(1, Exit::Code(1)), 40);
    let header = painted(&rows[0], 40);

    assert_eq!(said(&header), "✗ bash exit 1 2 ms");
    assert_eq!(cell_inks(&header)[0], Ink::Err, "the cross is the bad ink");
}

#[test]
fn a_result_body_is_drawn_in_the_quieter_ink_that_says_it_is_not_the_answer() {
    let rows = layout(&result(1, Exit::Code(0)), 40);
    let body = drawn_inks(&rows[1..rows.len() - 1], 40);

    assert!(
        !body.is_empty(),
        "a result with output has a body under its verdict row to draw"
    );
    assert!(
        body.iter().all(|ink| *ink == Ink::Muted),
        "every cell of a result's body is drawn in the quieter ink, so a run of output reads \
         as one quiet run and never as prose the model wrote: {body:?}"
    );

    let answer = layout(&answer(1), 80);
    let words = drawn_inks(&answer, 80);

    assert!(
        !words.is_empty(),
        "the answer a run wrote is rows of its own to draw"
    );
    assert!(
        words.iter().all(|ink| *ink == Ink::Plain),
        "an answer's words keep the plain ink they wear today: {words:?}"
    );
}

#[test]
fn a_call_the_timeout_killed_says_timed_out() {
    let header = painted(&layout(&result(1, Exit::TimedOut), 40)[0], 40);

    assert_eq!(said(&header), "✗ bash timed out 2 ms");
    assert_eq!(cell_inks(&header)[0], Ink::Err);
}

#[test]
fn a_cancelled_call_is_a_row_and_not_a_dangling_spinner() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(call(1));
    let in_flight = said(&painted(&rows.rows(0)[0], 80));
    assert_eq!(
        in_flight, "  │ … bash running ls",
        "a call that has not settled names itself and claims nothing"
    );

    rows.push(result(1, Exit::Cancelled));
    let settled = painted(&rows.rows(0)[0], 80);

    assert_eq!(
        said(&settled),
        "! │ ✗ bash cancelled ls 2 ms ⋯4",
        "the row the cancelled call settles on says what stopped it"
    );
    assert_eq!(cell_inks(&settled)[4], Ink::Err);
}

#[test]
fn a_wave_of_calls_settles_its_rows_in_the_order_the_run_wrote_them() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(call(1));
    rows.push(call(1));
    rows.push(result(1, Exit::Code(0)));
    rows.push(result(1, Exit::Code(1)));

    assert_eq!(rows.len(), 2, "two calls, two rows");
    assert_eq!(
        said(&painted(&rows.rows(0)[0], 80)),
        "  │ ✓ bash ls 2 ms ⋯5",
        "the first result settles the first call"
    );
    assert_eq!(
        said(&painted(&rows.rows(1)[0], 80)),
        "! │ ✗ bash exit 1 ls 2 ms ⋯4",
        "and the second settles the second"
    );
}

#[test]
fn a_result_settles_the_call_it_names_when_a_turn_holds_two_calls_to_one_tool() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(call_of(1, Some("toolu_1")));
    rows.push(call_of(1, Some("toolu_2")));
    rows.push(result_of(1, Some("toolu_2"), Exit::Code(1)));
    rows.push(result_of(1, Some("toolu_1"), Exit::Code(0)));

    assert_eq!(rows.len(), 2, "two calls, two rows");
    assert_eq!(
        said(&painted(&rows.rows(0)[0], 80)),
        "  │ ✓ bash ls 2 ms ⋯5",
        "the first call wears the verdict of the result that named it, though that result landed \
         after the one that named the call below it"
    );
    assert_eq!(
        said(&painted(&rows.rows(1)[0], 80)),
        "! │ ✗ bash exit 1 ls 2 ms ⋯4",
        "and the second call wears the verdict of its own result, so neither is guessed"
    );
}

#[test]
fn a_result_naming_a_call_the_cache_never_held_opens_a_row_of_its_own() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(call_of(1, Some("toolu_1")));
    rows.push(result_of(1, Some("toolu_2"), Exit::Code(0)));

    assert_eq!(
        rows.len(),
        2,
        "a result settles no call it does not name, so it opens a row under the one it leaves \
         waiting"
    );
    assert_eq!(
        said(&painted(&rows.rows(0)[0], 80)),
        "  │ … bash running ls",
        "the call the result never named still waits for its own"
    );
    assert_eq!(
        said(&painted(&rows.rows(1)[0], 80)),
        "  │ ✓ bash 2 ms",
        "and the result stands alone, saying its verdict and the name the call row it never \
         settled would have held"
    );
}

#[test]
fn a_settled_call_keeps_its_words_above_the_row_that_says_how_it_ended() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(call(1));
    rows.push(result(1, Exit::Code(0)));

    assert_eq!(
        rows.len(),
        1,
        "the result settled the call instead of joining it"
    );
    assert!(rows.open(0), "the reader opens the call to read its result");
    let drawn: Vec<String> = rows.rows(0).iter().map(words).collect();
    assert_eq!(
        drawn[..2],
        ["  │ ✓ bash 2 ms", "  │ ls"],
        "the entry is the call's rows first, so what was run stands above what came of it: \
         {drawn:?}"
    );
    assert_eq!(
        drawn.last().unwrap(),
        "  │ exit 0 · 7 bytes",
        "and the result's row under them: {drawn:?}"
    );
}

#[test]
fn settling_a_call_lays_that_entry_again_and_leaves_the_history_alone() {
    let mut rows = Rows::new();
    for which in 1..=3 {
        rows.push(thought(which));
        rows.push(answer(which));
    }
    rows.push(call(4));
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.window(Scroll::Tail, 40);
    let laid = rows.lays();

    let settled_at = rows.len() - 1;
    let history: Vec<Vec<Row>> = (0..settled_at).map(|at| rows.rows(at).to_vec()).collect();
    assert_eq!(
        rows.lays(),
        laid,
        "reading back what was laid out costs nothing"
    );

    rows.push(result(4, Exit::Code(1)));
    rows.window(Scroll::Tail, 40);

    assert_eq!(
        rows.lays(),
        laid + 1,
        "one entry was laid again when the call settled"
    );
    for (at, was) in history.into_iter().enumerate() {
        assert_eq!(
            rows.rows(at),
            was.as_slice(),
            "entry {at} was laid out again, and nothing above the call changed"
        );
    }
    assert_eq!(
        said(&painted(&rows.rows(settled_at)[1], 80)),
        "! │ ✗ bash exit 1 ls 2 ms ⋯4",
        "and the entry the call opened is the one that was laid again"
    );
    assert_eq!(
        rows.lays(),
        laid + 1,
        "reading the settled row back costs nothing either"
    );
}

#[test]
fn a_fence_that_opens_a_live_answer_claims_no_ground_of_its_own() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(40, Surface::none(), None));
    rows.text("```rust\nfn main() {\n");
    rows.live(Some(&Pulse::live(4_200).head()));

    let laid = rows.rows(0);
    assert!(
        laid.len() > 1,
        "the fence opens the answer and runs past the marker's own row"
    );

    let palette = Palette::TRUECOLOR;
    let well = palette.band(Band::Well);
    for (at, row) in laid.iter().enumerate() {
        let area = Rect::new(0, u16::try_from(at).expect("a frame this short"), 40, 1);
        let mut buffer = Buffer::empty(area);
        pen::claim(&mut buffer, area, palette.ground(Some(Band::Well)));
        row.paint(
            area,
            &mut buffer,
            &palette,
            &mut Links::none(),
            &mut Sizes::none(),
        );
        let kept: Vec<Color> = (0..40).map(|x| buffer[(x, area.y)].bg).collect();
        assert_eq!(
            kept,
            [well; 40],
            "row {at} of {:?} left the well under it as it found it",
            said(&painted(row, 40))
        );
    }
}

#[test]
fn a_fence_that_opens_a_live_answer_keeps_its_picture_under_the_markers_row() {
    let text = "```mermaid\nflowchart TD\n  A-->B\n```\nand the prose under it\n";
    let surface = Surface::of(None, CellSize::new(10, 20), true, false);
    let mut rows = Rows::new();
    rows.measure(Measure::new(40, surface.clone(), None));
    rows.text(text);
    let head = Pulse::live(4_200).head();
    rows.live(Some(&head));

    let laid = rows.rows(0);
    let picture = laid[1]
        .picture()
        .expect("the fence opens the marked answer, so its picture stands under the head's row")
        .cells()
        .rows();
    assert!(
        laid.len() >= usize::from(picture),
        "the rows laid are the picture's block: {picture} rows of picture, {} of answer",
        laid.len()
    );
    assert_eq!(
        said(&painted(&laid[0], 40)),
        head.text(),
        "the marker stands on a row of its own, above the fence it opens"
    );

    let mut settled = Rows::new();
    settled.measure(Measure::new(40, surface, None));
    settled.push(Entry::Assistant {
        turn: 1,
        text: SecretSet::default().redact(text),
    });
    let drawn = settled.rows(0);
    assert_eq!(
        drawn
            .iter()
            .position(|row| row.picture().is_some())
            .map(|at| at + 1),
        laid.iter().position(|row| row.picture().is_some()),
        "the fence's picture stands directly under the head's row, one row lower than the \
         settled answer draws it and no row of it given up to the marker"
    );
}

#[test]
fn a_row_under_a_marker_moves_the_run_it_names_with_its_words() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(40, Surface::none(), None));
    rows.text("[the spec](https://example.test/spec) and the prose under it\n");
    let head = Pulse::live(4_200).head();
    rows.live(Some(&head));

    let marked = rows.rows(0)[1].clone();
    let (buffer, links) = laid(&marked, Rect::new(0, 0, 40, 1));
    let drawn: String = (0..marked.width())
        .map(|x| {
            buffer
                .cell((x, 0))
                .expect("a cell of the row")
                .symbol()
                .to_owned()
        })
        .collect();
    let at = drawn
        .find("the spec")
        .expect("the answer's own words stand in the row");
    let column = u16::try_from(drawn[..at].chars().count()).expect("a column of a row this wide");

    assert_eq!(
        links.at(0, column),
        Some("https://example.test/spec"),
        "the way begins on the first cell of `the spec`: {drawn:?}"
    );
    assert_eq!(
        links.at(0, column + 7),
        Some("https://example.test/spec"),
        "and covers its last"
    );
    assert_eq!(
        links.at(0, column + 8),
        None,
        "no cell past it is a way there"
    );
    let marker = rows.rows(0)[0].clone();
    let (buffer, links) = laid(&marker, Rect::new(0, 0, 40, 1));
    for column in 0..40 {
        assert_eq!(
            links.at(0, column),
            None,
            "column {column} of the marker's own row names nothing: {buffer:?}"
        );
    }
}

fn laid(row: &Row, area: Rect) -> (Buffer, Links) {
    let mut buffer = Buffer::empty(area);
    let mut links = Links::none();
    row.paint(
        area,
        &mut buffer,
        &Palette::TRUECOLOR,
        &mut links,
        &mut Sizes::none(),
    );
    (buffer, links)
}

#[test]
fn a_run_of_a_row_that_names_a_destination_is_drawn_word_for_word_and_names_it_beside_the_frame() {
    let row = Row::of([
        (String::from("  "), Ink::Plain),
        (String::from("the spec"), Ink::Muted),
    ])
    .linking(2, 8, "https://example.test/spec");

    let (_, links) = laid(&row, Rect::new(0, 3, 40, 1));

    assert_eq!(
        links.at(3, 2),
        Some("https://example.test/spec"),
        "the run's first cell names the destination the frame writes before it"
    );
    assert_eq!(
        links.at(3, 9),
        Some("https://example.test/spec"),
        "and so does its last"
    );
    assert_eq!(links.at(3, 10), None, "no cell past the run is a way there");
    assert_eq!(
        links.at(3, 1),
        None,
        "and the gutter before it is no way to anywhere"
    );
    assert_eq!(
        row.width(),
        10,
        "the destination spent no column: the row is as wide as its words"
    );
}

#[test]
fn a_row_that_names_no_destination_is_drawn_as_it_was_and_lays_nothing() {
    let row = Row::of([
        (String::from("  "), Ink::Plain),
        (String::from("keys"), Ink::Plain),
    ]);

    let (buffer, links) = laid(&row, Rect::new(0, 0, 40, 1));

    assert!(
        links.is_empty(),
        "a row that names nothing leaves the frame no way to anywhere"
    );
    assert_eq!(
        buffer.cell((2, 0)).expect("a cell of the row").symbol(),
        "k",
        "and its words are drawn where they always were"
    );
}

#[test]
fn a_run_wider_than_the_row_it_was_laid_on_names_nothing_on_the_row_below() {
    let area = Rect::new(0, 0, 20, 2);
    let mut buffer = Buffer::empty(area);
    let mut links = Links::none();
    let row = Row::of([(String::from("the spec"), Ink::Plain)]).linking(0, 80, "https://x.test/s");
    row.paint(
        Rect { height: 1, ..area },
        &mut buffer,
        &Palette::TRUECOLOR,
        &mut links,
        &mut Sizes::none(),
    );
    Row::of([(String::from("and its gate"), Ink::Plain)]).paint(
        Rect {
            y: 1,
            height: 1,
            ..area
        },
        &mut buffer,
        &Palette::TRUECOLOR,
        &mut links,
        &mut Sizes::none(),
    );

    assert_eq!(links.at(0, 18), Some("https://x.test/s"));
    assert_eq!(
        links.at(0, 19),
        Some("https://x.test/s"),
        "the run covers every cell of the row it was laid on, to its last"
    );
    assert_eq!(
        links.at(1, 0),
        None,
        "and no cell of the row below it is a way anywhere: a run is one row's, and a wrap is \
         the next row's own name"
    );
}

#[test]
fn a_row_set_under_a_gutter_moves_the_run_it_names_with_its_words() {
    let row = Row::of([(String::from("the spec"), Ink::Plain)])
        .linking(0, 8, "https://example.test/spec")
        .guttered("│ ", Ink::Dim);

    let (buffer, links) = laid(&row, Rect::new(0, 0, 40, 1));

    assert_eq!(
        buffer.cell((0, 0)).expect("a cell of the row").symbol(),
        "│",
        "the gutter is the row's first column"
    );
    assert_eq!(
        links.at(0, 2),
        Some("https://example.test/spec"),
        "and the way begins where the words it covers do"
    );
    assert_eq!(
        links.at(0, 1),
        None,
        "never on the gutter the words were moved past"
    );
}

#[test]
fn a_row_set_under_a_gutter_keeps_the_picture_it_stands_on() {
    let surface = Surface::of(None, CellSize::new(10, 20), true, false);
    let rows = markdown::rows_on("```mermaid\nflowchart TD\n  A-->B\n```", 40, &surface);
    let at = rows
        .iter()
        .position(|row| row.picture().is_some())
        .expect("the fence is a diagram on a terminal that places pictures");
    let guttered = rows[at].clone().guttered("│ ", Ink::Dim);

    assert_eq!(
        guttered.picture(),
        rows[at].picture(),
        "a picture is placed from the band's own edge, so a gutter moves the words and not it"
    );
    assert_eq!(
        guttered.width(),
        rows[at].width() + 2,
        "and the gutter takes its two columns of the row: {guttered:?}"
    );
    assert_eq!(
        drawn_at(&guttered, 0),
        Some('│'),
        "the gutter is the row's first column: {guttered:?}"
    );
    assert_eq!(
        words_column(&guttered),
        words_column(&rows[at]).map(|column| column + 2),
        "and the words stand past it: {guttered:?}"
    );
}

fn thumb_of(turns: u32, band: u16, scroll: Scroll) -> Option<sindri::rows::Thumb> {
    let mut rows = Rows::new();
    rows.measure(Measure::new(120, Surface::none(), None));
    for which in 1..=turns {
        rows.push(thought(which));
    }
    assert_eq!(
        rows.height(),
        turns,
        "one thought is one row of a 120-column band"
    );
    rows.thumb(scroll, band)
}

#[test]
fn the_thumb_spans_the_bands_share_of_a_transcript_taller_than_it() {
    let half = thumb_of(80, 40, Scroll::Back(40))
        .expect("a band of forty rows of an eighty-row transcript has a thumb");
    assert_eq!(
        half.span(),
        20,
        "a band of forty rows is half of an eighty-row transcript, so its thumb covers half the band"
    );

    let skinny = thumb_of(80, 36, Scroll::Back(44))
        .expect("a band of thirty-six rows of one has a thumb too");
    assert_eq!(
        skinny.span(),
        16,
        "thirty-six rows of eighty is sixteen and a fifth of the band, which a reader is shown as sixteen: a thumb rounds to the nearest cell and never to none"
    );
}

#[test]
fn the_thumb_follows_the_window_row_for_row() {
    let head =
        thumb_of(80, 36, Scroll::Back(44)).expect("a head that is off the tail draws a thumb");
    assert_eq!(
        head.rows(),
        0..16,
        "at the head of the transcript the thumb opens the band, covering the sixteen rows of it that are the whole transcript's share"
    );

    let middle = thumb_of(80, 36, Scroll::Back(22)).expect("half way back still draws a thumb");
    assert_eq!(
        middle.rows(),
        10..26,
        "half way from the head to the tail stands the thumb half way down the twenty rows the band leaves it"
    );

    let foot = thumb_of(80, 36, Scroll::Back(1)).expect("one row off the tail still draws a thumb");
    assert_eq!(
        foot.rows(),
        20..36,
        "one row off the tail stands the thumb at the foot of the band, so the reader sees it leave"
    );
}

#[test]
fn a_band_with_nothing_to_point_at_draws_no_thumb() {
    assert_eq!(
        thumb_of(80, 36, Scroll::Tail),
        None,
        "a reader following the run at the tail is shown the newest rows, and a thumb there would sit on them"
    );
    assert_eq!(
        thumb_of(36, 36, Scroll::Back(1)),
        None,
        "a transcript no taller than its band is all in view, so there is nothing to point at"
    );
    assert_eq!(
        thumb_of(80, 1, Scroll::Back(1)),
        None,
        "a band of one row has no share of the whole to point at"
    );

    for cols in 2..=3 {
        let mut narrow = Rows::new();
        narrow.measure(Measure::new(cols, Surface::none(), None));
        for which in 1..=80 {
            narrow.push(thought(which));
        }
        assert_eq!(
            narrow.thumb(Scroll::Back(44), 36),
            None,
            "a band of {cols} columns holds no gutter beside a wide glyph, which is set in the \
             first column instead: it loses the thumb before it loses a word"
        );
    }

    let mut roomy = Rows::new();
    roomy.measure(Measure::new(4, Surface::none(), None));
    for which in 1..=80 {
        roomy.push(thought(which));
    }
    assert!(
        roomy.thumb(Scroll::Back(44), 36).is_some(),
        "and four columns hold the gutter beside a word, so the thumb is drawn there"
    );
}

fn stop_entry(stop: Stop) -> Entry {
    Entry::Stop { stop }
}

fn failed() -> Stop {
    Stop::Error(SecretSet::default().redact("the wire refused\nafter the second try"))
}

#[test]
fn every_stop_but_a_final_one_is_drawn_under_its_own_word_on_the_mark_it_wears() {
    let stops = [
        (Stop::MaxTurns(Some(250)), "✗ max_turns", Ink::Err),
        (Stop::Budget(Budget::Clock), "✗ budget", Ink::Err),
        (Stop::Budget(Budget::Output), "✗ budget", Ink::Err),
        (Stop::Cancelled, "✗ cancelled", Ink::Err),
        (failed(), "✗ error", Ink::Err),
    ];
    for (stop, said, ink) in stops {
        let rows = layout(&stop_entry(stop.clone()), 40);

        assert_eq!(
            words(&rows[0]),
            said,
            "{} is drawn under its own word, so a reader reads why it stopped",
            stop.word()
        );
        assert_eq!(
            inks(&rows[0]),
            vec![ink, Ink::Plain, Ink::Dim],
            "the mark in the ink its verdict wears, and the word a rung quieter than it"
        );
    }
}

#[test]
fn an_error_stop_carries_one_line_of_its_words_and_no_other_stop_carries_a_line() {
    let rows = layout(&stop_entry(failed()), 60);
    let drawn: Vec<String> = rows.iter().map(words).collect();

    assert_eq!(
        drawn,
        vec![String::from("✗ error"), String::from("  the wire refused")],
        "an error carries one line of the run's own words about it, and the rest stays unsaid: \
         {drawn:?}"
    );

    for stop in [
        Stop::MaxTurns(Some(250)),
        Stop::Budget(Budget::Clock),
        Stop::Cancelled,
    ] {
        let rows = layout(&stop_entry(stop.clone()), 60);
        assert_eq!(
            rows.len(),
            1,
            "{} says its word and carries no line under it: {rows:?}",
            stop.word()
        );
    }
}

#[test]
fn a_stop_gives_up_its_mark_before_a_word_in_a_band_too_narrow_for_both() {
    let entry = stop_entry(failed());

    for row in layout(&entry, 2) {
        assert!(
            row.width() <= 2,
            "a row of two columns holds no word past them: {row:?}"
        );
        assert!(
            !words(&row).contains('✗'),
            "the mark is given up rather than the words: {row:?}"
        );
    }

    let narrow = layout(&entry, 3);
    let head = &narrow[0];
    assert_eq!(
        drawn_at(head, 0),
        Some('✗'),
        "three columns hold the mark: {head:?}"
    );
    assert_eq!(
        words_column(head),
        Some(2),
        "and the word the cross was given up for follows it: {head:?}"
    );
}

#[test]
fn a_stop_read_back_from_a_transcript_is_drawn_with_the_reason_a_reader_missed() {
    let directory = tempfile::tempdir().expect("a session directory");
    std::fs::write(
        transcript_path(directory.path()),
        "{\"kind\":\"stop\",\"stop\":{\"error\":\"the wire went away\"}}\n",
    )
    .expect("a transcript a run wrote");
    let read = read_transcript(directory.path()).expect("the transcript reads back");

    let drawn: Vec<String> = read
        .entries()
        .iter()
        .flat_map(|entry| layout(entry, 80))
        .map(|row| words(&row))
        .collect();

    assert_eq!(
        drawn,
        vec![
            String::from("✗ error"),
            String::from("  the wire went away")
        ],
        "a stop written by one run reads back as the reason the run stopped: {drawn:?}"
    );
}

#[test]
fn a_run_that_starts_after_a_stop_says_its_words_below_that_stops_entry() {
    let mut view = View::of(
        Capabilities::default(),
        sindri::facts::Facts::default()
            .asked()
            .pulsed(Some(Pulse::live(0))),
        Transcript::none(),
    );
    view.text("the first run's answer");
    view.handed(
        view.facts()
            .clone()
            .pulsed(Some(Pulse::settled(&Stop::Cancelled, 1_200))),
    );
    view.stopped(&Stop::Cancelled);
    let ended = frame::painted(&mut view, 60, 12).words();

    assert_eq!(
        ended[0], "✗ cancelled 1.2s",
        "the marker settles on a row of its own above the answer the run ended on: {ended:?}"
    );
    assert_eq!(
        ended[1], "  the first run's answer",
        "the answer it heads being the row under it: {ended:?}"
    );
    assert_eq!(
        ended[2], "✗ cancelled",
        "and the stop it ended on is the transcript's last entry till a run follows it: {ended:?}"
    );

    view.settle();
    view.handed(view.facts().clone().pulsed(Some(Pulse::live(0))));
    view.text("the second run is working");
    let after = frame::painted(&mut view, 60, 12).words();
    let at = |said: &str| {
        after
            .iter()
            .position(|row| row == said)
            .unwrap_or_else(|| panic!("the frame draws {said:?}: {after:?}"))
    };

    assert!(
        at("✗ cancelled") < at("⠋ 0.0s"),
        "the run after it says its words under that stop rather than above it: {after:?}"
    );
}

#[test]
fn a_refusal_is_the_entry_a_stop_is_beside_the_draft_that_asked_for_it() {
    let mut view = View::of(
        Capabilities::default(),
        facts::Facts::boot(
            Boot {
                wire: None,
                model: None,
                workspace: PathBuf::from("/work/agent"),
                branch: None,
                enforcement: Enforcement::Bubblewrap,
            },
            None,
        ),
        Transcript::none(),
    );
    view.paste("why does the retry test fail");
    let Outcome::Send(prompt) = view.key(Key::Enter) else {
        panic!("a draft typed and sent is the prompt a run is asked with");
    };
    view.run_refused("cannot create the sandbox: bubblewrap is on PATH", prompt);
    let drawn = frame::painted(&mut view, 60, 12).words();
    let whole = drawn.join("\n");
    let at = |said: &str| {
        drawn
            .iter()
            .position(|row| row == said)
            .unwrap_or_else(|| panic!("the frame draws {said:?}: {whole}"))
    };
    let entry = at("✗ error");
    let draft = drawn
        .iter()
        .position(|row| row.contains("›why does the retry test fail"))
        .unwrap_or_else(|| panic!("the frame draws the draft that asked for it: {whole}"));

    assert_eq!(
        drawn[entry + 1],
        "  cannot create the sandbox: bubblewrap is on PATH",
        "a refusal is drawn as the entry a stop is, in the refusal's own words: {whole}"
    );
    assert!(
        entry < draft,
        "and the draft that asked for it is the reader's again, below it in the composer: {whole}"
    );
    assert!(
        !drawn.iter().any(|row| row.trim() == "sindri"),
        "the splash screen a launch opened on gives way to the row the refusal leaves: {whole}"
    );
}

#[test]
fn a_stop_and_the_marker_beside_it_say_the_same_word_and_never_two() {
    let stop = failed();
    let mut view = View::of(
        Capabilities::default(),
        sindri::facts::Facts::default().asked(),
        Transcript::none(),
    );
    view.text("the answer the run got before it stopped");
    view.handed(
        view.facts()
            .clone()
            .pulsed(Some(Pulse::settled(&stop, 1_240))),
    );
    view.stopped(&stop);
    let drawn = frame::painted(&mut view, 40, 12).words();
    let whole = drawn.join("\n");
    let at = |said: &str| {
        drawn
            .iter()
            .position(|row| row == said)
            .unwrap_or_else(|| panic!("the frame draws {said:?}: {whole}"))
    };
    let marker = at("✗ error 1.2s");
    let entry = at("✗ error");

    assert_eq!(
        drawn[marker + 1],
        "  the answer the run got before it",
        "the marker settles on a row of its own above the run's answer: {whole}"
    );
    assert_eq!(
        drawn[entry + 1],
        "  the wire refused",
        "and the run's own words about it stand under the stop: {whole}"
    );
    assert!(
        marker < entry,
        "the stop the run ended on is the transcript's last entry, under its answer: {whole}"
    );
    for word in ["final", "max_turns", "budget", "cancelled"] {
        assert!(
            !whole.contains(word),
            "a frame that stopped on an error says no other reason than error: {whole}"
        );
    }
}

#[test]
fn a_streaming_answer_draws_the_definitions_that_ended_and_never_one_still_arriving() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(40, Surface::none(), None));
    rows.text("a note[^1] here\n\n[^1]: the words it stands for");
    rows.live(None);

    let arriving: Vec<String> = rows.rows(0).iter().map(words).collect();
    assert_eq!(
        arriving,
        ["  a note¹ here"],
        "a definition still arriving is gathered and drawn nowhere, so its answer has no foot yet"
    );

    rows.text("\n\nand the answer goes on");
    rows.live(None);
    let ended: Vec<String> = rows.rows(0).iter().map(words).collect();
    assert_eq!(
        ended,
        [
            String::from("  a note¹ here"),
            String::new(),
            String::from("  and the answer goes on"),
            String::new(),
            format!("  {}", pen::filled(pen::columns(38), '─')),
            String::from("  ¹ the words it stands for"),
        ],
        "the definition ended, so an answer still arriving draws it at the foot behind one hairline"
    );

    rows.push(Entry::Assistant {
        turn: 1,
        text: SecretSet::default()
            .redact("a note[^1] here\n\n[^1]: the words it stands for\n\nand the answer goes on"),
    });
    assert_eq!(
        rows.rows(0).iter().map(words).collect::<Vec<String>>(),
        ended,
        "the answer read from the record draws the foot the stream was already drawing"
    );
}

fn prompt_of_lines(lines: usize) -> Entry {
    let text: Vec<String> = (1..=lines).map(|line| format!("line {line}")).collect();
    Entry::Prompt {
        text: SecretSet::default().redact(text.join("\n")),
    }
}

#[test]
fn a_prompt_longer_than_its_head_draws_its_head_and_the_count_of_rows_kept_back() {
    let rows = layout(&prompt_of_lines(12), 80);
    let drawn: Vec<String> = rows.iter().map(words).collect();

    assert_eq!(
        drawn,
        [
            String::new(),
            String::from("┃›line 1"),
            String::from("┃ line 2"),
            String::from("┃ line 3"),
            String::from("┃ line 4"),
            String::from("⋯ 8 rows kept back"),
        ],
        "a prompt past the head a fold keeps is drawn as that head and one row counting the rows \
         kept back, and never a last row to stand beside them: {drawn:?}"
    );
    assert_eq!(
        rows[5].stands_on(),
        Some(Band::Prompt),
        "the row counting a prompt's rows kept back stands on the prompt's own band, so a press on \
         it is read as a row of that prompt: {:?}",
        rows[5]
    );
    assert_eq!(
        inks(&rows[5]),
        vec![Ink::Dim, Ink::Plain, Ink::Dim],
        "and its marker and its words wear the dim ink a folded result's count wears, so a reader \
         meets one kind of fold"
    );
}

#[test]
fn a_prompt_short_enough_to_draw_whole_is_offered_no_count() {
    for lines in [1, 3, 6] {
        let rows = layout(&prompt_of_lines(lines), 80);
        let drawn: Vec<String> = rows.iter().map(words).collect();

        assert_eq!(
            drawn.len(),
            lines + 1,
            "a prompt of {lines} lines is the blank row above it and one row a line, and no row \\
             standing in for words the reader cannot see: {drawn:?}"
        );
        assert!(
            !drawn.iter().any(|row| row.contains("kept back")),
            "a prompt the band draws whole is offered no count of rows kept back, because it keeps \\
             none: {drawn:?}"
        );
        assert!(
            drawn[lines].ends_with(&format!("line {lines}")),
            "so the last line the reader typed is the last row the prompt draws: {drawn:?}"
        );
    }
}

#[test]
fn one_key_opens_a_folded_prompt_where_no_work_is_drawn_as_a_row_and_closes_it_again() {
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(prompt_of_lines(12));
    rows.push(answer(1));
    rows.push(stop_entry(Stop::Final));

    let folded: Vec<String> = rows.rows(0).iter().map(words).collect();
    assert_eq!(
        folded.len(),
        5,
        "the prompt that opens the conversation draws the head of its fold with no blank row above \
         it: {folded:?}"
    );
    assert!(
        folded[4].contains("kept back"),
        "and the count of the rows it keeps back closes it: {folded:?}"
    );

    assert!(
        rows.toggle_newest(),
        "the newest fold the reader may move is this prompt's, where no work of the exchange is \
         drawn as a row for the key to take instead"
    );
    let opened: Vec<String> = rows.rows(0).iter().map(words).collect();
    assert_eq!(
        opened.len(),
        12,
        "the opened prompt draws every line the reader typed: {opened:?}"
    );
    assert!(
        !opened.iter().any(|row| row.contains("kept back")),
        "and none of it is counted back, because none of it is kept back: {opened:?}"
    );

    assert!(
        rows.toggle_newest(),
        "and the same key folds it again, because a prompt's fold is the reader's too"
    );
    let reclosed: Vec<String> = rows.rows(0).iter().map(words).collect();
    assert_eq!(
        reclosed, folded,
        "so the rows it gives back to the conversation are the ones the reader was handed before: \
         {reclosed:?}"
    );

    assert!(
        rows.open(0),
        "a row the mark is grown over opens the fold the prompt keeps, the way it opens a result's"
    );
    assert_eq!(
        rows.rows(0).len(),
        12,
        "so every line the reader typed is drawn again: {:?}",
        rows.rows(0).iter().map(words).collect::<Vec<String>>()
    );
}

#[test]
fn a_prompt_a_reader_folded_survives_a_reflow_and_counts_the_rows_the_narrower_band_keeps_back() {
    let said = "the retry test is the one to read, and the line it disagrees with is the one";
    let prompt = Entry::Prompt {
        text: SecretSet::default().redact([said; 12].join("\n")),
    };
    let mut rows = Rows::new();
    rows.measure(Measure::new(80, Surface::none(), None));
    rows.push(prompt_of_lines(2));
    rows.push(answer(1));
    rows.push(prompt);
    rows.push(answer(2));
    rows.push(stop_entry(Stop::Final));

    assert_eq!(
        kept_back_row(rows.rows(2)).as_deref(),
        Some("⋯ 8 rows kept back"),
        "at eighty columns a line of the prompt is one row, and the fold counts the eight under the \
         head it draws — the blank row above it no word of the prompt's"
    );
    assert!(
        rows.toggle_newest(),
        "the fold the reader moves is this prompt's"
    );
    let opened: Vec<String> = rows.rows(2).iter().map(words).collect();
    assert_eq!(
        opened.len(),
        13,
        "opened, the prompt draws the blank row above it and every line of its own: {opened:?}"
    );

    rows.measure(Measure::new(40, Surface::none(), None));
    let reflowed = rows.rows(2).len();
    assert!(
        reflowed > opened.len(),
        "the same words take more rows at forty columns than at eighty: {reflowed} against {}",
        opened.len()
    );
    assert_eq!(
        kept_back_row(rows.rows(2)),
        None,
        "a resize is no reader's hand on the fold, so the prompt stays open and counts nothing back"
    );

    assert!(
        rows.toggle_newest(),
        "and the key folds it again at the width it is drawn at"
    );
    let folded: Vec<String> = rows.rows(2).iter().map(words).collect();
    assert_eq!(
        kept_back_row(rows.rows(2)),
        Some(format!("⋯ {} rows kept back", reflowed - 5)),
        "so the count is the rows the narrower band keeps back, and never the count the wider one \
         told: {folded:?}"
    );
    assert_eq!(
        folded.len(),
        6,
        "the blank row above it, the head of four rows and the count under them are all it draws, \
         and no last row beside them: {folded:?}"
    );

    rows.measure(Measure::new(120, Surface::none(), None));
    let wider: Vec<String> = rows.rows(2).iter().map(words).collect();
    assert_eq!(
        kept_back_row(rows.rows(2)).as_deref(),
        Some("⋯ 8 rows kept back"),
        "and a prompt the reader left folded is still folded at the next width, counting the eight \
         rows that width keeps back: {wider:?}"
    );
    assert_eq!(
        wider.len(),
        6,
        "so the head it draws is four rows of its own words at every width, under the blank row \
         that separates it from the exchange above: {wider:?}"
    );
}

fn one_of_every_kind() -> Vec<Entry> {
    let secrets = SecretSet::default();
    vec![
        Entry::Prompt {
            text: secrets.redact("what is the transcript unit, in one line of words"),
        },
        thought(1),
        call(2),
        result(2, Exit::Code(0)),
        result(3, Exit::Code(1)),
        long_result(4),
        Entry::Assistant {
            turn: 5,
            text: secrets.redact("prose, and a fence under it\n```rust\nfn main() {}\n```\n"),
        },
        Entry::Stop {
            stop: Stop::Error(secrets.redact("the wire refused the request")),
        },
    ]
}

fn cells_of(frame: &frame::Frame) -> Vec<(char, Look)> {
    let area = frame.area();
    let mut cells = Vec::new();
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let Some(look) = Look::of(frame.cell(x, y), frame.palette()) else {
                continue;
            };
            cells.push((frame.glyph(x, y), look));
        }
    }
    cells
}

const UNMARKED: [char; 2] = ['·', '─'];

#[test]
fn the_marks_the_keys_screen_names_are_the_marks_the_band_draws_and_no_others() {
    let mut drawn: BTreeSet<(char, &str)> = BTreeSet::new();
    let mut note = |cells: Vec<(char, Look)>| {
        for (glyph, look) in cells {
            if (!glyph.is_ascii() && !UNMARKED.contains(&glyph)) || glyph == FAILED {
                drawn.insert((glyph, look.ink().name()));
            }
        }
    };

    for entry in one_of_every_kind() {
        for row in layout(&entry, 120) {
            note(painted_cells(&row));
        }
    }

    let mut failed = Rows::new();
    failed.measure(Measure::new(120, Surface::none(), None));
    failed.push(call(1));
    failed.push(result(1, Exit::Code(1)));
    for at in 0..failed.len() {
        for row in failed.rows(at) {
            note(painted_cells(row));
        }
    }

    let mut running = Rows::new();
    running.measure(Measure::new(120, Surface::none(), None));
    running.push(asked_for(1));
    running.push(answer(1));
    running.heading(Some(Pulse::live(0).head()));
    for at in 0..running.len() {
        for row in running.rows(at) {
            note(painted_cells(row));
        }
    }

    let mut cut = Rows::new();
    cut.measure(Measure::new(40, Surface::none(), None));
    cut.push(answered(TWO_FENCES));
    let laid = cut.rows(0);
    let band = Rect::new(
        0,
        0,
        40,
        u16::try_from(laid.len()).expect("a frame this short"),
    );
    let mut buffer = Buffer::empty(band);
    let mut links = Links::none();
    let mut sizes = Sizes::none();
    for (y, row) in laid.iter().enumerate() {
        let area = Rect {
            y: band
                .y
                .saturating_add(u16::try_from(y).expect("a frame this short")),
            ..band
        };
        row.paint(
            area,
            &mut buffer,
            &Palette::TRUECOLOR,
            &mut links,
            &mut sizes,
        );
    }
    note(cells_of(&frame::holding(buffer, Palette::TRUECOLOR)));

    let mut scrolled = Rows::new();
    scrolled.measure(Measure::new(120, Surface::none(), None));
    for which in 1..=80 {
        scrolled.push(thought(which));
    }
    let thumb = scrolled
        .thumb(Scroll::Back(1), 40)
        .expect("a band of forty rows of an eighty-row transcript has a thumb");
    let mut band = Buffer::empty(Rect::new(0, 0, 120, 40));
    let palette = Palette::TRUECOLOR;
    for y in band.area.y..band.area.bottom() {
        thumb.paint(band.area, y, &mut band, &palette);
    }
    note(cells_of(&frame::holding(band, palette)));

    let named: BTreeSet<(char, &str)> = sindri::rows::marks()
        .iter()
        .map(|mark| (mark.glyph(), mark.ink().name()))
        .collect();

    assert_eq!(
        named, drawn,
        "the `?` screen names exactly the marks the band draws: a glyph added to the drawing \
         needs its row here, and a row that names a glyph the band draws nowhere is no mark"
    );
}

fn failed_run(exit: Exit, cols: u16) -> Rows {
    let mut rows = Rows::new();
    rows.measure(Measure::new(cols, Surface::none(), None));
    for entry in [
        asked_for(1),
        call(1),
        result(1, exit),
        answer(1),
        stop_entry(Stop::Final),
    ] {
        rows.push(entry);
    }
    rows
}

fn call_rows(rows: &mut Rows) -> Vec<Row> {
    let at = (0..rows.len())
        .find(|at| rows.is_call(*at))
        .expect("the run made a call");
    rows.rows(at).to_vec()
}

#[test]
fn every_row_a_failed_call_holds_opens_with_the_mark_in_the_error_ink() {
    let mut rows = failed_run(Exit::Code(1), 120);
    assert!(
        rows.toggle_newest(),
        "the newest settled work opens on one key, so the rows the call holds are drawn"
    );
    let held = call_rows(&mut rows);
    assert!(
        held.len() > 1,
        "a failed call keeps the line its diagnostic is, and the mark stands on it too: {held:?}"
    );
    for row in &held {
        assert_eq!(
            glyph_at(&painted_row(row, 120), 0),
            Some('!'),
            "the first cell of every row the call holds states the failure: {:?}",
            words(row)
        );
        assert_eq!(
            inks(row).first().copied(),
            Some(Ink::Err),
            "and it states it in the error ink: {:?}",
            words(row)
        );
        assert!(
            row.width() <= 120,
            "the mark takes a cell the row already leaves blank, so no row outgrows the band: {:?}",
            words(row)
        );
    }

    let mut well = failed_run(Exit::Code(0), 120);
    assert!(well.toggle_newest());
    let settled = call_rows(&mut well);
    assert_eq!(
        settled
            .first()
            .and_then(|row| glyph_at(&painted_row(row, 120), 0)),
        Some(' '),
        "and the cell the mark took is one the same call leaves blank when it settles well: \
         {settled:?}"
    );

    for at in 0..rows.len() {
        if rows.is_call(at) {
            continue;
        }
        let marked: Vec<String> = rows.rows(at).iter().map(words).collect();
        let plain: Vec<String> = well.rows(at).iter().map(words).collect();
        assert_eq!(
            marked, plain,
            "the mark is no word of the band, so no row beside the call moved for it"
        );
    }
}

#[test]
fn a_call_that_settled_well_and_a_call_still_running_carry_no_mark() {
    for exit in [Some(Exit::Code(0)), None] {
        let mut rows = Rows::new();
        rows.measure(Measure::new(120, Surface::none(), None));
        rows.push(asked_for(1));
        rows.push(call(1));
        if let Some(exit) = exit {
            rows.push(result(1, exit));
            rows.push(answer(1));
            rows.push(stop_entry(Stop::Final));
        }
        let held = call_rows(&mut rows);
        assert!(!held.is_empty(), "the call is drawn: {held:?}");
        for row in &held {
            assert!(
                !words(row).contains('!'),
                "the mark means failure and nothing else, so a call that settled well or is \
                 still in flight carries none: {:?}",
                words(row)
            );
        }
    }
}

#[test]
fn a_settled_exchange_wears_the_mark_when_its_work_holds_a_failure() {
    let exchange_row = |exit: Exit| {
        let mut rows = failed_run(exit, 120);
        let at = (0..rows.len())
            .find(|at| rows.is_call(*at))
            .expect("the run made a call");
        let band = rows.rows(at).to_vec();
        let row = band
            .first()
            .cloned()
            .expect("a settled exchange is one row");
        (row, band)
    };

    let (failed, marked) = exchange_row(Exit::Code(1));
    assert_eq!(
        marked.len(),
        1,
        "a settled exchange is drawn as one row while nothing opens it: {marked:?}"
    );
    assert_eq!(
        glyph_at(&painted_row(&failed, 120), 1),
        Some('!'),
        "the row states the failure its tally counts, in the cell beside the fold's glyph: {:?}",
        words(&failed)
    );
    assert_eq!(
        inks(&failed).get(1).copied(),
        Some(Ink::Err),
        "in the error ink: {:?}",
        words(&failed)
    );

    let (settled, _) = exchange_row(Exit::Code(0));
    assert_eq!(
        glyph_at(&painted_row(&settled, 120), 1),
        Some(' '),
        "and an exchange whose work held no failure leaves that cell blank: {:?}",
        words(&settled)
    );
}

#[test]
fn a_failed_call_drawn_as_one_row_with_no_room_for_its_content_still_carries_the_mark() {
    let mut rows = failed_run(Exit::Code(1), 30);
    assert!(rows.toggle_newest());
    let held = call_rows(&mut rows);
    let head = held.first().expect("the call is drawn as one row at least");
    assert!(
        words(head).contains("⋯4"),
        "at thirty columns the row has no room for its content and hides it in a count: {:?}",
        words(head)
    );
    assert_eq!(
        glyph_at(&painted_row(head, 30), 0),
        Some('!'),
        "and what a row hides does not unmark it: {:?}",
        words(head)
    );
    assert_eq!(inks(head).first().copied(), Some(Ink::Err));
}
