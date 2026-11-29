use super::*;

fn drawn(row: &Row) -> String {
    let area = Rect::new(0, 0, 80, 1);
    let mut buffer = Buffer::empty(area);
    row.paint(
        area,
        &mut buffer,
        &Palette::TRUECOLOR,
        &mut Links::none(),
        &mut Sizes::none(),
    );
    (0..row.width())
        .map(|x| {
            buffer
                .cell((x, 0))
                .expect("a cell of the row")
                .symbol()
                .to_owned()
        })
        .collect::<String>()
        .trim_end()
        .to_owned()
}

#[test]
fn a_closed_call_that_keeps_nothing_back_states_no_count_at_all() {
    let row = call_row(
        "bash",
        r#"{"command": "ls"}"#,
        Some(Exit::Code(0)),
        Some(2),
        Some(0),
        80,
        None,
    );

    assert_eq!(
        drawn(&row),
        "✓ bash ls 2 ms",
        "a call that closed and kept nothing back says no count, where `⋯0` is the row claiming \
         it hides none"
    );

    let count = call_row(
        "bash",
        r#"{"command": "ls"}"#,
        Some(Exit::Code(0)),
        Some(2),
        Some(1),
        80,
        None,
    );
    assert_eq!(
        drawn(&count),
        "✓ bash ls 2 ms ⋯1",
        "and a call that keeps one row back still states the one it keeps"
    );
}

#[test]
fn the_facts_a_tally_states_are_joined_by_the_gap_the_rail_states_its_own_with() {
    let tally = Tally {
        calls: 2,
        failed: 1,
        files: BTreeSet::from([String::from("rows.rs")]),
        elapsed_ms: 2_400,
        spent: Usage {
            input: Some(48_200),
            output: Some(3_100),
            ..Usage::default()
        },
    };

    let words = tally.words(120);
    assert_eq!(
        words,
        [
            "2 calls", "1 failed", "1 file", "2.4 s", "48.2k in", "3.1k out"
        ]
        .join(ledger::GAP),
        "the separator between two facts of a tally is the rail's one gap, so one figure wears one \
         spelling across the frame"
    );
    assert_eq!(
        tally.bill(),
        Some(["48.2k in", "3.1k out"].join(ledger::GAP)),
        "and the bill's two figures are parted by the same gap"
    );
}

#[test]
fn the_mark_a_cut_row_wears_is_named_apart_from_the_one_a_running_call_wears() {
    let named = |glyph: char| {
        marks()
            .into_iter()
            .find(|mark| mark.glyph() == glyph)
            .unwrap_or_else(|| panic!("the marks table names {glyph}: {:?}", marks()))
    };

    let cut = named(CUT);
    assert_eq!(cut.ink(), Ink::Dim, "a cut is the frame's ruling ink");
    assert!(
        cut.says().contains("cut") && !cut.says().contains("running"),
        "the words for the mark a cut row wears say what a cut is, and never a call still \
         writing: {}",
        cut.says()
    );

    let pending = named(PENDING);
    assert_eq!(pending.ink(), Ink::Dim, "a running call is dim as it was");
    assert!(
        pending.says().contains("running") && !pending.says().contains("cut"),
        "the mark a running call wears says a call is running and nothing of a cut: {}",
        pending.says()
    );
    assert_ne!(
        cut.glyph(),
        pending.glyph(),
        "the two are drawn in different glyphs, so no row is read for the other"
    );

    assert_eq!(
        named(KEPT).says(),
        "rows a Fold keeps back, as ⋯3",
        "the count a fold keeps rows back in is named as it was"
    );
}

#[test]
fn the_mark_a_fences_tag_row_ends_in_is_named_as_a_fence_copied_whole() {
    let copy = marks()
        .into_iter()
        .find(|mark| mark.glyph() == markdown::COPY)
        .unwrap_or_else(|| panic!("the marks table names {}: {:?}", markdown::COPY, marks()));

    assert_eq!(
        copy.ink(),
        Ink::Dim,
        "the copy mark is the frame's ruling ink, drawn where the hairline the tag row already \
         carries ends"
    );
    assert_eq!(
        copy.says(),
        "a fence copied whole",
        "and it is named in the frame's own words, so the reader learns before dragging a \
         selection over forty rows that the fence can be taken in one"
    );
}
