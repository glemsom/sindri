use crate::graphics::CellSize;
use crate::ink::{Face, Faces, Ink, Look};
use crate::link::Links;
use crate::markdown;
use crate::palette::{Band, Palette};
use crate::pen;
use crate::picture::Surface;
use crate::rows::{Fence, Row};
use crate::size::Sizes;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

fn words(row: &Row) -> String {
    row.spans().iter().map(|(text, _)| text.as_str()).collect()
}

fn drawn(rows: &[Row]) -> Vec<String> {
    rows.iter().map(words).collect()
}

fn looks(row: &Row) -> Vec<Look> {
    row.spans().iter().map(|(_, look)| *look).collect()
}

fn said(rows: &[Row]) -> Vec<Vec<(String, Look)>> {
    rows.iter().map(|row| row.spans().to_vec()).collect()
}

fn wears(row: &Row, word: &str, look: Look) -> bool {
    row.spans()
        .iter()
        .any(|(said, worn)| said == word && *worn == look)
}

struct Kind {
    written: &'static str,
    named: &'static str,
    ink: Ink,
}

fn kinds() -> [Kind; 5] {
    [
        Kind {
            written: "NOTE",
            named: "Note",
            ink: Ink::Muted,
        },
        Kind {
            written: "TIP",
            named: "Tip",
            ink: Ink::Ok,
        },
        Kind {
            written: "IMPORTANT",
            named: "Important",
            ink: Ink::Accent,
        },
        Kind {
            written: "WARNING",
            named: "Warning",
            ink: Ink::Plain,
        },
        Kind {
            written: "CAUTION",
            named: "Caution",
            ink: Ink::Err,
        },
    ]
}

fn heading_marks(level: usize) -> String {
    pen::filled(u16::try_from(level).expect("a heading's level"), '#')
}

fn heading_block(level: usize) -> (Look, Option<String>) {
    let said = format!("{} L{level}", heading_marks(level));
    let word = format!("L{level}");
    let rows = markdown::rows(&said, 40);
    let row = rows
        .iter()
        .find(|row| words(row).contains(&word))
        .unwrap_or_else(|| panic!("the row an h{level} is said on: {}", drawn(&rows).join("|")));
    let looked: Vec<Look> = row
        .spans()
        .iter()
        .filter(|(said, _)| said == &word)
        .map(|(_, look)| *look)
        .collect();
    assert_eq!(
        looked.len(),
        1,
        "the heading's own words wear one look: {row:?}"
    );
    let rule = drawn(&rows)
        .into_iter()
        .find(|row| row.chars().all(|glyph| glyph == '═' || glyph == '─'));
    (looked[0], rule)
}

fn hairline(room: usize) -> String {
    pen::filled(pen::columns(room), '─')
}

fn block_rule(room: usize) -> String {
    format!("▏ {}", hairline(room))
}

fn opening_rule(room: usize) -> String {
    format!("▏ {}⧉", hairline(room.saturating_sub(1)))
}

fn ruled_tag(words: &str, room: usize) -> String {
    format!("▏ {words} {}⧉", hairline(room.saturating_sub(1)))
}

fn ruled_row(rows: &[Row]) -> &Row {
    rows.iter()
        .find(|row| words(row).contains('─'))
        .unwrap_or_else(|| panic!("the row a rule is drawn on: {}", drawn(rows).join("|")))
}

#[test]
fn no_level_of_a_heading_is_drawn_as_the_prose_around_it() {
    let prose = Look::plain(Ink::Plain);

    for level in 1..=6 {
        assert_ne!(
            heading_block(level).0,
            prose,
            "an h{level} is drawn as the prose around it, so its level says nothing"
        );
    }
}

#[test]
fn the_scale_of_headings_runs_from_bold_prose_to_dim_bold() {
    let blocks: Vec<(Look, Option<String>)> = (1..=6).map(heading_block).collect();
    let scale: Vec<Look> = blocks.iter().map(|(look, _)| *look).collect();

    for (at, pair) in blocks.windows(2).enumerate() {
        assert_ne!(
            pair[0],
            pair[1],
            "a level {} and the level under it are drawn the same way: {blocks:?}",
            at + 1
        );
    }
    assert_eq!(
        scale[2],
        Look::new(Ink::Muted, Face::Bold),
        "the third level is muted and bold: {scale:?}"
    );
    assert_eq!(
        scale[3],
        Look::plain(Ink::Muted),
        "the fourth is muted and no weight: {scale:?}"
    );
    for (at, look) in scale.iter().enumerate().skip(4) {
        assert_eq!(look.ink(), Ink::Dim, "an h{} is dim: {scale:?}", at + 1);
        assert!(
            look.faces().has(Face::Bold),
            "an h{} is dim and bold: {scale:?}",
            at + 1
        );
    }
    assert!(
        !scale[4].faces().has(Face::Italic) && scale[5].faces().has(Face::Italic),
        "the lowest level is the one worn slanted, so it and the level over it are not one \
         look: {scale:?}"
    );
}

#[test]
fn the_highest_heading_is_the_accent_worn_bold() {
    let (look, _) = heading_block(1);

    assert_eq!(
        look,
        Look::new(Ink::Accent, Face::Bold),
        "the words of an h1 wear the accent in bold, so the highest level is the one the eye \
         lands on"
    );
}

#[test]
fn an_h1_stands_under_one_blank_row_of_its_own() {
    let rows = markdown::rows("prose first\n\n# One", 40);

    assert_eq!(
        drawn(&rows),
        ["prose first", "", "One", "═══"],
        "the one blank row above an h1 is the block's, and the rule is the h1's own"
    );
}

#[test]
fn an_answer_that_opens_on_an_h1_opens_on_a_blank_row() {
    let rows = markdown::rows("# The fence rule", 40);
    assert_eq!(drawn(&rows)[..2], ["", "The fence rule"]);
    assert_eq!(rows[0].width(), 0, "the blank row says nothing at all");
}

#[test]
fn the_two_highest_levels_carry_a_rule_as_wide_as_their_own_words() {
    let h1 = drawn(&markdown::rows("# The fence rule", 40));
    assert_eq!(
        h1,
        ["", "The fence rule", "══════════════"],
        "the highest level is ruled under, as wide as the words above it"
    );

    let h2 = drawn(&markdown::rows("## A row is one line", 40));
    assert_eq!(
        h2,
        ["A row is one line", "─────────────────"],
        "the level under it carries a rule of its own, and one of a single glyph, so the two \
         are drawn apart"
    );

    for level in 3..=6 {
        let rows = drawn(&markdown::rows(
            &format!("{} low", heading_marks(level)),
            40,
        ));
        assert_eq!(
            rows,
            ["low"],
            "a level this low is told apart by its ink and carries no rule"
        );
    }
}

#[test]
fn a_rule_is_no_wider_than_the_room_the_heading_had() {
    let rows = markdown::rows("## a heading too wide for one row of this room", 20);

    for row in &rows {
        assert!(
            row.width() <= 20,
            "a row ran past the room it was laid out for: {row:?}"
        );
    }
    let rule = rows
        .iter()
        .find(|row| words(row).starts_with('─'))
        .expect("the rule under the heading");
    assert_eq!(
        rule.width(),
        19,
        "a wrapped heading is ruled by its widest row, which the room held: {rows:?}"
    );
}

#[test]
fn a_heading_in_a_quote_keeps_the_bar_and_carries_its_rule_behind_it() {
    let rows = markdown::rows("> ## a heading behind a bar", 40);

    assert_eq!(
        drawn(&rows),
        ["▏ a heading behind a bar", "▏ ──────────────────────",],
        "the rule is the heading's own width and stands behind the quote's bar"
    );
    for row in &rows {
        assert_eq!(
            row.spans().first(),
            Some(&(String::from("▏ "), Look::plain(Ink::Dim))),
            "every row of the quote opens with its bar: {row:?}"
        );
    }
}

#[test]
fn the_rule_under_the_two_highest_levels_is_the_accent_drawn_faint() {
    let faint = Look::new(Ink::Accent, Face::Faint);

    for level in 1..=2 {
        let rows = markdown::rows(&format!("{} L{level}", heading_marks(level)), 40);
        let rule = rows
            .iter()
            .find(|row| {
                !words(row).is_empty()
                    && words(row).chars().all(|glyph| glyph == '═' || glyph == '─')
            })
            .unwrap_or_else(|| panic!("the rule under an h{level}: {}", drawn(&rows).join("|")));
        assert_eq!(
            looks(rule),
            [faint],
            "the rule an h{level} carries is the accent drawn faint, which is the look the \
             accent edge already has: {rule:?}"
        );
    }
}

#[test]
fn a_heading_that_opens_an_item_hangs_its_rule_under_the_items_gutter() {
    let rows = markdown::rows("- ## an item's heading", 40);

    assert_eq!(
        drawn(&rows),
        ["• an item's heading", "  ─────────────────"],
        "the rule hangs under the words, past the bullet's own columns"
    );
}

#[test]
fn the_words_of_a_code_span_are_the_accent_and_never_a_reversed_face() {
    let rows = markdown::rows("run `make check` first", 80);

    assert_eq!(drawn(&rows), ["run make check first"]);
    assert!(
        wears(&rows[0], "make check", Look::plain(Ink::Accent)),
        "a run of inline code is the accent and wears no face, so it is told from the prose \
         around it by its ink alone: {:?}",
        rows[0].spans()
    );
}

fn way_in_prose() -> Look {
    Look::plain(Ink::Accent).underlined(Ink::Dim)
}

fn painted(rows: &[Row], links: &mut Links) -> Buffer {
    painted_over(rows, links, Style::default())
}

fn painted_in(rows: &[Row], links: &mut Links, cols: u16) -> Buffer {
    painted_width(rows, links, Style::default(), cols)
}

fn painted_over(rows: &[Row], links: &mut Links, ground: Style) -> Buffer {
    painted_width(rows, links, ground, 120)
}

fn painted_width(rows: &[Row], links: &mut Links, ground: Style, cols: u16) -> Buffer {
    let area = Rect::new(
        0,
        0,
        cols,
        u16::try_from(rows.len()).expect("a frame this short"),
    );
    let mut buffer = Buffer::empty(area);
    pen::claim(&mut buffer, area, ground);
    for (at, row) in rows.iter().enumerate() {
        let area = Rect::new(0, u16::try_from(at).expect("a frame this short"), cols, 1);
        row.paint(
            area,
            &mut buffer,
            &Palette::TRUECOLOR,
            links,
            &mut Sizes::none(),
        );
    }
    buffer
}

fn ways(rows: &[Row]) -> Links {
    let mut links = Links::none();
    painted(rows, &mut links);
    links
}

fn grounded(buffer: &Buffer, y: u16, left: u16, right: u16) -> Vec<Color> {
    (left..right).map(|x| buffer[(x, y)].bg).collect()
}

fn row_of(rows: &[Row], said: &str) -> u16 {
    u16::try_from(
        drawn(rows)
            .iter()
            .position(|row| row == said)
            .unwrap_or_else(|| panic!("the row {said:?} is drawn on: {:?}", drawn(rows))),
    )
    .expect("a frame this short")
}

#[test]
fn a_code_span_is_the_accent_ink_and_the_words_around_it_are_the_ground() {
    let rows = markdown::rows("run `make check` first", 40);
    let buffer = painted(&rows, &mut Links::none());

    let inked: Vec<Color> = (4..14).map(|x| buffer[(x, 0)].fg).collect();

    assert_eq!(drawn(&rows), ["run make check first"]);
    assert_eq!(
        inked,
        [Palette::TRUECOLOR.colour(Ink::Accent); 10],
        "the ten columns the chip was written over are the accent ink and wear no face: {:?}",
        drawn(&rows)
    );
    assert_eq!(
        grounded(&buffer, 0, 0, 20),
        [Color::Reset; 20],
        "and no cell of the row carries a ground, the chip's own ten included: {:?}",
        drawn(&rows)
    );
}

#[test]
fn a_link_is_drawn_as_its_words_marked_and_its_destination_travels_beside_the_row() {
    let rows = markdown::rows("see [the gate](https://example.test/gate) now", 40);

    assert_eq!(
        drawn(&rows),
        ["see the gate now"],
        "the link is the words it was written as, and the URL is not said beside them"
    );
    assert!(
        wears(&rows[0], "the gate", way_in_prose()),
        "the words are marked with the line a way wears, so the row reads as a way to \
         somewhere: {:?}",
        rows[0].spans()
    );

    let links = ways(&rows);
    assert_eq!(
        links.at(0, 4),
        Some("https://example.test/gate"),
        "the words' first cell opens the destination the words were written over"
    );
    assert_eq!(
        links.at(0, 11),
        Some("https://example.test/gate"),
        "and a cell the link's own space covers is the way's too"
    );
    assert_eq!(
        links.at(0, 12),
        None,
        "no cell past the words is a way there"
    );
    assert_eq!(
        links.at(0, 3),
        None,
        "nor the space before them: a way begins at its own words"
    );
}

#[test]
fn a_link_whose_words_wrap_is_one_destination_on_each_row() {
    let rows = markdown::rows(
        "see [a gate that is named over two rows](https://example.test/gate)",
        20,
    );

    assert_eq!(
        drawn(&rows),
        ["see a gate that is", "named over two rows"],
        "the words stand where they were written, and no URL follows them"
    );
    let ways = ways(&rows);
    assert_eq!(
        ways.at(0, 4),
        Some("https://example.test/gate"),
        "the row the first of the words was written on names the destination"
    );
    assert_eq!(
        ways.at(0, 17),
        Some("https://example.test/gate"),
        "and so does the cell its last word ends on"
    );
    assert_eq!(
        ways.at(0, 18),
        None,
        "and the way ends there, before the row does"
    );
    assert_eq!(
        ways.at(0, 3),
        None,
        "and the words before the link are no way there"
    );
    assert_eq!(
        ways.at(1, 0),
        Some("https://example.test/gate"),
        "the row the link was written on next carries the whole destination too, never half \
         of it"
    );
    assert_eq!(
        ways.at(1, 18),
        Some("https://example.test/gate"),
        "and its last cell is the way's own"
    );
    assert_eq!(
        ways.at(1, 19),
        None,
        "and the way ends where its last word does"
    );
}

#[test]
fn an_h1_that_is_a_way_is_the_accent_worn_bold_under_the_lines_ink() {
    let rows = markdown::rows("# [the gate](https://example.test/gate)", 40);
    let row = rows
        .iter()
        .find(|row| words(row).contains("gate"))
        .unwrap_or_else(|| panic!("the heading's own row: {}", drawn(&rows).join("|")));

    assert!(
        wears(
            row,
            "the gate",
            Look::new(Ink::Accent, Face::Bold).underlined(Ink::Dim)
        ),
        "a way's words take the accent and keep the weight the heading gave them, under the \
         line a way wears: {:?}",
        row.spans()
    );
}

#[test]
fn a_mark_inside_a_way_in_an_h1_adds_its_face_and_never_an_ink_of_its_own() {
    let rows = markdown::rows(
        "# [a **bold** and *slanted* word](https://example.test/gate)",
        60,
    );
    let row = rows
        .iter()
        .find(|row| words(row).contains("slanted"))
        .unwrap_or_else(|| panic!("the heading's own row: {}", drawn(&rows).join("|")));

    let bold = Faces::BOLD;
    let both = bold.and(Faces::ITALIC);
    let said = |faces| Look::new(Ink::Accent, faces).underlined(Ink::Dim);
    assert_eq!(
        row.spans(),
        [
            (String::from("a bold and"), said(bold)),
            (String::from(" slanted"), said(both)),
            (String::from(" word"), said(bold)),
        ],
        "every word of the way is the accent, wearing the weight the heading gave it and one \
         face more where a mark was written"
    );
}

#[test]
fn the_space_between_a_ways_words_wears_the_ways_own_look() {
    let rows = markdown::rows("see [**the** gate](https://example.test/gate) now", 60);

    assert_eq!(
        rows[0].spans()[2],
        (String::from(" gate"), way_in_prose()),
        "the space inside a way is drawn as the word beside it, so the reader's cells are one \
         run and never two: {:?}",
        rows[0].spans()
    );
}

#[test]
fn a_link_inside_a_quote_carries_its_destination_past_the_quotes_bar() {
    let rows = markdown::rows("> see [the gate](https://example.test/gate)", 40);

    assert_eq!(drawn(&rows), ["▏ see the gate"]);
    let links = ways(&rows);
    assert_eq!(
        links.at(0, 6),
        Some("https://example.test/gate"),
        "the way begins where the words it covers do, past the bar the quote is set behind"
    );
    assert_eq!(
        links.at(0, 5),
        None,
        "never on the bar the words were moved past"
    );
}

#[test]
fn a_link_a_table_holds_is_a_way_to_its_destination_as_its_words() {
    let rows = markdown::rows(
        "| a link |\n| --- |\n| [the gate](https://example.test/gate) |",
        60,
    );

    assert_eq!(
        drawn(&rows).get(2).map(String::as_str),
        Some("the gate"),
        "a cell is measured whole before a row of it is drawn, and it still says its words \
         alone: {rows:?}"
    );
    assert!(
        wears(&rows[2], "the gate", way_in_prose()),
        "and the words wear the line a way wears: {:?}",
        rows[2].spans()
    );
    let links = ways(&rows);
    assert_eq!(
        links.at(2, 0),
        Some("https://example.test/gate"),
        "the cell's first cell opens the destination the words were written over"
    );
    assert_eq!(links.at(2, 7), Some("https://example.test/gate"));
    assert_eq!(links.at(2, 8), None, "and the way ends with the words");
}

#[test]
fn a_link_a_table_in_a_quote_holds_carries_its_destination_past_the_bar() {
    let rows = markdown::rows(
        "> | a link |\n> | --- |\n> | [the gate](https://example.test/gate) |",
        60,
    );

    assert_eq!(
        drawn(&rows).get(2).map(String::as_str),
        Some("▏ the gate"),
        "the table keeps the quote's own gutter: {rows:?}"
    );
    assert_eq!(
        ways(&rows).at(2, 2),
        Some("https://example.test/gate"),
        "and the way the cell names is moved with its words, past the bar"
    );
    assert_eq!(
        ways(&rows).at(2, 1),
        None,
        "never onto the bar the words were moved past"
    );
}

#[test]
fn a_code_span_in_a_table_cell_is_the_accent_past_the_cell_before_it() {
    let rows = markdown::rows("| a | b |\n| --- | --- |\n| one | `a chip` |", 40);
    let buffer = painted(&rows, &mut Links::none());
    let at = row_of(&rows, "one │ a chip");

    assert_eq!(
        buffer[(6, at)].fg,
        Palette::TRUECOLOR.colour(Ink::Accent),
        "the cell's chip opens the column past the cell before it: {:?}",
        drawn(&rows)
    );
    for word in ["a", "chip"] {
        assert!(
            wears(&rows[usize::from(at)], word, Look::plain(Ink::Accent)),
            "and every word of it is the accent, {word} included: {:?}",
            rows[usize::from(at)].spans()
        );
    }
    assert_eq!(
        grounded(&buffer, at, 0, 16),
        [Color::Reset; 16],
        "and no cell of the row carries a ground, the chip's own six included: {:?}",
        drawn(&rows)
    );
    assert_eq!(
        grounded(&buffer, at - 1, 6, 12),
        [Color::Reset; 6],
        "the rule over the cell is drawn on no ground of the chip's"
    );
}

#[test]
fn a_code_span_wider_than_its_cell_wraps_at_its_own_space_and_no_row_carries_a_ground() {
    let rows = markdown::rows("| word |\n| --- |\n| `alpha beta gamma` |", 10);
    let buffer = painted(&rows, &mut Links::none());
    let at = row_of(&rows, "alpha beta");

    assert_eq!(
        drawn(&rows)[2..4],
        ["alpha beta", "gamma"],
        "a chip is wrapped at its own space, in the spacing it was written with"
    );
    for (y, word) in [(at, "alpha"), (at, "beta"), (at + 1, "gamma")] {
        assert!(
            wears(&rows[usize::from(y)], word, Look::plain(Ink::Accent)),
            "the chip's word {word} is the accent on the row it was written on: {:?}",
            rows[usize::from(y)].spans()
        );
    }
    assert_eq!(
        grounded(&buffer, at, 0, 10),
        [Color::Reset; 10],
        "the row of the chip it wrapped on carries no ground: {:?}",
        drawn(&rows)
    );
    assert_eq!(
        grounded(&buffer, at + 1, 0, 10),
        [Color::Reset; 10],
        "and neither does the row it finished on"
    );
}

#[test]
fn a_code_span_that_a_table_and_a_way_both_hold_keeps_the_ways_line_and_no_ground() {
    let rows = markdown::rows(
        "| word |\n| --- |\n| [`gate`](https://example.test/gate) |",
        40,
    );
    let mut links = Links::none();
    let buffer = painted(&rows, &mut links);
    let at = row_of(&rows, "gate");

    assert_eq!(
        Palette::TRUECOLOR.look_of(&buffer[(0, at)]),
        Some(Look::plain(Ink::Accent).underlined(Ink::Dim)),
        "a chip in a cell keeps the line a way wears: {:?}",
        drawn(&rows)
    );
    assert_eq!(
        grounded(&buffer, at, 0, 4),
        [Color::Reset; 4],
        "and no cell of it carries a ground, the way's own line aside: {:?}",
        drawn(&rows)
    );
    assert_eq!(
        links.at(at, 0),
        Some("https://example.test/gate"),
        "and the cell is still a way to the destination the words were written over"
    );
}

#[test]
fn a_code_span_in_a_heading_is_the_accent_and_the_headings_words_keep_their_weight() {
    for (said, weight) in [
        ("# a `chip` in an h1", Look::new(Ink::Accent, Face::Bold)),
        ("## a `chip` in an h2", Look::new(Ink::Plain, Face::Bold)),
    ] {
        let rows = markdown::rows(said, 40);
        let buffer = painted(&rows, &mut Links::none());
        let words = said.trim_start_matches('#').trim_start().replace('`', "");
        let at = row_of(&rows, &words);
        let row = &rows[usize::from(at)];

        assert_eq!(
            looks(row),
            [weight, Look::plain(Ink::Accent), weight],
            "the chip is the accent and wears no face while the heading keeps its weight: {:?}",
            row.spans()
        );
        assert_eq!(
            buffer[(2, at)].fg,
            Palette::TRUECOLOR.colour(Ink::Accent),
            "and it is painted as the accent ink: {words:?}"
        );
        let wide = pen::cells(&words);
        assert_eq!(
            grounded(&buffer, at, 0, wide),
            vec![Color::Reset; usize::from(wide)],
            "with no ground under the heading at all: {words:?}"
        );
    }
}

#[test]
fn a_code_span_inside_a_link_is_a_way_to_the_destination_in_its_own_look() {
    let rows = markdown::rows("read [the `gate` word](https://example.test/gate)", 60);

    assert_eq!(drawn(&rows), ["read the gate word"]);
    let mut links = Links::none();
    let buffer = painted(&rows, &mut links);
    assert_eq!(
        Palette::TRUECOLOR.look_of(&buffer[(9, 0)]),
        Some(Look::plain(Ink::Accent).underlined(Ink::Dim)),
        "a code span inside a way is the accent under the line a way wears: {}",
        words(&rows[0])
    );
    assert_eq!(
        grounded(&buffer, 0, 9, 13),
        [Color::Reset; 4],
        "the four columns the chip was written over carry no ground: {}",
        words(&rows[0])
    );
    assert_eq!(
        grounded(&buffer, 0, 13, 18),
        [Color::Reset; 5],
        "and neither do the rest of the way's words"
    );
    assert_eq!(
        links.at(0, 9),
        Some("https://example.test/gate"),
        "and it is a way to the destination the words were written over"
    );
    assert_eq!(links.at(0, 12), Some("https://example.test/gate"));
}

#[test]
fn a_link_a_table_holds_that_spells_its_own_destination_says_it_once() {
    let rows = markdown::rows(
        "| link |\n| --- |\n| [https://x.test/s](https://x.test/s) |",
        60,
    );

    assert!(
        drawn(&rows)
            .iter()
            .all(|row| row.matches("https://x.test/s").count() <= 1),
        "the destination is said once, as the words that spell it: {rows:?}"
    );
    assert_eq!(
        ways(&rows).at(2, 0),
        Some("https://x.test/s"),
        "and those words are the way there"
    );
}

#[test]
fn a_link_whose_words_spell_its_destination_says_it_once() {
    let rows = markdown::rows(
        "read [https://example.test/spec](https://example.test/spec)",
        60,
    );

    assert_eq!(
        drawn(&rows),
        ["read https://example.test/spec"],
        "a link written over its own URL says the destination once, as its words"
    );
    assert!(
        wears(&rows[0], "https://example.test/spec", way_in_prose()),
        "and the words are the way there: {:?}",
        rows[0].spans()
    );
    assert_eq!(
        ways(&rows).at(0, 5),
        Some("https://example.test/spec"),
        "so a reader opens the destination from the words that spell it"
    );
}

#[test]
fn inline_code_keeps_the_spacing_it_was_written_with() {
    let rows = markdown::rows("call `a  b` now", 40);
    assert_eq!(drawn(&rows), ["call a  b now"]);
    assert!(
        rows[0]
            .spans()
            .contains(&(String::from("a  b"), Look::plain(Ink::Accent))),
        "the code's two spaces are still two: {:?}",
        rows[0].spans()
    );
}

#[test]
fn a_strong_run_is_bold_and_an_emphasis_run_is_italic_in_prose_and_in_a_list() {
    let rows = markdown::rows(
        "a **strong** word and an *emphasised* one\n\n- a **strong** item\n- an *emphasised* one",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            "a strong word and an emphasised one",
            "• a strong item",
            "• an emphasised one"
        ],
        "the marks are drawn and not spoken"
    );
    assert!(
        wears(&rows[0], "strong", Look::new(Ink::Plain, Face::Bold)),
        "a strong word is the frame's own ink worn bold: {:?}",
        rows[0].spans()
    );
    assert!(
        wears(&rows[0], "emphasised", Look::new(Ink::Plain, Face::Italic)),
        "an emphasised one is the same ink worn italic: {:?}",
        rows[0].spans()
    );
    assert!(
        wears(&rows[1], "strong", Look::new(Ink::Plain, Face::Bold)),
        "a list's bullet is its own and its strong word is still bold: {:?}",
        rows[1].spans()
    );
    assert!(
        wears(&rows[2], "emphasised", Look::new(Ink::Plain, Face::Italic)),
        "and its emphasised word still italic: {:?}",
        rows[2].spans()
    );
}

#[test]
fn a_struck_run_wears_the_crossed_face_in_the_ink_its_block_gave_it() {
    let rows = markdown::rows("a ~~struck~~ word and a plain one", 40);

    assert_eq!(
        drawn(&rows),
        ["a struck word and a plain one"],
        "the tildes are drawn and not spoken"
    );
    assert_eq!(
        rows[0].spans(),
        [
            (String::from("a "), Look::plain(Ink::Plain)),
            (
                String::from("struck"),
                Look::new(Ink::Plain, Faces::CROSSED)
            ),
            (
                String::from(" word and a plain one"),
                Look::plain(Ink::Plain)
            ),
        ],
        "a struck word is the frame's own ink worn crossed, which is the only thing the mark \
         adds and no word beside it wears it"
    );
}

#[test]
fn a_struck_run_inside_a_heading_wears_the_headings_weight_and_its_ink() {
    let heading = [
        Look::new(Ink::Accent, Face::Bold),
        Look::new(Ink::Plain, Face::Bold),
        Look::new(Ink::Muted, Face::Bold),
        Look::plain(Ink::Muted),
        Look::new(Ink::Dim, Face::Bold),
        Look::new(Ink::Dim, Faces::BOLD.and(Faces::ITALIC)),
    ];

    for (at, look) in heading.into_iter().enumerate() {
        let rows = markdown::rows(&format!("{} a ~~struck~~ word", heading_marks(at + 1)), 40);
        let said = rows
            .iter()
            .flat_map(Row::spans)
            .find(|(text, _)| text.contains("struck"));
        assert_eq!(
            said.map(|(_, worn)| *worn),
            Some(look.wearing(Faces::CROSSED)),
            "the struck word on the level {} is {look:?} worn crossed, because the mark adds a \
             face and the ink stays the level's: {rows:?}",
            at + 1
        );
    }
}

#[test]
fn a_struck_run_inside_strong_and_inside_emphasis_wears_those_faces_and_the_crossing() {
    let rows = markdown::rows(
        "a **~~struck heavy~~** word and a *~~struck slanted~~* one",
        60,
    );
    let heavy = Faces::BOLD.and(Faces::CROSSED);
    let slanted = Faces::ITALIC.and(Faces::CROSSED);

    assert_eq!(
        drawn(&rows),
        ["a struck heavy word and a struck slanted one"],
        "the marks are drawn and not spoken, and the words they hold still read"
    );
    assert!(
        wears(&rows[0], "struck", Look::new(Ink::Plain, heavy))
            && wears(&rows[0], "heavy", Look::new(Ink::Plain, heavy)),
        "a struck word inside a strong run is bold and crossed at once: {:?}",
        rows[0].spans()
    );
    assert!(
        wears(&rows[0], "slanted", Look::new(Ink::Plain, slanted)),
        "and one inside an emphasis is italic and crossed at once: {:?}",
        rows[0].spans()
    );
}

#[test]
fn a_struck_run_keeps_the_bar_of_a_quote_the_gutter_of_an_item_and_the_line_of_a_way() {
    let struck = Look::new(Ink::Plain, Faces::CROSSED);
    let quoted = markdown::rows("> a ~~struck~~ word behind a bar", 40);

    for row in &quoted {
        assert_eq!(
            row.spans().first(),
            Some(&(String::from("▏ "), Look::plain(Ink::Dim))),
            "every row of the quote still opens with its bar: {row:?}"
        );
    }
    assert!(
        quoted.iter().any(|row| wears(row, "struck", struck)),
        "a struck word in a quote is the quote's own ink worn crossed: {quoted:?}"
    );

    let item = markdown::rows("- a ~~struck~~ item whose words wrap past one row", 24);
    assert_eq!(
        drawn(&item),
        ["• a struck item whose", "  words wrap past one", "  row"],
        "the item's words hang under its gutter, struck word and all"
    );
    assert!(
        wears(&item[0], "struck", struck),
        "a struck word in an item is the item's own ink worn crossed: {item:?}"
    );

    let way = markdown::rows("see [~~the gate~~](https://example.test/gate)", 60);
    assert_eq!(drawn(&way), ["see the gate"]);
    assert!(
        wears(
            &way[0],
            "the gate",
            Look::new(Ink::Accent, Faces::CROSSED).underlined(Ink::Dim)
        ),
        "a struck word in a way is the accent worn crossed, under the line a way wears: {:?}",
        way[0].spans()
    );
    assert_eq!(
        ways(&way).at(0, 4),
        Some("https://example.test/gate"),
        "and the destination still travels beside the row, where the words begin"
    );
}

#[test]
fn a_struck_mark_that_opens_and_never_closes_draws_its_words_and_crosses_nothing_after_it() {
    let rows = markdown::rows(
        "a ~~run that never closes and the words after it\n\nand the block under it",
        24,
    );

    assert!(
        drawn(&rows)
            .join(" ")
            .contains("~~run that never closes and the words after it"),
        "a mark no closing mark answers is drawn as the words it was written as: {rows:?}"
    );
    assert!(
        rows.iter()
            .flat_map(Row::spans)
            .all(|(_, look)| *look == Look::plain(Ink::Plain)),
        "and nothing is crossed, neither the words after the mark on its own row nor the block \
         under it: {rows:?}"
    );
}

#[test]
fn emphasis_inside_a_heading_wears_the_headings_weight_and_keeps_its_level() {
    let both = Faces::BOLD.and(Faces::ITALIC);
    let wanted = [
        Look::new(Ink::Accent, both),
        Look::new(Ink::Plain, both),
        Look::new(Ink::Muted, both),
        Look::new(Ink::Muted, Faces::ITALIC),
        Look::new(Ink::Dim, both),
        Look::new(Ink::Dim, both.and(Faces::ITALIC)),
    ];

    for (at, look) in wanted.into_iter().enumerate() {
        let rows = markdown::rows(&format!("{} an *q* word", heading_marks(at + 1)), 40);
        let said = rows
            .iter()
            .flat_map(Row::spans)
            .find(|(text, _)| text.contains('q'));
        assert_eq!(
            said.map(|(_, worn)| *worn),
            Some(look),
            "the emphasised word on the level {} is {look:?}, because the mark and the \
             heading's own weight compose and the ink stays the level's: {rows:?}",
            at + 1
        );
    }
}

#[test]
fn emphasis_inside_a_quote_keeps_the_quotes_ink_and_its_gutter() {
    let rows = markdown::rows("> an *emphasised* word behind a bar", 24);

    for row in &rows {
        assert_eq!(
            row.spans().first(),
            Some(&(String::from("▏ "), Look::plain(Ink::Dim))),
            "every row of the quote still opens with its bar: {row:?}"
        );
    }
    assert!(
        rows.iter()
            .any(|row| wears(row, "emphasised", Look::new(Ink::Plain, Face::Italic))),
        "an emphasised word in a quote is the quote's own ink worn italic: {rows:?}"
    );
}

#[test]
fn a_fences_string_literal_is_drawn_in_the_ok_ink() {
    let rows = markdown::rows("```rust\nlet s = \"x\";\n```", 40);

    assert!(
        wears(&rows[1], "\"x\"", Look::plain(Ink::Ok)),
        "a string in a fence is drawn in the ok ink, which is what tells a literal from the \
         words around it: {:?}",
        rows[1].spans()
    );
}

#[test]
fn a_fences_words_are_drawn_as_the_fence_drew_them_and_a_mark_inside_one_stays_a_glyph() {
    let rows = markdown::rows(
        "```\n**b** and *i* and ~~s~~ stay glyphs\n```\n\nand `a **b** c` in a span",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            opening_rule(38),
            String::from("▏ **b** and *i* and ~~s~~ stay glyphs"),
            block_rule(38),
            String::new(),
            String::from("and a **b** c in a span"),
        ],
        "the marks are glyphs of code and never weights of a word"
    );
    assert!(
        rows[1].spans()[1..]
            .iter()
            .all(|(_, look)| *look == Look::plain(Ink::Plain)),
        "not one word of a fence wears a face the fence did not give it: {:?}",
        rows[1].spans()
    );
    assert!(
        wears(&rows[4], "a **b** c", Look::plain(Ink::Accent)),
        "a span keeps the look code is read in, mark and all: {:?}",
        rows[4].spans()
    );
}

#[test]
fn an_emphasis_that_opens_and_never_closes_leaves_the_rows_after_it_unemphasised() {
    let rows = markdown::rows(
        "an **open mark that never closes and the words after it\n\nand the block under it",
        20,
    );

    assert!(
        words(&rows[0]).contains("**open"),
        "a mark no closing mark answers is a glyph and not a weight: {rows:?}"
    );
    assert!(
        rows.iter()
            .flat_map(Row::spans)
            .all(|(_, look)| *look == Look::plain(Ink::Plain)),
        "and every row after it is drawn plainly: {rows:?}"
    );
}

#[test]
fn a_bullet_marks_each_item_and_two_spaces_mark_each_depth() {
    let rows = markdown::rows("- one\n- two\n  - inner\n- three", 40);
    let mark = Look::plain(Ink::Muted);
    let word = Look::plain(Ink::Plain);

    assert_eq!(
        drawn(&rows),
        ["• one", "• two", "  • inner", "• three"],
        "one row per item, a nested item two columns inside the one it belongs to"
    );
    assert_eq!(
        said(&rows),
        [
            vec![(String::from("• "), mark), (String::from("one"), word)],
            vec![(String::from("• "), mark), (String::from("two"), word)],
            vec![
                (String::from("  "), word),
                (String::from("• "), mark),
                (String::from("inner"), word)
            ],
            vec![(String::from("• "), mark), (String::from("three"), word)],
        ],
        "a marker is drawn in the muted ink and the words beside it in the frame's own"
    );
}

#[test]
fn a_deeper_items_indentation_is_drawn_plain_under_a_muted_marker() {
    let rows = markdown::rows("- an outer item\n  - ## an inner heading", 40);
    let rule = rows
        .iter()
        .find(|row| words(row).contains('─'))
        .unwrap_or_else(|| panic!("the rule of the inner heading: {}", drawn(&rows).join("|")));

    assert!(
        wears(&rows[0], "• ", Look::plain(Ink::Muted)),
        "the marker of the item both are nested in is drawn in the muted ink: {:?}",
        rows[0]
    );
    assert_eq!(
        rule.spans()[0],
        (String::from("  "), Look::plain(Ink::Plain)),
        "the columns a deeper item is indented by are the frame's own ink, so an indent is never \
         spent on the marker's muted ink: {rule:?}"
    );
}

#[test]
fn an_ordinal_lists_number_is_drawn_in_the_muted_ink_a_bullet_is_at_every_depth() {
    let rows = markdown::rows("3. three\n   1. four", 40);
    let mark = Look::plain(Ink::Muted);
    let word = Look::plain(Ink::Plain);

    assert_eq!(
        drawn(&rows),
        ["3. three", "   1. four"],
        "one row per item, each opening on the number the list gives it, a deeper one three \
         columns inside the one it belongs to"
    );
    assert_eq!(
        said(&rows),
        [
            vec![(String::from("3. "), mark), (String::from("three"), word)],
            vec![
                (String::from("   "), word),
                (String::from("1. "), mark),
                (String::from("four"), word)
            ],
        ],
        "a number is drawn in the muted ink the bullet is, at the depth its item sits at, and \
         its words in the frame's own"
    );
}

#[test]
fn an_ordered_list_numbers_its_items_and_hangs_its_wrapped_rows_under_them() {
    let rows = markdown::rows("3. three\n4. four\n5. a fifth item long enough to wrap", 20);
    assert_eq!(
        drawn(&rows),
        [
            "3. three",
            "4. four",
            "5. a fifth item long",
            "   enough to wrap"
        ],
        "the number the list starts at is the first number drawn"
    );
}

#[test]
fn a_task_draws_an_unchecked_box_in_dim_and_a_checked_tick_in_ok() {
    let rows = markdown::rows("- [ ] open\n- [x] done", 40);
    let word = Look::plain(Ink::Plain);

    assert_eq!(drawn(&rows), ["☐ open", "✓ done"], "one row per task");
    assert_eq!(
        said(&rows),
        [
            vec![
                (String::from("☐ "), Look::plain(Ink::Dim)),
                (String::from("open"), word)
            ],
            vec![
                (String::from("✓ "), Look::plain(Ink::Ok)),
                (String::from("done"), word)
            ],
        ],
        "an unchecked task's box is dim, a checked one's tick is the ok ink, and the words \
         beside them the frame's own"
    );
}

#[test]
fn a_tasks_words_begin_where_a_bullets_do_and_its_wrapped_rows_hang_under_them() {
    let rows = markdown::rows(
        "- one two three four five six\n- [ ] one two three four five six",
        16,
    );
    assert_eq!(
        drawn(&rows),
        [
            "• one two three",
            "  four five six",
            "☐ one two three",
            "  four five six"
        ],
        "a task's mark takes the bullet's columns, so its words and its hung rows line up"
    );
}

#[test]
fn a_task_written_with_an_uppercase_x_draws_as_checked() {
    let rows = markdown::rows("- [X] done", 40);
    assert_eq!(drawn(&rows), ["✓ done"], "a capital X is a checked task");
    assert!(
        wears(&rows[0], "✓ ", Look::plain(Ink::Ok)),
        "and its tick is drawn in the ok ink: {:?}",
        rows[0]
    );
}

#[test]
fn tasks_mixed_with_ordinary_items_indent_as_they_do_and_keep_their_own_marks() {
    let rows = markdown::rows("- one\n- [ ] two\n  - three\n- [x] four", 40);
    let muted = Look::plain(Ink::Muted);
    let word = Look::plain(Ink::Plain);

    assert_eq!(
        drawn(&rows),
        ["• one", "☐ two", "  • three", "✓ four"],
        "an item is marked by what it is, and a deeper one two columns inside"
    );
    assert_eq!(
        said(&rows),
        [
            vec![(String::from("• "), muted), (String::from("one"), word)],
            vec![
                (String::from("☐ "), Look::plain(Ink::Dim)),
                (String::from("two"), word)
            ],
            vec![
                (String::from("  "), word),
                (String::from("• "), muted),
                (String::from("three"), word)
            ],
            vec![
                (String::from("✓ "), Look::plain(Ink::Ok)),
                (String::from("four"), word)
            ],
        ],
        "the indent under a task is plain, an ordinary item's marker is muted, and the task's \
         own box keeps its ink"
    );
}

#[test]
fn an_ordinal_list_numbers_a_task_and_hangs_its_words_under_the_number_and_the_box() {
    let rows = markdown::rows("1. one\n2. [ ] a task long enough to wrap\n3. three", 20);

    assert_eq!(
        drawn(&rows),
        [
            "1. one",
            "2. ☐ a task long",
            "     enough to wrap",
            "3. three"
        ],
        "the number stands where the list put it, the box beside it, and the words that wrap hang \
         under the words beside the box"
    );
}

#[test]
fn a_numbered_task_draws_its_number_in_the_ink_its_box_or_tick_keeps() {
    let rows = markdown::rows("1. one\n2. [ ] an open task\n3. [x] a done one", 40);
    let word = Look::plain(Ink::Plain);

    assert_eq!(
        drawn(&rows),
        ["1. one", "2. ☐ an open task", "3. ✓ a done one"],
        "one row per item, the box and the tick two columns past the number"
    );
    assert_eq!(
        said(&rows),
        [
            vec![
                (String::from("1. "), Look::plain(Ink::Muted)),
                (String::from("one"), word)
            ],
            vec![
                (String::from("2. ☐ "), Look::plain(Ink::Dim)),
                (String::from("an open task"), word)
            ],
            vec![
                (String::from("3. ✓ "), Look::plain(Ink::Ok)),
                (String::from("a done one"), word)
            ],
        ],
        "a task's mark is drawn in one ink, the dim of an open box and the ok of a done one, so \
         the number beside it takes that ink rather than the muted one its neighbours wear"
    );
}

#[test]
fn a_task_in_a_quote_keeps_the_bar_and_one_under_it_keeps_the_depth() {
    let rows = markdown::rows("> - [x] a task in a quote\n>   - [ ] one under it", 40);
    let bar = Look::plain(Ink::Dim);

    assert_eq!(
        drawn(&rows),
        ["▏ ✓ a task in a quote", "▏   ☐ one under it"],
        "a task keeps the bar of the quote it sits in, and the depth of any other item"
    );
    assert_eq!(
        looks(&rows[0])[0],
        bar,
        "the bar is dim, as every quote's is: {:?}",
        rows[0].spans()
    );
}

#[test]
fn no_row_says_the_brackets_a_task_is_written_with() {
    let text = "- [ ] open\n- [x] done\n* [X] a star\n1. [ ] numbered\n> - [x] quoted";
    let rows = markdown::rows(text, 40);
    for row in drawn(&rows) {
        assert!(
            !row.contains("[ ]") && !row.contains("[x]") && !row.contains("[X]"),
            "a task's brackets are never drawn: {row:?}"
        );
    }
    assert!(
        drawn(&rows).iter().any(|row| row.contains('☐')),
        "and the box stands where the brackets were: {:?}",
        drawn(&rows)
    );
}

#[test]
fn a_blockquote_sets_its_words_behind_a_dim_bar() {
    let rows = markdown::rows("> a fence still open is a code block, never prose", 24);
    assert_eq!(
        drawn(&rows),
        [
            "▏ a fence still open is",
            "▏ a code block, never",
            "▏ prose"
        ],
        "the quote wraps inside its bar"
    );
    for row in &rows {
        assert_eq!(
            row.spans().first(),
            Some(&(String::from("▏ "), Look::plain(Ink::Dim))),
            "every row of a quote opens with the bar, in dim ink: {row:?}"
        );
    }
}

#[test]
fn a_code_block_is_guttered_by_its_language_and_highlighted() {
    let rows = markdown::rows("```rust\nfn main() {\n    let x = 1;\n}\n```", 40);
    assert_eq!(
        drawn(&rows),
        [
            ruled_tag("rust", 33),
            String::from("▏ fn main() {"),
            String::from("▏ │   let x = 1;"),
            String::from("▏ }"),
            block_rule(38),
        ],
        "the tag stands on the row the block opens on, the code keeps its own spaces, and the \
         first of them is the frame's guide"
    );
    for row in &rows {
        assert_eq!(
            row.spans().first(),
            Some(&(String::from("▏ "), Look::plain(Ink::Dim))),
            "every row of the block is set behind the bar: {row:?}"
        );
    }
    assert!(
        rows[2]
            .spans()
            .iter()
            .any(|(text, look)| text == "let" && *look == Look::new(Ink::Accent, Face::Bold)),
        "a keyword is the ink the eye lands on, worn bold: {:?}",
        rows[2].spans()
    );
    assert!(
        rows[2]
            .spans()
            .iter()
            .any(|(text, look)| text == "1" && *look == Look::plain(Ink::Muted)),
        "a number is a constant, and constants are read in muted ink: {:?}",
        rows[2].spans()
    );
}

#[test]
fn a_fences_comment_is_drawn_dim_and_italic() {
    let rows = markdown::rows("```rust\nlet x = 1; // the code's own words\n```", 40);
    assert!(
        rows[1].spans().iter().any(
            |(text, look)| text.starts_with("//") && *look == Look::new(Ink::Dim, Face::Italic)
        ),
        "a comment is the quiet ink of a fact, drawn italic: {:?}",
        rows[1].spans()
    );
}

#[test]
fn a_fences_keyword_and_its_declaration_wear_the_accent_bold() {
    let rows = markdown::rows("```rust\nstruct Fence {\n    words: u32,\n}\n```", 40);

    for (at, word) in [(1, "struct"), (2, "u32")] {
        assert!(
            wears(&rows[at], word, Look::new(Ink::Accent, Face::Bold)),
            "a declaration is the ink the eye lands on, worn bold: {word} in {:?}",
            rows[at].spans()
        );
    }
}

#[test]
fn a_fences_function_name_is_plain_worn_bold() {
    let rows = markdown::rows("```rust\nfn open() {\n}\n```", 40);

    assert!(
        wears(
            &rows[1],
            "open",
            Look::plain(Ink::Plain).wearing(Faces::BOLD)
        ),
        "a name is read by its weight alone, in the ink the words around it keep: {:?}",
        rows[1].spans()
    );
}

#[test]
fn a_fences_type_name_is_drawn_in_the_err_ink() {
    let rows = markdown::rows("```rust\nlet v: Vec<u8> = Vec::new();\n```", 40);

    assert!(
        wears(&rows[1], "Vec", Look::plain(Ink::Err)),
        "a type is the frame's own err ink, and no ink was named for it: {:?}",
        rows[1].spans()
    );
}

#[test]
fn a_fences_attribute_is_drawn_in_the_mark_ink() {
    let rows = markdown::rows("```rust\n#[derive(Debug)]\nstruct Fence;\n```", 40);

    assert!(
        wears(&rows[1], "derive", Look::plain(Ink::Mark)),
        "an attribute is drawn in the frame's own mark: {:?}",
        rows[1].spans()
    );
}

#[test]
fn a_fences_seven_kinds_each_wear_a_look_no_other_kind_wears() {
    let rows = markdown::rows(
        "```rust\n#[derive(Debug)]\nstruct Fence {\n    tag: &'static str,\n}\
         \n\n// the words it was written with\nfn open() -> Fence {\n    \
         Fence { tag: \"rust\", words: 2 }\n}\n```",
        60,
    );
    let look = |word: &str| {
        rows.iter()
            .flat_map(|row| row.spans())
            .find(|(text, _)| text == word)
            .map(|(_, look)| *look)
            .unwrap_or_else(|| panic!("{word} is a word of the fence"))
    };

    let earned = [
        (
            "// the words it was written with",
            Look::new(Ink::Dim, Face::Italic),
        ),
        ("fn", Look::new(Ink::Accent, Face::Bold)),
        ("open", Look::plain(Ink::Plain).wearing(Faces::BOLD)),
        ("Fence", Look::plain(Ink::Err)),
        ("derive", Look::plain(Ink::Mark)),
        ("2", Look::plain(Ink::Muted)),
        ("\"rust\"", Look::plain(Ink::Ok)),
    ];
    for (at, (word, worn)) in earned.iter().enumerate() {
        assert_eq!(
            look(word),
            *worn,
            "a kind of word is drawn in the look it earned: {word}"
        );
        assert!(
            !earned[..at].iter().any(|(_, beside)| beside == worn),
            "and no two kinds of word are told apart the same way: {earned:?}"
        );
    }
}

#[test]
fn a_line_indented_four_columns_carries_one_dim_guide_in_its_first_leading_column() {
    let rows = markdown::rows("```rust\nfn open() {\n    let x = 1;\n}\n```", 40);

    assert_eq!(
        rows[2].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (String::from("│"), Look::plain(Ink::Dim)),
            (String::from("   "), Look::plain(Ink::Plain)),
            (String::from("let"), Look::new(Ink::Accent, Face::Bold)),
            (String::from(" x = "), Look::plain(Ink::Plain)),
            (String::from("1"), Look::plain(Ink::Muted)),
            (String::from(";"), Look::plain(Ink::Plain)),
        ],
        "the guide stands in the first of the four leading columns and the words keep their own"
    );
}

#[test]
fn a_line_indented_eight_columns_carries_two_dim_guides_in_its_first_and_fifth_columns() {
    let rows = markdown::rows("```rust\nfn open() {\n        let x = 1;\n}\n```", 40);

    assert_eq!(
        rows[2].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (String::from("│"), Look::plain(Ink::Dim)),
            (String::from("   "), Look::plain(Ink::Plain)),
            (String::from("│"), Look::plain(Ink::Dim)),
            (String::from("   "), Look::plain(Ink::Plain)),
            (String::from("let"), Look::new(Ink::Accent, Face::Bold)),
            (String::from(" x = "), Look::plain(Ink::Plain)),
            (String::from("1"), Look::plain(Ink::Muted)),
            (String::from(";"), Look::plain(Ink::Plain)),
        ],
        "a guide stands in every fourth leading column, so eight columns carry two, each three \
         spaces ahead of the next"
    );
}

#[test]
fn a_line_indented_two_columns_carries_one_dim_guide_in_its_first_column() {
    let rows = markdown::rows("```\n  two\n```", 40);

    assert_eq!(
        rows[1].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (String::from("│"), Look::plain(Ink::Dim)),
            (String::from(" two"), Look::plain(Ink::Plain)),
        ],
        "a first column is a fourth column, so two spaces carry the guide and the words keep the \
         space after it"
    );
}

#[test]
fn a_copy_of_a_fence_holds_its_source_and_no_guide_at_every_indentation() {
    let written = [
        "fn open() {",
        "let zero = 0;",
        " one = 1;",
        "  two = 2;",
        "    four = 4;",
        "        eight = 8;",
        "\tlet tab = '\\t';",
        "}",
    ];
    let rows = markdown::rows(&format!("```rust\n{}\n```", written.join("\n")), 60);

    let copied: Vec<&str> = rows.iter().filter_map(Row::source).collect();
    assert_eq!(
        copied, written,
        "what a copy of the fence reads is the lines as the model wrote them, at every \
         indentation and one row per line"
    );
}

#[test]
fn a_line_with_no_leading_space_carries_no_guide_and_neither_does_one_indented_a_single_column() {
    let rows = markdown::rows("```\nzero\n one\n```", 40);

    assert_eq!(
        drawn(&rows),
        [
            opening_rule(38),
            String::from("▏ zero"),
            String::from("▏  one"),
            block_rule(38),
        ],
        "neither a line flush left nor one indented a single column reaches a fourth: the guide \
         takes a column of its own and leaves the words theirs"
    );
}

#[test]
fn a_tab_counts_as_one_column_so_two_tabs_carry_one_dim_guide_in_the_first() {
    let rows = markdown::rows("```rust\nfn open() {\n\t\tlet x = 1;\n}\n```", 40);

    assert_eq!(
        drawn(&rows),
        [
            ruled_tag("rust", 33),
            String::from("▏ fn open() {"),
            String::from("▏ │\tlet x = 1;"),
            String::from("▏ }"),
            block_rule(38),
        ],
        "a tab is one column of indentation, so two of them carry one guide and the second tab \
         keeps its own column"
    );
}

#[test]
fn a_guide_inside_a_quote_stands_behind_the_quotes_bar() {
    let rows = markdown::rows("> ```rust\n> fn open() {\n>     let x = 1;\n> }\n> ```", 40);

    assert_eq!(
        drawn(&rows),
        [
            format!("▏ ▏ rust {}⧉", hairline(30)),
            String::from("▏ ▏ fn open() {"),
            String::from("▏ ▏ │   let x = 1;"),
            String::from("▏ ▏ }"),
            format!("▏ ▏ {}", hairline(36)),
        ],
        "the guide of a quoted fence stands inside the quote's own bar"
    );
}

#[test]
fn a_guide_inside_an_item_stands_past_the_items_gutter() {
    let rows = markdown::rows("- ```rust\n  fn open() {\n      let x = 1;\n  }\n  ```", 40);

    assert_eq!(
        drawn(&rows),
        [
            format!("▏ • rust {}⧉", hairline(30)),
            String::from("▏   fn open() {"),
            String::from("▏   │   let x = 1;"),
            String::from("▏   }"),
            format!("▏   {}", hairline(36)),
        ],
        "the guide of an item's fence stands past the item's gutter"
    );
}

#[test]
fn a_fence_that_interrupts_an_items_words_opens_on_the_row_under_them() {
    let rows = markdown::rows("- here is the line\n  ```rust\n  let x = 1;\n  ```", 40);

    assert_eq!(
        drawn(&rows),
        [
            String::from("• here is the line"),
            String::new(),
            format!("▏   rust {}⧉", hairline(30)),
            String::from("▏   let x = 1;"),
            format!("▏   {}", hairline(36)),
        ],
        "the item keeps its words and the fence opens and closes under them"
    );
}

#[test]
fn no_row_of_an_item_holding_a_fence_carries_a_bar_before_its_bullet() {
    let rows = markdown::rows("- here is the line\n  ```rust\n  let x = 1;\n  ```", 40);
    let picture = drawn(&rows);

    assert!(
        !picture.iter().any(|row| row.contains("▏ •")),
        "the fence's bar never stands before the item's bullet: {picture:?}"
    );
    assert!(
        picture[2..].iter().all(|row| row.starts_with("▏ ")),
        "and the fence's own rows keep their bar: {picture:?}"
    );
}

#[test]
fn a_heading_that_interrupts_an_items_words_begins_on_a_row_of_its_own() {
    let rows = markdown::rows("- here is the line\n  ## head", 40);

    assert_eq!(
        drawn(&rows),
        ["• here is the line", "", "  head", "  ────"],
        "the item keeps its words and the heading begins under them"
    );
}

#[test]
fn a_table_that_interrupts_an_items_words_begins_on_a_row_of_its_own() {
    let rows = markdown::rows(
        "- here is the line\n  | a | b |\n  | - | - |\n  | 1 | 2 |",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            "• here is the line",
            "",
            "  a │ b",
            "  ──┼──",
            "  1 │ 2",
            "  ──┴──"
        ],
        "the item keeps its words and the table begins under them"
    );
}

#[test]
fn a_quote_that_interrupts_an_items_words_begins_on_a_row_of_its_own() {
    let rows = markdown::rows("- here is the line\n  > quoted", 40);

    assert_eq!(
        drawn(&rows),
        ["• here is the line", "", "▏   quoted"],
        "the item keeps its words and the quote begins under them"
    );
}

#[test]
fn a_rule_that_interrupts_an_items_words_begins_on_a_row_of_its_own() {
    let rows = markdown::rows("- here is the line\n  ***", 40);

    assert_eq!(
        drawn(&rows),
        [
            "• here is the line",
            "",
            "  ──────────────────────────────────────"
        ],
        "the item keeps its words and the rule is drawn under them"
    );
}

#[test]
fn a_fence_of_no_language_carries_the_frames_own_guide_over_plain_words() {
    let rows = markdown::rows("```\nfn open() {\n    let x = 1;\n}\n```", 40);

    assert_eq!(
        drawn(&rows),
        [
            opening_rule(38),
            String::from("▏ fn open() {"),
            String::from("▏ │   let x = 1;"),
            String::from("▏ }"),
            block_rule(38),
        ],
        "a fence the language says nothing about is still guided by the frame"
    );
    assert!(
        rows[2].spans()[3..]
            .iter()
            .all(|(_, look)| *look == Look::plain(Ink::Plain)),
        "and not one word of it is highlighted: {:?}",
        rows[2].spans()
    );
}

#[test]
fn a_language_no_syntax_definition_names_wears_the_dim_ink_and_its_file_beside_it_the_same() {
    let rows = markdown::rows(
        "```frobnicate one/file.frob\nlet x = 1; # not rust\n```",
        60,
    );
    assert_eq!(
        rows[0].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (String::from("frobnicate"), Look::plain(Ink::Dim)),
            (String::from(" "), Look::plain(Ink::Plain)),
            (String::from("one/file.frob"), Look::plain(Ink::Dim)),
            (String::from(" "), Look::plain(Ink::Plain)),
            (format!("{}⧉", hairline(32)), Look::plain(Ink::Dim)),
        ],
        "a language nothing in this build parses claims no accent: the tag wears the frame's dim \
         ink, and the file beside it the same, because the two are one row's words: {:?}",
        rows[0].spans()
    );
    assert_eq!(
        drawn(&rows),
        [
            ruled_tag("frobnicate one/file.frob", 33),
            String::from("▏ let x = 1; # not rust"),
            block_rule(58),
        ],
        "an unknown language is a tag, its lines, and the rules around them, and the ink it wears \
         claims no row of its own"
    );
    assert!(
        rows[1].spans()[1..]
            .iter()
            .all(|(_, look)| *look == Look::plain(Ink::Plain)),
        "not one word of it is highlighted, the bar aside: {:?}",
        rows[1].spans()
    );
}

#[test]
fn a_fence_nothing_parses_differs_from_a_parsed_one_in_its_tags_ink_alone() {
    let told = markdown::rows("```rust\nlet x = 1;\n```", 40);
    let untold = markdown::rows("```frobnicate\nlet x = 1;\n```", 40);

    assert_eq!(
        drawn(&untold)[1..],
        drawn(&told)[1..],
        "the rows under a tag are the words the model wrote and the rules around them, whatever \
         ink the tag above them wears"
    );
    assert_ne!(
        looks(&untold[0]),
        looks(&told[0]),
        "and the tag row is the only row that reads differently: {:?} against {:?}",
        untold[0].spans(),
        told[0].spans()
    );
}

#[test]
fn a_diffs_tag_wears_the_accent_a_parsed_language_wears() {
    let rows = markdown::rows("```diff\n-gone\n+here\n```", 40);

    assert_eq!(
        rows[0].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (String::from("diff"), Look::new(Ink::Accent, Face::Faint)),
            (String::from(" "), Look::plain(Ink::Plain)),
            (format!("{}⧉", hairline(32)), Look::plain(Ink::Dim)),
        ],
        "a diff is told apart by the ink it gives its own rows, so its tag claims the accent the \
         tag of a parsed language claims: {:?}",
        rows[0].spans()
    );
}

#[test]
fn a_diffs_removed_row_is_drawn_err_and_its_added_row_ok() {
    let rows = markdown::rows("```diff\n-gone\n+here\n```", 40);

    assert_eq!(
        rows[1].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (String::from("-gone"), Look::plain(Ink::Err)),
        ],
        "a removed row is the err ink over the whole line, its marker in the column it was written in"
    );
    assert_eq!(
        rows[2].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (String::from("+here"), Look::plain(Ink::Ok)),
        ],
        "and an added row is the ok ink over the whole line, so a diff still reads as a diff"
    );
}

#[test]
fn a_diff_row_wider_than_the_band_is_one_row_and_wholly_added() {
    let rows = markdown::rows(
        "```diff\n+a row long enough that a narrow band cannot hold it\n```",
        24,
    );

    assert_eq!(
        rows.len(),
        3,
        "the band never cuts a fence's line into rows of its own: {rows:?}"
    );
    assert_eq!(
        rows[1].spans()[0],
        (String::from("▏ "), Look::plain(Ink::Dim)),
        "the bar stands before the line: {:?}",
        rows[1].spans()
    );
    assert!(
        rows[1].spans()[1..]
            .iter()
            .all(|(_, look)| *look == Look::plain(Ink::Ok)),
        "the whole line is added, so the tint carries over every glyph of it and is never left on \
         the first: {:?}",
        rows[1].spans()
    );
}

#[test]
fn a_diffs_context_row_keeps_the_looks_the_fence_itself_gave_it() {
    let rows = markdown::rows("```diff\n  fn open() {\n```", 40);

    assert_eq!(
        rows[1].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (String::from("│"), Look::plain(Ink::Dim)),
            (String::from(" fn open() {"), Look::plain(Ink::Plain)),
        ],
        "a context row is a row of the file both sides share, so it keeps the guide of its depth \
         and the ink the parse gave its words"
    );
}

#[test]
fn a_fence_of_another_language_is_never_tinted_by_what_its_rows_begin_with() {
    let rows = markdown::rows("```rust\n- let x = 1;\n```", 40);

    assert!(
        !rows[1]
            .spans()
            .iter()
            .any(|(_, look)| *look == Look::plain(Ink::Err)),
        "only a diff is read a row at a time, so a line of rust that opens with a marker is no \
         removal: {:?}",
        rows[1].spans()
    );
    assert!(
        wears(&rows[1], "let", Look::new(Ink::Accent, Face::Bold)),
        "and its words keep the inks the parse gave them: {:?}",
        rows[1].spans()
    );
}

#[test]
fn a_diff_inside_a_quote_keeps_the_quotes_bar_and_its_tint() {
    let rows = markdown::rows("> ```diff\n> -gone\n> +here\n> ```", 40);

    assert_eq!(
        drawn(&rows),
        [
            format!("▏ ▏ diff {}⧉", hairline(30)),
            String::from("▏ ▏ -gone"),
            String::from("▏ ▏ +here"),
            format!("▏ ▏ {}", hairline(36)),
        ],
        "a quoted diff keeps the quote's bar down every row of it"
    );
    for (at, line, ink) in [(1, "-gone", Ink::Err), (2, "+here", Ink::Ok)] {
        assert_eq!(
            rows[at].spans(),
            [
                (String::from("▏ "), Look::plain(Ink::Dim)),
                (String::from("▏ "), Look::plain(Ink::Dim)),
                (String::from(line), Look::plain(ink)),
            ],
            "the tint is the source row's alone, so the quote's bar keeps the ink the quote gave it"
        );
    }
}

#[test]
fn a_diff_inside_an_item_keeps_the_items_gutter_and_its_tint() {
    let rows = markdown::rows("- ```diff\n  -gone\n  +here\n  ```", 40);

    assert_eq!(
        drawn(&rows),
        [
            format!("▏ • diff {}⧉", hairline(30)),
            String::from("▏   -gone"),
            String::from("▏   +here"),
            format!("▏   {}", hairline(36)),
        ],
        "a diff in an item hangs under the item's gutter"
    );
    for (at, line, ink) in [(1, "-gone", Ink::Err), (2, "+here", Ink::Ok)] {
        assert_eq!(
            rows[at].spans(),
            [
                (String::from("▏ "), Look::plain(Ink::Dim)),
                (String::from("  "), Look::plain(Ink::Plain)),
                (String::from(line), Look::plain(ink)),
            ],
            "the tint is the source row's alone, so the gutter keeps the ink the item gave it"
        );
    }
}

#[test]
fn a_diffs_hunk_header_is_drawn_dim() {
    let rows = markdown::rows("```diff\n@@ -1,3 +1,3 @@ fn open()\n```", 40);

    assert_eq!(
        rows[1].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (
                String::from("@@ -1,3 +1,3 @@ fn open()"),
                Look::plain(Ink::Dim)
            ),
        ],
        "a hunk header says where the reader is in the file, so it recedes behind the rows it heads"
    );
}

#[test]
fn a_diffs_file_headers_are_muted_so_neither_reads_as_an_addition_or_a_removal() {
    let rows = markdown::rows("```diff\n--- a/x.rs\n+++ b/x.rs\n```", 40);

    for (at, line) in [(1, "--- a/x.rs"), (2, "+++ b/x.rs")] {
        assert_eq!(
            rows[at].spans(),
            [
                (String::from("▏ "), Look::plain(Ink::Dim)),
                (String::from(line), Look::plain(Ink::Muted)),
            ],
            "a file header names the file both sides of a diff are of, so it is drawn muted rather \
             than as the removal and the addition its marker would read as"
        );
    }
}

#[test]
fn a_diffs_row_whose_own_words_open_with_a_marker_is_still_the_change_its_marker_names() {
    let rows = markdown::rows("```diff\n---banner\n+++banner\n```", 40);

    assert_eq!(
        rows[1].spans().last(),
        Some(&(String::from("---banner"), Look::plain(Ink::Err))),
        "a file header is a marker and the space and name after it, so a removed line that itself \
         opens with its own markers is still a removal: {:?}",
        rows[1].spans()
    );
    assert_eq!(
        rows[2].spans().last(),
        Some(&(String::from("+++banner"), Look::plain(Ink::Ok))),
        "and an added line that opens with one is still an addition: {:?}",
        rows[2].spans()
    );
}

#[test]
fn a_fences_tag_is_the_accent_drawn_faint_behind_a_dim_bar() {
    let rows = markdown::rows("```rust\nfn main() {}\n```", 40);

    assert_eq!(
        rows[0].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (String::from("rust"), Look::new(Ink::Accent, Face::Faint)),
            (String::from(" "), Look::plain(Ink::Plain)),
            (format!("{}⧉", hairline(32)), Look::plain(Ink::Dim)),
        ],
        "the bar a fence stands behind is the dim ink of a fact, the tag over its code is the \
         accent drawn faint, and the rule that follows it is the frame's: {:?}",
        rows[0].spans()
    );
}

#[test]
fn a_fence_naming_a_file_draws_the_name_faint_beside_its_language() {
    let rows = markdown::rows("```rust   crates/sindri/src/rows.rs\nfn main() {}\n```", 80);

    assert_eq!(
        rows[0].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (
                String::from("rust"),
                Look::plain(Ink::Accent).wearing(Faces::FAINT)
            ),
            (String::from(" "), Look::plain(Ink::Plain)),
            (
                String::from("crates/sindri/src/rows.rs"),
                Look::plain(Ink::Accent).wearing(Faces::FAINT)
            ),
            (String::from(" "), Look::plain(Ink::Plain)),
            (format!("{}⧉", hairline(46)), Look::plain(Ink::Dim)),
        ],
        "the language stands on the tag row as it always did, one space of the band's own ink \
         and then the file the fence names in the same faint accent, the rule after them both: \
         {:?}",
        rows[0].spans()
    );
    assert_eq!(
        drawn(&rows),
        [
            ruled_tag("rust crates/sindri/src/rows.rs", 47),
            String::from("▏ fn main() {}"),
            block_rule(78),
        ],
        "and the name claims no row of its own"
    );
}

#[test]
fn a_fence_naming_no_file_rules_the_rest_of_its_tag_row() {
    let rows = markdown::rows("```rust\nfn main() {}\n```", 40);

    assert_eq!(
        rows[0].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (
                String::from("rust"),
                Look::plain(Ink::Accent).wearing(Faces::FAINT)
            ),
            (String::from(" "), Look::plain(Ink::Plain)),
            (format!("{}⧉", hairline(32)), Look::plain(Ink::Dim)),
        ],
        "a fence that names no file is one word of info string and then the rule, with no name \
         between them: {:?}",
        rows[0].spans()
    );
    assert_eq!(
        drawn(&rows),
        [
            ruled_tag("rust", 33),
            String::from("▏ fn main() {}"),
            block_rule(38)
        ],
        "and the name claims no row of its own"
    );
}

#[test]
fn a_tagged_fence_opens_on_its_tag_and_a_hairline_out_to_the_bands_edge() {
    let rows = markdown::rows("```rust\nfn main() {}\n```", 40);

    assert_eq!(
        rows[0].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (
                String::from("rust"),
                Look::plain(Ink::Accent).wearing(Faces::FAINT)
            ),
            (String::from(" "), Look::plain(Ink::Plain)),
            (format!("{}⧉", hairline(32)), Look::plain(Ink::Dim)),
        ],
        "the tag of a fence is followed by one space of the band's own ink and a hairline in the \
         frame's ruling ink: {:?}",
        rows[0].spans()
    );
    assert_eq!(
        rows[0].width(),
        40,
        "and the rule reaches the band's edge and no further: {:?}",
        drawn(&rows)
    );
}

#[test]
fn a_fences_tag_row_ends_in_the_copy_mark_the_hairline_holds_room_for() {
    let rows = markdown::rows("```rust\nfn main() {}\n```", 40);

    assert_eq!(
        rows[0].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (
                String::from("rust"),
                Look::plain(Ink::Accent).wearing(Faces::FAINT)
            ),
            (String::from(" "), Look::plain(Ink::Plain)),
            (format!("{}⧉", hairline(32)), Look::plain(Ink::Dim)),
        ],
        "the rule a tag is followed by ends in the frame's dim copy mark, taking the last cell of \
         the room the rule was drawn to: the reader learns a fence can be copied whole before \
         dragging a selection over forty rows: {:?}",
        rows[0].spans()
    );
    assert_eq!(
        rows[0].width(),
        40,
        "and the mark stands inside the band's edge, claiming no column past the rule: {:?}",
        drawn(&rows)
    );
}

#[test]
fn a_file_name_that_fills_the_room_leaves_the_copy_mark_no_cell_to_stand_in() {
    let file = "crates/sindri/src/provider/transport/hauling/the/whole/of/it.rs";
    let rows = markdown::rows(&format!("```rust {file}\nfn main() {{}}\n```"), 40);

    assert_eq!(
        rows[0].width(),
        40,
        "the name fills the room the rule and the mark would have taken: {:?}",
        drawn(&rows)
    );
    assert!(
        !drawn(&rows)[0].contains('⧉') && !drawn(&rows)[0].contains('─'),
        "so the mark the rule ends in is the one thing that gives way to the name, and never the \
         other way about: {:?}",
        drawn(&rows)
    );
}

#[test]
fn an_untagged_fence_opens_on_a_rule_that_names_nothing_and_ends_in_the_copy_mark() {
    let rows = markdown::rows("```\nfn main() {}\n```", 40);

    assert_eq!(
        rows[0].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (format!("{}⧉", hairline(37)), Look::plain(Ink::Dim)),
        ],
        "a fence with nothing to name opens on the bar and a rule no tag stands before, and the \
         rule ends in the copy mark a tagged fence's rule ends in: {:?}",
        rows[0].spans()
    );
    assert_eq!(
        rows[0].width(),
        40,
        "and the mark takes the last cell of the band's edge: {:?}",
        drawn(&rows)
    );
}

#[test]
fn a_code_block_written_indented_opens_on_a_rule_that_names_nothing_and_ends_in_the_copy_mark() {
    let rows = markdown::rows("    fn main() {}", 40);

    assert_eq!(
        rows[0].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (format!("{}⧉", hairline(37)), Look::plain(Ink::Dim)),
        ],
        "a block written indented opens on the rule a fence does, ending in the same copy mark: \
         {:?}",
        rows[0].spans()
    );
}

#[test]
fn every_code_block_closes_on_a_row_of_its_bar_and_the_same_hairline() {
    for text in [
        "```rust\nfn main() {}\n```",
        "```\nfn main() {}\n```",
        "    fn main() {}",
    ] {
        let rows = markdown::rows(text, 40);
        let drawn = drawn(&rows);

        assert_eq!(
            drawn.last().map(String::as_str),
            Some(format!("▏ {}", hairline(38)).as_str()),
            "{text:?} closes on its bar and the rule, so the prose under it is prose: {drawn:?}"
        );
    }
}

#[test]
fn an_untagged_fence_that_opens_an_item_opens_on_the_row_its_mark_stands_on() {
    let rows = markdown::rows("- ```\n  code\n  ```", 30);

    assert_eq!(
        drawn(&rows),
        [
            format!("▏ • {}⧉", hairline(25)),
            String::from("▏   code"),
            format!("▏   {}", hairline(26)),
        ],
        "the block opens on the row the item's bullet is drawn on, and its rule ends in the copy \
         mark past the gutter the words of the item were given"
    );
}

#[test]
fn a_fence_that_interrupts_an_items_words_rules_both_ends_past_the_items_gutter() {
    let rows = markdown::rows("- here is the line\n  ```\n  let x = 1;\n  ```", 40);

    assert_eq!(
        drawn(&rows),
        [
            String::from("• here is the line"),
            String::new(),
            format!("▏   {}⧉", hairline(35)),
            String::from("▏   let x = 1;"),
            format!("▏   {}", hairline(36)),
        ],
        "an untagged fence under an item's words is ruled at both ends like any other block, its \
         rules standing past the item's gutter and never over the bullet"
    );
}

#[test]
fn the_picture_a_mermaid_fence_draws_lands_on_the_row_its_tag_was_drawn_on() {
    let drawing = Surface::of(None, CellSize::NOMINAL, true, false);
    let rows = markdown::rows_on("```mermaid\nflowchart TD\n  A-->B\n```", 60, &drawing);

    assert!(
        rows[0].picture().is_some(),
        "the diagram is drawn over the row the block opened on: {:?}",
        drawn(&rows)
    );
    assert!(
        drawn(&rows)[0].starts_with("▏ mermaid "),
        "and that row is the one the tag was drawn on: {:?}",
        drawn(&rows)[0]
    );
    assert_eq!(
        drawn(&rows).last().map(String::as_str),
        Some(format!("▏ {}", hairline(58)).as_str()),
        "the block is still ruled shut under the room the picture takes: {:?}",
        drawn(&rows)
    );
}

#[test]
fn a_mermaid_fence_long_enough_to_fold_that_draws_a_picture_is_drawn_whole() {
    let drawing = Surface::of(None, CellSize::NOMINAL, true, false);
    let chart = format!(
        "```mermaid\nflowchart TD\n{}\n```",
        (b'A'..=b'M')
            .zip(b'B'..=b'N')
            .map(|(from, to)| format!("  {}-->{}", char::from(from), char::from(to)))
            .collect::<Vec<String>>()
            .join("\n")
    );
    let rows = markdown::rows_on(&chart, 60, &drawing);
    let said = drawn(&rows);

    assert!(
        said[0].starts_with("▏ mermaid "),
        "the block still opens on the row its tag was drawn on: {said:?}"
    );
    assert!(
        rows[0].picture().is_some(),
        "and the picture a fence of thirteen rows draws lands there: {said:?}"
    );
    assert!(
        !said.iter().any(|row| row.contains('⋯')),
        "a fence whose picture drew is never folded, so no row of it counts rows kept back: \
         {said:?}"
    );
    assert!(
        said.iter().any(|row| row.ends_with("L-->M")),
        "and every line of it is drawn, the last one under the picture: {said:?}"
    );
    assert_eq!(
        said.last().map(String::as_str),
        Some(format!("▏ {}", hairline(58)).as_str()),
        "the block is ruled shut under the rows the picture takes: {said:?}"
    );
}

#[test]
fn a_mermaid_fence_that_draws_keeps_the_accent_its_tag_wears_today() {
    let drawing = Surface::of(None, CellSize::NOMINAL, true, false);
    let rows = markdown::rows_on("```mermaid\nflowchart TD\n  A-->B\n```", 60, &drawing);

    assert!(
        wears(&rows[0], "mermaid", Look::new(Ink::Accent, Face::Faint)),
        "a diagram is told apart by the renderer that draws it, so its tag keeps the accent it \
         wears today: {:?}",
        rows[0].spans()
    );
}

#[test]
fn the_closing_row_carries_no_fence_id_and_no_source() {
    let rows = markdown::rows("```rust\nlet one = 1;\n```", 40);
    let close = rows.last().expect("a fence closes on a row");

    assert_eq!(
        (close.fence(), close.fence_id(), close.source()),
        (None, None, None),
        "the closing row is no line of the fence, so it is never walked, copied or counted: {:?}",
        drawn(&rows)
    );
}

#[test]
fn a_tagged_fence_pays_one_row_for_its_rule_and_an_untagged_or_indented_block_two() {
    let body = "let one = 1;\nlet two = 2;";
    let indented: Vec<String> = body.lines().map(|line| format!("    {line}")).collect();
    let tagged = markdown::rows(&format!("```rust\n{body}\n```"), 40);
    let untagged = markdown::rows(&format!("```\n{body}\n```"), 40);
    let indented = markdown::rows(&indented.join("\n"), 40);

    for rows in [&tagged, &untagged, &indented] {
        assert_eq!(
            rows.len(),
            4,
            "two lines of code are drawn as two rows of words and the rules the block is closed \
             and opened by: the tag row of a tagged fence carries its opening rule: {:?}",
            drawn(rows)
        );
    }
    assert_eq!(
        tagged.iter().filter(|row| row.fence().is_none()).count(),
        2,
        "the tag row and the closing rule are no line of the fence: {:?}",
        drawn(&tagged)
    );
}

fn code_of(lines: usize) -> Vec<String> {
    (1..=lines)
        .map(|at| format!("let line_{at} = {at};"))
        .collect()
}

fn fence_of(lines: usize) -> String {
    format!("```rust\n{}\n```", code_of(lines).join("\n"))
}

fn indented_of(lines: usize) -> String {
    code_of(lines)
        .iter()
        .map(|line| format!("    {line}"))
        .collect::<Vec<String>>()
        .join("\n")
}

fn counted_back(rows: &[Row]) -> Option<&Row> {
    rows.iter().find(|row| words(row).contains("kept back"))
}

#[test]
fn a_fence_of_more_than_twelve_rows_is_drawn_as_its_head_the_count_and_its_tail() {
    let code = code_of(20);
    for (written, opening) in [
        (fence_of(20), ruled_tag("rust", 33)),
        (indented_of(20), opening_rule(38)),
    ] {
        let rows = drawn(&markdown::rows(&written, 40));
        let mut expected = vec![opening];
        expected.extend(code[..8].iter().map(|line| format!("▏ {line}")));
        expected.push(String::from("▏ ⋯ 9 rows kept back"));
        expected.extend(code[17..].iter().map(|line| format!("▏ {line}")));
        expected.push(block_rule(38));

        assert_eq!(
            rows, expected,
            "{written:?} is twenty rows, drawn as its first eight, one row counting the nine it \
             keeps back, and its last three"
        );
    }
}

#[test]
fn a_fence_of_twelve_rows_is_drawn_whole_and_no_row_of_it_is_counted_back() {
    let code = code_of(12);
    let rows = markdown::rows(&fence_of(12), 40);
    let drawn = drawn(&rows);

    assert_eq!(
        drawn,
        [
            vec![ruled_tag("rust", 33)],
            code.iter().map(|line| format!("▏ {line}")).collect(),
            vec![block_rule(38)],
        ]
        .concat(),
        "twelve rows are twelve, each of them drawn as the line it was written as"
    );
    assert_eq!(
        counted_back(&rows),
        None,
        "and a fence of twelve rows counts nothing back: {drawn:?}"
    );
}

#[test]
fn the_row_counting_a_fences_rows_kept_back_stands_behind_the_fences_bar_and_gutter() {
    let code = code_of(13);
    let quoted = code.join("\n> ");
    let itemed = code.join("\n  ");
    for (block, gutter) in [
        (format!("> ```rust\n> {quoted}\n> ```"), "▏ ▏ "),
        (format!("- ```rust\n  {itemed}\n  ```"), "▏   "),
    ] {
        let rows = markdown::rows(&block, 40);
        let marker = counted_back(&rows).expect("thirteen rows are counted back");
        let line = rows
            .iter()
            .find(|row| row.source() == Some("let line_1 = 1;"))
            .expect("the fence's first line");

        assert_eq!(
            words(marker),
            format!("{gutter}⋯ 2 rows kept back"),
            "the count stands behind the bar and the gutter the fence's own rows are drawn \
             behind: {:?}",
            drawn(&rows)
        );
        assert_eq!(
            marker.fence().map(Fence::gutter),
            line.fence().map(Fence::gutter),
            "and it stands in the gutter the lines of its fence stand in: {:?}",
            drawn(&rows)
        );
        assert!(
            wears(marker, "⋯", Look::plain(Ink::Dim))
                && wears(marker, "2 rows kept back", Look::plain(Ink::Dim)),
            "the count and the glyph that opens it wear the dim ink a fold is counted in: {:?}",
            marker.spans()
        );
    }
}

#[test]
fn a_copy_of_a_folded_fence_is_the_whole_fence_line_for_line_and_holds_no_marker_row() {
    let code = code_of(20);
    let rows = markdown::rows(&fence_of(20), 40);
    let fence = rows
        .iter()
        .find_map(|row| row.fence())
        .expect("a fence of twenty rows is a fence")
        .id();
    let copied: Vec<&str> = rows
        .iter()
        .filter(|row| row.line_of(fence))
        .filter_map(Row::source)
        .collect();

    assert_eq!(
        copied.join("\n"),
        code.join("\n"),
        "a copy reads the fence it was written with, line for line, at the indentation it was \
         written at"
    );
    assert!(
        !copied.iter().any(|line| line.contains("kept back")),
        "and the row that hides twenty rows from a reader's eyes is no line of what they paste: \
         {copied:?}"
    );

    let marker = counted_back(&rows).expect("twenty rows are counted back");
    assert_eq!(
        marker.fence().map(Fence::id),
        Some(fence),
        "the row counting the rows kept back carries the fence it stands in, which is how a copy \
         finds it: {:?}",
        marker.spans()
    );
    assert_eq!(
        marker.source(),
        Some(code[8..17].join("\n").as_str()),
        "and the source of every row it hides, which is what a copy reads off it: {:?}",
        marker.source()
    );
}

#[test]
fn a_fence_still_arriving_is_drawn_whole_and_folded_only_once_its_closing_line_has_arrived() {
    let code = code_of(20);
    for (arriving, closing) in [
        (
            format!("```rust\n{}", code.join("\n")),
            String::from("\n```"),
        ),
        (
            format!("> ```rust\n> {}", code.join("\n> ")),
            String::from("\n> ```"),
        ),
    ] {
        let open = markdown::rows_in(
            &arriving,
            40,
            "",
            &Surface::none(),
            markdown::Wholeness::Arriving,
            &[],
        );

        assert_eq!(
            counted_back(&open),
            None,
            "a fence still arriving is never folded, so no row of it counts what is kept back: {:?}",
            drawn(&open)
        );
        assert_eq!(
            open.iter().filter(|row| row.fence().is_some()).count(),
            20,
            "and every row it has landed is drawn: {:?}",
            drawn(&open)
        );

        let landed = markdown::rows_in(
            &format!("{arriving}{closing}"),
            40,
            "",
            &Surface::none(),
            markdown::Wholeness::Arriving,
            &[],
        );
        assert!(
            counted_back(&landed).is_some_and(|row| words(row).ends_with("⋯ 9 rows kept back")),
            "the same answer is folded once the fence's closing line has arrived: {:?}",
            drawn(&landed)
        );
    }
}

fn opened(text: &str, cols: u16, open: &[usize]) -> Vec<Row> {
    markdown::rows_in(
        text,
        cols,
        "",
        &Surface::none(),
        markdown::Wholeness::Whole,
        open,
    )
}

#[test]
fn a_fence_the_reader_opened_is_drawn_whole_where_its_head_and_its_count_stood() {
    let code = code_of(20);
    let rows = opened(&fence_of(20), 40, &[0]);
    let mut expected = vec![ruled_tag("rust", 33)];
    expected.extend(code.iter().map(|line| format!("▏ {line}")));
    expected.push(block_rule(38));

    assert_eq!(
        drawn(&rows),
        expected,
        "a fence of twenty rows the reader opened is drawn as all twenty, the count of what it \
         kept back and no row of it hidden"
    );
    assert_eq!(
        counted_back(&rows),
        None,
        "and nothing of it is counted back any more: {:?}",
        drawn(&rows)
    );
}

#[test]
fn opening_one_fence_leaves_the_fence_beside_it_folded() {
    let text = format!(
        "{}\n\nbetween the two fences\n\n{}",
        fence_of(20),
        fence_of(13)
    );
    let rows = opened(&text, 40, &[1]);
    let drawn_as = |fence: usize| rows.iter().filter(|row| row.line_of(fence)).count();

    assert_eq!(
        counted_back(&rows).map(words),
        Some(String::from("▏ ⋯ 9 rows kept back")),
        "the fence the reader left closed keeps its head, its count and its tail: {:?}",
        drawn(&rows)
    );
    assert_eq!(
        (drawn_as(0), drawn_as(1)),
        (12, 13),
        "and the fence the reader opened is drawn as every row it holds, the fence beside it \
         still folded: {:?}",
        drawn(&rows)
    );
}

#[test]
fn a_fence_never_folded_is_drawn_as_it_was_when_it_is_told_that_it_is_open() {
    let short = fence_of(2);
    assert_eq!(
        opened(&short, 40, &[0]),
        markdown::rows(&short, 40),
        "a fence of two rows is never folded, so telling the renderer the reader opened it draws \
         no row of it differently"
    );
}

#[test]
fn a_folded_fence_is_ruled_above_and_below_as_an_unfolded_fence_is() {
    let folded = markdown::rows(&fence_of(20), 40);
    let whole = markdown::rows(&fence_of(2), 40);

    assert_eq!(
        (drawn(&folded).first(), drawn(&whole).first()),
        (Some(&ruled_tag("rust", 33)), Some(&ruled_tag("rust", 33))),
        "a folded fence opens on the tag row an unfolded one opens on: {:?}",
        drawn(&folded)
    );
    assert_eq!(
        (drawn(&folded).last(), drawn(&whole).last()),
        (Some(&block_rule(38)), Some(&block_rule(38))),
        "and closes on the rule it closes on, the rows kept back standing between them: {:?}",
        drawn(&folded)
    );
}

#[test]
fn a_fence_naming_a_file_forty_columns_cannot_hold_is_cut_at_the_bands_edge() {
    let file = "crates/sindri/src/provider/transport/hauling/the/whole/of/it.rs";
    let rows = markdown::rows(&format!("```rust {file}\nfn main() {{}}\n```"), 40);
    let mut links = Links::none();
    let buffer = painted_in(&rows, &mut links, 40);

    assert_eq!(
        rows.len(),
        3,
        "the name claims no row of its own, however little of it the band holds: {:?}",
        drawn(&rows)
    );
    assert_eq!(
        rows[0].width(),
        40,
        "and the tag row is filled to the band's edge and no further: {:?}",
        drawn(&rows)
    );
    assert!(
        file.starts_with(drawn(&rows)[0].trim_start_matches("▏ rust ").trim_end()),
        "the head of the name the band holds is drawn whole and its tail dropped, with no room \
         left for a rule after it: {:?}",
        drawn(&rows)[0]
    );
    assert!(
        !buffer[(39, 1)].symbol().eq("…"),
        "a cut name says nothing of a line the reader walks: nothing of it is a fence line"
    );
    let drawn: String = (0..40).map(|x| buffer[(x, 0)].symbol()).collect();
    assert!(
        file.contains(drawn.trim_end().trim_start_matches("▏ rust ")),
        "every cell of the band is a glyph of the name and none of it is spent on a mark of what \
         was dropped: {drawn:?}"
    );
}

#[test]
fn a_named_fence_is_still_highlighted_by_its_language() {
    let rows = markdown::rows("```rust crates/sindri/src/rows.rs\nlet a = 1;\n```", 80);

    assert!(
        wears(&rows[1], "let", Look::new(Ink::Accent, Face::Bold)),
        "the language the info string opens with is the one the fence is parsed as, so a keyword \
         is still the accent worn bold: {:?}",
        rows[1].spans()
    );
}

#[test]
fn a_fence_still_open_at_the_end_of_the_text_is_a_code_block() {
    let rows = markdown::rows("the rule is one boolean:\n```rust\nfn main() {", 40);
    assert_eq!(
        drawn(&rows),
        [
            String::from("the rule is one boolean:"),
            String::new(),
            ruled_tag("rust", 33),
            String::from("▏ fn main() {"),
            block_rule(38),
        ],
        "the fence and what follows it are drawn as code, under one blank row"
    );
    assert_eq!(
        rows[3].spans()[0],
        (String::from("▏ "), Look::plain(Ink::Dim)),
        "and a fence still open is guttered like a fence that closed"
    );
}

#[test]
fn a_fence_line_wider_than_the_band_is_one_row_and_no_word_of_it_is_broken() {
    let rows = markdown::rows(
        "```diff\n+a row long enough that a narrow band cannot hold it\n```",
        24,
    );

    assert_eq!(
        drawn(&rows),
        [
            ruled_tag("diff", 17),
            String::from("▏ +a row long enough that a narrow band cannot hold it"),
            block_rule(22),
        ],
        "a fence keeps the shape it was written in, so its line is one row whether or not the band \
         is wide enough for it"
    );
    assert!(
        rows[1].width() > 24,
        "and that row carries the whole line past the band's edge: {} columns",
        rows[1].width()
    );
}

#[test]
fn a_fence_line_is_tagged_with_the_fence_it_belongs_to_and_no_prose_is() {
    let rows = markdown::rows(
        "```rust\nlet one = 1;\n```\n\nbetween the two fences\n\n```rust\nlet two = 2;\n```",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            ruled_tag("rust", 33),
            String::from("▏ let one = 1;"),
            block_rule(38),
            String::new(),
            String::from("between the two fences"),
            String::new(),
            ruled_tag("rust", 33),
            String::from("▏ let two = 2;"),
            block_rule(38),
        ],
        "two fences and the prose between them"
    );
    let tagged: Vec<Option<usize>> = rows.iter().map(|row| row.fence().map(Fence::id)).collect();
    assert_eq!(
        tagged,
        [None, Some(0), None, None, None, None, None, Some(1), None],
        "each line carries the block it is a line of, and the tag row, the rules and the prose \
         carry none: neither a tag nor a rule is a line of the fence"
    );
}

#[test]
fn a_fence_line_wider_than_the_band_is_cut_at_its_edge_and_its_last_cell_says_more_stands() {
    let rows = markdown::rows(
        "```rust\nlet a_line_of_rust_wider_than_the_band_its_own_row_is_drawn_in = 1;\n```\n\n\
         ```rust\nlet short = 2;\n```",
        40,
    );
    let mut links = Links::none();
    let buffer = painted_in(&rows, &mut links, 40);

    assert!(
        buffer[(39, 1)].symbol() == "▸",
        "the last cell of the row the band cuts says more words stand past it: {:?}",
        buffer[(39, 1)].symbol()
    );
    assert_eq!(
        Ink::of(&buffer[(39, 1)], &Palette::TRUECOLOR),
        Some(Ink::Dim),
        "and the mark is the frame's ruling ink, so a cut is never read as a word of the code"
    );
    let drawn: String = (0..40).map(|x| buffer[(x, 1)].symbol()).collect();
    assert!(
        !drawn.contains("= 1;"),
        "no cell of the band past its edge holds a glyph of the line: {drawn:?}"
    );
    assert!(
        !buffer[(39, 4)].symbol().eq("▸"),
        "a fence line the band holds whole carries no mark of a cut: {:?}",
        buffer[(39, 4)].symbol()
    );
    assert!(
        !rows[1].spans().iter().any(|(text, _)| text.contains('▸')),
        "the cut is no cell of the row's spans, so a copy never takes it: {:?}",
        rows[1].spans()
    );
}

#[test]
fn a_cut_word_of_prose_wears_the_mark_a_cut_line_of_code_wears() {
    let prose = markdown::rows("> [!IMPORTANT]", 8);
    let code = markdown::rows(
        "```rust\nlet a_line_of_rust_wider_than_the_band_its_own_row_is_drawn_in = 1;\n```",
        40,
    );
    let mut links = Links::none();
    let buffer = painted_in(&code, &mut links, 40);

    let cut = buffer[(39, 1)].symbol().to_owned();
    assert_eq!(
        words(&prose[0]).chars().next_back().map(String::from),
        Some(cut.clone()),
        "a word of prose the band cuts ends on the mark a cut line of code wears: {:?} against \
         {:?}",
        drawn(&prose),
        buffer[(39, 1)].symbol()
    );
    assert!(
        !cut.eq("…"),
        "the mark is no character code spells, so a cut is never read as a word the model wrote"
    );
}

#[test]
fn a_mermaid_fence_that_draws_is_drawn_as_the_source_it_was_written_as() {
    let rows = markdown::rows("```mermaid\nflowchart TD\n  A-->B\n```", 200);
    assert_eq!(
        drawn(&rows),
        [
            ruled_tag("mermaid", 190),
            String::from("▏ flowchart TD"),
            String::from("▏ │ A-->B"),
            block_rule(198),
        ],
        "a diagram is drawn as its source, its two indented columns carrying one guide"
    );
}

#[test]
fn a_mermaid_fence_that_will_not_draw_shows_its_source_under_the_reason() {
    let rows = drawn(&markdown::rows("```mermaid\nnot a diagram\n```", 200));
    assert_eq!(
        rows[1], "▏ not a diagram",
        "the source is drawn as the block it was written as: {rows:?}"
    );
    assert_eq!(
        rows[2],
        block_rule(198),
        "the block is ruled shut under its source and the reason stands outside it: {rows:?}"
    );
    let reason = rows[3].to_lowercase();
    assert!(
        reason.contains("could not be drawn") && reason.contains("diagram header"),
        "the row under the source is the reason, in the renderer's own words: {rows:?}"
    );
}

#[test]
fn a_mermaid_fence_still_streaming_names_no_reason_because_nothing_was_asked() {
    let closed = drawn(&markdown::rows("```mermaid\nnot a diagram\n```", 200));
    let open = drawn(&markdown::rows("```mermaid\nnot a diagram", 200));

    assert!(
        closed.iter().any(|row| row.contains("could not be drawn")),
        "a closed fence that will not draw names its reason: {closed:?}"
    );
    assert!(
        !open.iter().any(|row| row.contains("could not be drawn")),
        "a fence still arriving is never a diagram, so no renderer was asked for one: {open:?}"
    );
    assert!(
        open.iter().any(|row| row.contains("not a diagram")),
        "and its source is drawn all the same, so the answer does not lose what was written: \
         {open:?}"
    );
}

#[test]
fn a_table_is_ruled_under_its_header_and_under_its_last_row_and_draws_no_sides() {
    let rows = markdown::rows(
        "| construct | rendering |\n| --- | --- |\n| heading | bold |\n| code | reversed |",
        40,
    );
    assert_eq!(
        drawn(&rows),
        [
            "construct │ rendering",
            "──────────┼──────────",
            "heading   │ bold",
            "code      │ reversed",
            "──────────┴──────────",
        ],
        "the columns are padded to one width, ruled under the header and closed under the last row"
    );
    for row in &rows {
        assert!(
            !words(row).starts_with('│') && !words(row).ends_with('│'),
            "a table draws no side: {row:?}"
        );
    }
}

#[test]
fn a_tables_header_row_is_drawn_as_a_header_and_its_bars_recede_to_the_dim_ink() {
    let rows = markdown::rows(
        "| construct | rendering |\n| --- | --- |\n| heading | bold |\n| code | reversed |",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            "construct │ rendering",
            "──────────┼──────────",
            "heading   │ bold",
            "code      │ reversed",
            "──────────┴──────────",
        ],
        "the header's words, the rule under them, the body under the rule, and the rule that \
         closes it"
    );

    let header = Look::new(Ink::Plain, Face::Bold);
    assert!(
        wears(&rows[0], "construct", header) && wears(&rows[0], "rendering", header),
        "a header cell is the frame's ink worn bold, so the eye lands on it: {:?}",
        rows[0].spans()
    );
    assert!(
        wears(&rows[2], "heading", Look::plain(Ink::Plain)),
        "and a body cell beside it is the prose around it: {:?}",
        rows[2].spans()
    );

    let dim = Look::plain(Ink::Dim);
    for row in &rows {
        let bars: Vec<&Look> = row
            .spans()
            .iter()
            .filter(|(said, _)| said.contains('│'))
            .map(|(_, look)| look)
            .collect();
        assert!(
            bars.is_empty() || bars.iter().all(|look| **look == dim),
            "the bars that join the columns recede to the dim ink, and the header's does too: \
             {row:?}"
        );
    }
    assert_eq!(
        looks(&rows[1]),
        [dim],
        "and so does the rule under the header: {:?}",
        rows[1]
    );
}

#[test]
fn a_table_wider_than_the_room_wraps_inside_its_cells_and_keeps_every_word() {
    let text = "| a heading is bold | a code block is guttered by its language | an unknown \
                language is plain |\n| --- | --- | --- |\n| one blank row above an h1 | the \
                table's rule sits under the header and never around it | a link prints its \
                url |\n";
    let rows = markdown::rows(text, 40);

    for row in &rows {
        assert!(
            row.width() <= 40,
            "a row ran past the room it was laid out for: {row:?}"
        );
    }
    assert!(
        rows.len() > 4,
        "a table this wide wraps rather than standing on one row per table row: {}",
        rows.len()
    );
    let flat = drawn(&rows).join(" ");
    for cell in [
        "guttered", "unknown", "language", "header", "never", "around", "prints", "url", "one",
        "blank", "row", "above",
    ] {
        assert!(flat.contains(cell), "the word {cell:?} was lost: {flat}");
    }
    let rules: Vec<String> = drawn(&rows)
        .into_iter()
        .filter(|row| row.contains('┼'))
        .collect();
    assert_eq!(rules.len(), 1usize, "one rule, under the header: {rules:?}");
    assert!(
        rules[0].chars().all(|glyph| glyph == '─' || glyph == '┼'),
        "the rule is the header's own row with its words spent as rules: {:?}",
        rules[0]
    );
}

#[test]
fn a_table_too_narrow_for_one_row_wraps_each_column_under_its_own_heading() {
    let rows = markdown::rows(
        "| a | b | c |\n| --- | --- | --- |\n| one | two | three |",
        8,
    );

    assert_eq!(
        drawn(&rows),
        [
            "a",
            "────────",
            "one",
            "",
            "b",
            "────────",
            "two",
            "",
            "c",
            "────────",
            "three",
        ],
        "a column keeps its own heading over its own cells when no row of the table fits"
    );

    let header = Look::new(Ink::Plain, Face::Bold);
    for at in [0, 4, 8] {
        assert_eq!(
            looks(&rows[at]),
            [header],
            "the heading over a column is still drawn as a header: {:?}",
            rows[at]
        );
        assert_eq!(
            looks(&rows[at + 1]),
            [Look::plain(Ink::Dim)],
            "under a dim rule"
        );
    }
}

#[test]
fn every_wrapped_row_of_a_right_aligned_column_ends_on_its_columns_edge() {
    let rows = markdown::rows(
        "| bond | words |\n| --- | ---: |\n| one | the words of a cell that wraps |",
        24,
    );

    assert_eq!(
        drawn(&rows),
        [
            "bond │             words",
            "─────┼──────────────────",
            "one  │    the words of a",
            "     │   cell that wraps",
            "─────┴──────────────────",
        ],
        "each row a wrapped cell is drawn on takes the pad of its own words"
    );
}

#[test]
fn a_chip_in_an_aligned_cell_is_placed_where_the_words_of_its_cell_go() {
    let rows = markdown::rows(
        "| bond | command |\n| --- | ---: |\n| one | `go` |\n| two | `make check` |",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            "bond │    command",
            "─────┼───────────",
            "one  │         go",
            "two  │ make check",
            "─────┴───────────",
        ],
        "a chip takes the pad its cell takes, drawn before it as the words of the cell are"
    );
    assert!(
        wears(&rows[2], "go", Look::plain(Ink::Accent))
            && wears(&rows[3], "make", Look::plain(Ink::Accent)),
        "and every word of it stays the accent it was written as: {:?}",
        rows[2].spans()
    );
    for (text, look) in rows[2].spans() {
        assert!(
            !text.trim().is_empty() || *look == Look::plain(Ink::Plain),
            "the pad an aligned cell takes is the frame's ink and never the chip's: {text:?}"
        );
    }
}

#[test]
fn a_cell_wider_than_the_frame_wraps_in_the_room_it_has_and_keeps_its_alignment() {
    let rows = markdown::rows(
        "| one two three four five |\n| ---: |\n| six seven eight nine ten |",
        12,
    );

    assert_eq!(
        drawn(&rows),
        [
            "     one two",
            "  three four",
            "        five",
            "────────────",
            "   six seven",
            "  eight nine",
            "         ten",
            "────────────",
        ],
        "a cell past the whole frame wraps to it and every row of it ends on that edge"
    );
}

#[test]
fn a_cell_wider_than_the_room_a_column_has_wraps_aligned_under_its_own_heading() {
    let rows = markdown::rows("| ab cd | ef gh |\n| ---: | :---: |\n| ij kl | mn op |", 4);

    assert_eq!(
        drawn(&rows),
        [
            "  ab",
            "  cd",
            "────",
            "  ij",
            "  kl",
            "",
            " ef",
            " gh",
            "────",
            " mn",
            " op",
        ],
        "no row of the table fits, so each column is drawn under its heading in its alignment"
    );
}

#[test]
fn a_centred_columns_words_sit_in_the_middle_of_its_column() {
    let rows = markdown::rows(
        "| n | when |\n| :---: | --- |\n| abcde | one |\n| abcd | two |\n| abcdefg | three |",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            "   n    │ when",
            "────────┼──────",
            " abcde  │ one",
            " abcd   │ two",
            "abcdefg │ three",
            "────────┴──────",
        ],
        "a centred column takes half its spare cells each side, and the odd one after"
    );
}

#[test]
fn a_left_aligned_column_is_drawn_as_a_column_that_names_no_alignment() {
    let written = drawn(&markdown::rows(
        "| when | count |\n| --- | :--- |\n| one | 1 |",
        40,
    ));
    let today = drawn(&markdown::rows(
        "| when | count |\n| --- | --- |\n| one | 1 |",
        40,
    ));

    assert_eq!(
        written,
        ["when │ count", "─────┼──────", "one  │ 1", "─────┴──────"],
        "a left aligned column keeps its words first and every spare cell after them"
    );
    assert_eq!(
        written, today,
        "a column written left is drawn as a column that names nothing"
    );
}

#[test]
fn a_right_aligned_columns_words_end_on_its_columns_last_cell() {
    let rows = markdown::rows(
        "| when | n |\n| --- | ---: |\n| one | 1 |\n| two | 22 |",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            "when │  n",
            "─────┼───",
            "one  │  1",
            "two  │ 22",
            "─────┴───"
        ],
        "a right aligned column is drawn hard against its own last cell, its header too"
    );
}

#[test]
fn a_right_aligned_column_a_bar_follows_still_ends_on_its_own_last_cell() {
    let rows = markdown::rows(
        "| n | when |\n| ---: | --- |\n| 1 | one |\n| 22 | two |",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            " n │ when",
            "───┼─────",
            " 1 │ one",
            "22 │ two",
            "───┴─────"
        ],
        "the pad of a right aligned column is spent before its words, so the bar after it stays"
    );
}

#[test]
fn a_cell_wider_than_a_frame_that_holds_no_row_wraps_inside_the_room_it_has() {
    let rows = markdown::rows(
        "| a construct | b | c |\n| --- | --- | --- |\n| a cell that wraps | two | three |",
        8,
    );

    for row in &rows {
        assert!(
            row.width() <= 16,
            "a row ran past the room it was laid out for: {row:?}"
        );
    }
    let flat = drawn(&rows).join(" ");
    assert!(
        flat.contains("a cell that") && flat.contains("wraps"),
        "a cell's words are kept when it wraps: {flat}"
    );
    assert!(
        !flat.contains('│'),
        "no bar is drawn between two columns that stand one over the other: {flat}"
    );
}

#[test]
fn a_table_in_a_quote_keeps_the_gutter_of_the_block_it_stands_in() {
    let rows = markdown::rows(
        "> a quote says\n>\n> | a | b |\n> | --- | --- |\n> | one | two |",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            "▏ a quote says",
            "",
            "▏ a   │ b",
            "▏ ────┼────",
            "▏ one │ two",
            "▏ ────┴────",
        ],
        "every row of a table in a quote stands behind the bar the prose does, its closing rule too"
    );
    for row in &rows[2..] {
        assert_eq!(
            row.spans().first(),
            Some(&(String::from("▏ "), Look::plain(Ink::Dim))),
            "the table's own rows open with the bar: {row:?}"
        );
        assert!(
            row.width() <= 38,
            "and they are laid out in the room the bar leaves them: {row:?}"
        );
    }
}

#[test]
fn a_table_with_no_body_row_closes_on_the_rule_under_its_header() {
    let rows = markdown::rows("| a | b |\n| --- | --- |", 40);

    assert_eq!(
        drawn(&rows),
        ["a │ b", "──┼──"],
        "the rule under the header is already the rule under the last row the table has, so a \
         table of no body wears its foot once"
    );
}

#[test]
fn a_table_in_an_item_keeps_the_items_gutter_on_its_foot_row() {
    let rows = markdown::rows(
        "- an item says\n\n  | a | b |\n  | --- | --- |\n  | one | two |",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            "• an item says",
            "",
            "  a   │ b",
            "  ────┼────",
            "  one │ two",
            "  ────┴────",
        ],
        "the rule that closes a table in an item stands under the item's own gutter, as every \
         row of the table above it does"
    );
}

#[test]
fn a_heading_and_a_table_still_arriving_are_drawn_as_the_blocks_they_will_be() {
    let heading = markdown::rows("## a heading the wire is still writing", 40);
    assert_eq!(
        drawn(&heading),
        [
            "a heading the wire is still writing",
            "───────────────────────────────────",
        ],
        "a heading is ruled under what has arrived of it"
    );

    let table = markdown::rows("| a | b |\n| --- | --- |\n| one | two", 40);
    assert_eq!(
        drawn(&table),
        ["a   │ b", "────┼────", "one │ two", "────┴────"],
        "a table still arriving is a header and the body that has arrived"
    );
    let header = Look::new(Ink::Plain, Face::Bold);
    assert!(
        wears(&table[0], "a", header) && wears(&table[0], "b", header),
        "a header cell is drawn as a header whether or not the table closed: {:?}",
        table[0].spans()
    );
    assert!(
        wears(&table[2], "one", Look::plain(Ink::Plain)),
        "and the row under the rule is body: {:?}",
        table[2].spans()
    );
}

#[test]
fn a_fence_claims_no_ground_of_its_own_and_leaves_the_band_under_it_as_it_found_it() {
    let rows = markdown::rows(
        "prose above\n\n```rust\nfn main() {}\n```\n\nprose below",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            String::from("prose above"),
            String::new(),
            ruled_tag("rust", 33),
            String::from("▏ fn main() {}"),
            block_rule(38),
            String::new(),
            String::from("prose below"),
        ],
        "the tag's row and the source's row are the words a fence is read from"
    );

    let palette = Palette::TRUECOLOR;
    for band in Band::ALL {
        let buffer = painted_over(&rows, &mut Links::none(), palette.ground(Some(band)));
        for y in 0..u16::try_from(rows.len()).expect("a frame this short") {
            assert_eq!(
                grounded(&buffer, y, 0, 120),
                [palette.band(band); 120],
                "a row of the fence left the ground it was laid on as it found it, {band:?} under \
                 row {y} of {:?}",
                drawn(&rows)
            );
        }
    }
}

#[test]
fn a_whole_answer_claims_no_ground_of_its_own_over_a_band_or_where_none_was_claimed() {
    let rows = markdown::rows(
        "# A heading\n\nA chip `make check` beside 漢字.\n\n```rust\nfn main() {}\n```\n\n\
         | construct | rendering |\n| --- | --- |\n| heading | bold |\n\n\
         > a quote says\n\n- one\n- two",
        120,
    );
    let laid = drawn(&rows);
    for said in [
        String::from("A heading"),
        String::from("A chip make check beside 漢字."),
        ruled_tag("rust", 113),
        String::from("▏ fn main() {}"),
        block_rule(118),
        String::from("construct │ rendering"),
        String::from("heading   │ bold"),
        String::from("▏ a quote says"),
        String::from("• one"),
        String::from("• two"),
    ] {
        assert!(
            laid.iter().any(|row| row == &said),
            "the answer holds {said:?}, the six constructs it is whole of: {laid:?}"
        );
    }
    let chip = row_of(&rows, "A chip make check beside 漢字.");
    assert!(
        wears(
            &rows[usize::from(chip)],
            "make check",
            Look::plain(Ink::Accent)
        ),
        "the chip is the accent ink and not the prose around it: {:?}",
        rows[usize::from(chip)].spans()
    );

    let palette = Palette::TRUECOLOR;
    let banded = painted_over(
        &rows,
        &mut Links::none(),
        palette.ground(Some(Band::Prompt)),
    );
    let bare = painted_over(&rows, &mut Links::none(), palette.ground(None));
    for y in 0..u16::try_from(rows.len()).expect("a frame this short") {
        assert_eq!(
            grounded(&banded, y, 0, 120),
            [palette.band(Band::Prompt); 120],
            "every cell of row {y} of {laid:?} is still the prompt band it was laid on"
        );
        assert_eq!(
            grounded(&bare, y, 0, 120),
            [Color::Reset; 120],
            "row {y} of {laid:?} claimed a ground of its own where none was laid"
        );
    }

    let at = row_of(&rows, "A heading");
    let said: String = (0..rows[usize::from(at)].width())
        .map(|x| banded[(x, at)].symbol())
        .collect();
    assert_eq!(
        said, "A heading",
        "the answer's own words are painted over the band"
    );
}

#[test]
fn the_sentence_saying_a_diagram_will_not_draw_is_dim_prose_and_the_source_is_plain_code() {
    let rows = markdown::rows("```mermaid\nnot a diagram\n```", 200);
    let laid = drawn(&rows);
    let caption = laid
        .iter()
        .position(|row| row.contains("could not be drawn"))
        .unwrap_or_else(|| panic!("the row saying why the diagram did not draw: {laid:?}"));

    assert_eq!(
        laid[caption - 2],
        "▏ not a diagram",
        "the sentence stands under the fence's own source, the block's rule between them: {laid:?}"
    );
    assert!(
        wears(&rows[caption - 2], "not a diagram", Look::plain(Ink::Plain)),
        "the source over the sentence is the fence's, drawn plain where no syntax names it: {:?}",
        rows[caption - 2].spans()
    );
    let dim = Look::plain(Ink::Dim);
    assert!(
        rows[caption]
            .spans()
            .iter()
            .filter(|(said, _)| !said.trim().is_empty())
            .all(|(_, look)| *look == dim),
        "every word of the sentence that explains the block is the dim ink alone: {:?}",
        rows[caption].spans()
    );
}

fn large() -> Surface {
    Surface::of(None, CellSize::NOMINAL, false, true)
}

#[test]
fn the_two_highest_headings_are_drawn_at_twice_the_cell_and_a_lower_level_is_not() {
    let rows = markdown::rows_on("# One\n\n## Two\n\n### Three", 40, &large());

    assert_eq!(
        drawn(&rows),
        [
            "",
            "One",
            "",
            "══════",
            "",
            "Two",
            "",
            "──────",
            "",
            "Three"
        ],
        "the two highest levels stand on a large row with half a row of their own under it, \
         and are ruled as wide as the cells the sizing leaves; the third is the words it is"
    );
    for (at, word) in [(1usize, "One"), (5, "Two")] {
        let row = &rows[at];
        assert_eq!(
            row.width(),
            6,
            "three glyphs at twice the cell are six columns, and the row is measured by them: \
             {row:?}"
        );
        assert_eq!(
            words(row),
            word,
            "the row is written as its words and drawn as the cells around them: {row:?}"
        );
    }
}

#[test]
fn a_terminal_that_draws_no_large_text_is_handed_the_heading_it_is_handed_today() {
    let said = "# One\n\n## Two\n\n### Three";

    assert_eq!(
        drawn(&markdown::rows_on(said, 40, &Surface::none())),
        ["", "One", "═══", "", "Two", "───", "", "Three"],
        "a terminal that draws no large text is handed one row per heading and no half row"
    );
    assert_eq!(
        drawn(&markdown::rows_on(
            said,
            40,
            &Surface::of(None, CellSize::NOMINAL, false, false)
        )),
        drawn(&markdown::rows_on(said, 40, &Surface::none())),
        "a surface that says the terminal sizes no text is the surface of a terminal that \
         places no picture"
    );
}

#[test]
fn a_large_heading_wider_than_the_band_is_cut_by_the_bands_edge_and_never_by_a_column() {
    let rows = markdown::rows_on("# abcdefghijklmnopqrstuvwxyz", 20, &large());

    assert_eq!(
        drawn(&rows),
        [
            "",
            "abcdefghij",
            "",
            "klmnopqrst",
            "",
            "uvwxyz",
            "",
            "════════════════════",
        ],
        "ten glyphs at twice the cell fill the band's twenty columns, and the rule under them is \
         as wide as the widest of them"
    );
    let widths: Vec<u16> = rows.iter().map(Row::width).collect();
    assert_eq!(
        widths,
        [0, 20, 0, 20, 0, 12, 0, 20],
        "each large row is the cells its glyphs leave, and never a column past the band"
    );

    let wide = markdown::rows_on("# 日本語日本語", 20, &large());
    let widths: Vec<u16> = wide.iter().map(Row::width).collect();
    assert_eq!(
        widths,
        [0, 20, 0, 4, 0, 20],
        "a glyph two cells wide leaves four at twice the cell, so five of them are the bands's \
         twenty columns and the sixth is the row under it"
    );
}

#[test]
fn a_wrapped_large_heading_keeps_one_large_row_to_a_line_and_the_rows_under_it_keep_the_gutter() {
    let rows = markdown::rows_on(
        "> ## a heading behind a bar, wide enough to be drawn over several lines",
        20,
        &large(),
    );

    let said: Vec<String> = rows.iter().map(words).collect();
    let rule = said.len() - 1;
    assert!(
        said[rule].starts_with("▏ ─"),
        "the heading closes under its rule, behind the bar it stands in: {said:?}"
    );
    assert_eq!(
        rule % 2,
        0,
        "every line of the heading is a large row with half a row under it: {said:?}"
    );
    for (at, row) in rows.iter().enumerate().take(rule) {
        assert_eq!(
            row.spans().first().map(|(text, _)| text.as_str()),
            Some("▏ "),
            "row {at} of the quote kept its bar: {said:?}"
        );
        assert!(
            row.width() <= 20,
            "row {at} ran past the band it was laid out for: {said:?}"
        );
        if at % 2 == 1 {
            assert_eq!(
                said[at], "▏ ",
                "the row under a large one is the block's: it keeps the bar and says nothing else"
            );
        }
    }
}

#[test]
fn a_heading_a_band_leaves_no_whole_cell_for_is_cut_by_its_edge_and_never_by_a_column() {
    let cut = markdown::rows_on("# 日本", 3, &large());
    assert_eq!(
        drawn(&cut),
        ["", "日", "本", "══"],
        "a glyph at twice the cell takes four columns and a band three wide holds none of it, so \
         the heading is drawn as the words it says and ruled under them"
    );
    for row in &cut {
        assert!(
            row.width() <= 3,
            "a row ran past the band it was laid out for: {row:?}"
        );
    }

    let whole = markdown::rows_on("# 日", 4, &large());
    assert_eq!(
        drawn(&whole),
        ["", "日", "", "════"],
        "a band four wide holds the glyph and the row under it, so the heading is drawn at twice \
         the cell and fills the band's edge exactly"
    );
}

#[test]
fn a_rule_between_two_paragraphs_is_one_hairline_with_a_blank_row_either_side() {
    let rows = markdown::rows("above\n\n---\n\nbelow", 20);

    assert_eq!(
        drawn(&rows),
        [
            String::from("above"),
            String::new(),
            hairline(20),
            String::new(),
            String::from("below"),
        ],
        "a rule is one hairline across the room, with a blank row above it and below it"
    );
}

#[test]
fn a_rule_is_no_wider_than_the_room_the_block_leaves() {
    let narrow = markdown::rows("---", 7);
    assert_eq!(
        drawn(&narrow),
        [hairline(7)],
        "a rule fills the room it stands in and never the band past it"
    );

    let quote = markdown::rows("> ---", 20);
    assert_eq!(
        drawn(&quote),
        [format!("▏ {}", hairline(18))],
        "a rule behind a bar is the room the bar leaves, so the row is the band and no wider"
    );
    for row in &quote {
        assert!(
            row.width() <= 20,
            "a row ran past the room it was laid out for: {row:?}"
        );
    }
}

#[test]
fn a_rule_in_a_quote_keeps_the_bar_and_begins_behind_it() {
    let rows = markdown::rows("> words\n>\n> ---\n>\n> more", 20);

    let rule = ruled_row(&rows);
    assert_eq!(
        words(rule),
        format!("▏ {}", hairline(18)),
        "the rule is the room the bar leaves, and the bar stands before it: {:?}",
        drawn(&rows)
    );
    assert_eq!(
        rule.spans().first(),
        Some(&(String::from("▏ "), Look::plain(Ink::Dim))),
        "the row opens with the quote's own bar: {:?}",
        rule.spans()
    );
    for row in &rows {
        assert!(
            row.width() <= 20,
            "a row ran past the room it was laid out for: {row:?}"
        );
    }
}

#[test]
fn a_rule_in_an_item_hangs_under_the_items_gutter_and_never_its_bullet() {
    let rows = markdown::rows("- an item\n\n  ---\n\n  after", 20);

    let rule = ruled_row(&rows);
    assert_eq!(
        words(rule),
        format!("  {}", hairline(18)),
        "the hairline begins where the item's words do, past the bullet's own columns: {:?}",
        drawn(&rows)
    );
    let after = rows
        .iter()
        .position(|row| words(row).contains("after"))
        .expect("the row the item's words after the rule are drawn on");
    assert!(
        drawn(&rows)[after].starts_with("  after"),
        "the item's words stand under its mark after the rule: {:?}",
        drawn(&rows)
    );
}

#[test]
fn a_rule_that_opens_an_item_is_drawn_beside_the_items_mark() {
    let rows = markdown::rows("- ***", 12);

    assert_eq!(
        drawn(&rows),
        [format!("• {}", hairline(10))],
        "the item's mark stands beside the rule its only row is, and the hairline is the room \
         the mark leaves"
    );
}

#[test]
fn a_rule_alone_in_an_answer_is_that_answers_only_row() {
    let rows = markdown::rows("---", 12);

    assert_eq!(
        drawn(&rows),
        [hairline(12)],
        "an answer that says nothing but a rule is drawn as the rule and no blank row around it"
    );
}

#[test]
fn the_hairline_a_rule_is_drawn_as_is_the_dim_ink_and_no_face() {
    let rows = markdown::rows("---", 12);

    assert_eq!(
        looks(&rows[0]),
        [Look::plain(Ink::Dim)],
        "a rule is the dim ink every hairline of this front end wears: {:?}",
        rows[0].spans()
    );
}

#[test]
fn a_break_tag_ends_the_row_in_prose() {
    for written in ["<br>", "<br/>", "<br />", "<BR>"] {
        let rows = markdown::rows(&format!("one {written} two"), 40);

        assert_eq!(
            drawn(&rows),
            ["one", "two"],
            "{written} is a break, so the words after it begin a row of their own"
        );
    }
}

#[test]
fn a_break_tag_ends_the_row_inside_an_item_and_the_words_after_it_stand_under_its_gutter() {
    let rows = markdown::rows("- one<br>two", 40);

    assert_eq!(
        drawn(&rows),
        ["• one", "  two"],
        "the words after a break in an item begin a row of their own, under the item's gutter"
    );
}

#[test]
fn a_break_tag_inside_a_quote_keeps_the_bar() {
    let rows = markdown::rows("> one<br>two", 40);

    assert_eq!(
        drawn(&rows),
        ["▏ one", "▏ two"],
        "a break in a quote ends the row and the next one stands behind the same bar"
    );
}

#[test]
fn a_break_tag_ends_the_row_inside_a_table_cell() {
    let rows = markdown::rows("| one<br>two | three |\n| --- | --- |\n| a | b |", 40);

    assert_eq!(
        drawn(&rows),
        [
            "one │ three",
            "two │ ",
            "────┼──────",
            "a   │ b",
            "────┴──────",
        ],
        "a cell's break is two lines of it, and the column is no wider than its widest line"
    );
}

#[test]
fn a_tag_that_is_not_a_break_draws_no_glyph_and_the_words_around_it_keep_the_blocks_ink() {
    let prose = markdown::rows("one <span>two</span> three", 40);
    assert_eq!(
        drawn(&prose),
        ["one two three"],
        "no raw tag draws a cell of its own"
    );
    assert_eq!(
        looks(&prose[0]),
        [Look::plain(Ink::Plain)],
        "the words between two tags keep the ink the prose gave them: {:?}",
        prose[0].spans()
    );

    let quote = markdown::rows("> one <span>two</span> three", 40);
    assert_eq!(
        quote[0].spans(),
        [
            (String::from("▏ "), Look::plain(Ink::Dim)),
            (String::from("one two three"), Look::plain(Ink::Plain)),
        ],
        "the same words in a quote keep the quote's ink behind its bar"
    );

    let heading = markdown::rows("## one <span>two</span> three", 40);
    assert_eq!(drawn(&heading)[0], "one two three");
    assert_eq!(
        looks(&heading[0]),
        [Look::new(Ink::Plain, Face::Bold)],
        "in a heading the same words keep the heading's look: {:?}",
        heading[0].spans()
    );

    let block = markdown::rows("one\n\n<div>\nwords\n</div>\n\ntwo", 40);
    assert_eq!(
        drawn(&block),
        ["one", "", "two"],
        "a block of raw HTML draws no cell of its own and no word of it is the answer's"
    );
}

#[test]
fn a_break_written_inside_a_fence_stays_the_glyphs_it_was_written_as() {
    let rows = markdown::rows("```\none<br>two\n```", 40);

    assert_eq!(
        drawn(&rows),
        [
            opening_rule(38),
            String::from("▏ one<br>two"),
            block_rule(38),
        ],
        "a fence holds the glyphs it was written with, and a tag inside it is four of them"
    );
}

#[test]
fn a_break_alone_on_its_own_line_draws_no_row_of_its_own() {
    let rows = markdown::rows("one\n\n<br>\n\ntwo", 40);

    assert_eq!(
        drawn(&rows),
        ["one", "", "two"],
        "a break between two paragraphs is the blank row it already stands in and no cell"
    );
}

#[test]
fn a_footnote_reference_draws_as_a_dim_marker_of_its_number_and_no_brackets() {
    let rows = markdown::rows("a note[^1] here\n\n[^1]: the words it stands for", 30);

    assert_eq!(
        drawn(&rows),
        [
            String::from("a note¹ here"),
            String::new(),
            hairline(30),
            String::from("¹ the words it stands for"),
        ],
        "a reference is the marker of its own number and never the brackets it was written with"
    );
    assert!(
        wears(&rows[0], "¹", Look::plain(Ink::Dim)),
        "the marker is one dim run that borrows no face from the prose around it: {:?}",
        rows[0].spans()
    );
    let marker: u16 = rows[0]
        .spans()
        .iter()
        .filter(|(said, _)| said == "¹")
        .map(|(said, _)| pen::cells(said))
        .sum();
    assert!(
        marker < pen::cells("[^1]"),
        "the marker claims fewer columns than the words it stands in the place of: {:?}",
        rows[0].spans()
    );
}

#[test]
fn a_number_past_nine_is_drawn_as_its_digits_and_still_narrower_than_the_brackets() {
    let mut text = String::from("first");
    for at in 1..=10 {
        text.push_str(&format!("[^{at}] "));
    }
    for at in 1..=10 {
        text.push_str(&format!("\n\n[^{at}]: the {at} words"));
    }
    let rows = markdown::rows(&text, 60);
    let first = rows.first().expect("the answer's first row");

    assert!(
        wears(first, "¹⁰", Look::plain(Ink::Dim)),
        "the tenth reference is drawn as the digits of its number: {:?}",
        first.spans()
    );
    assert!(
        drawn(&rows).contains(&String::from("¹⁰ the 10 words")),
        "and its definition stands under the same digits: {:?}",
        drawn(&rows)
    );
}

#[test]
fn two_references_to_one_footnote_draw_two_markers_and_one_definition() {
    let rows = markdown::rows("first[^a] and again[^a]\n\n[^a]: one definition", 30);

    assert_eq!(
        drawn(&rows),
        [
            String::from("first¹ and again¹"),
            String::new(),
            hairline(30),
            String::from("¹ one definition"),
        ],
        "two references to one footnote share its number and one definition answers both"
    );
    assert_eq!(
        drawn(&rows)[0].matches('¹').count(),
        2,
        "both references draw a marker: {:?}",
        drawn(&rows)
    );
}

#[test]
fn the_definitions_stand_at_the_foot_in_the_order_the_references_were_read() {
    let rows = markdown::rows(
        "the second[^b] and the first[^a]\n\n[^a]: the a words\n\n[^b]: the b words",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            String::from("the second¹ and the first²"),
            String::new(),
            hairline(40),
            String::from("¹ the b words"),
            String::from("² the a words"),
        ],
        "the number counts the references as they are read, and the definitions stand under it \
         in that order however the answer wrote them"
    );
    assert_eq!(
        drawn(&rows).iter().filter(|row| row.contains('─')).count(),
        1,
        "one hairline gathers the answer's foot and no definition rules a line of its own: {:?}",
        drawn(&rows)
    );
}

#[test]
fn a_definition_is_drawn_at_the_foot_and_never_where_the_answer_wrote_it() {
    let rows = markdown::rows("above[^1]\n\n[^1]: the note\n\nbelow", 30);

    assert_eq!(
        drawn(&rows),
        [
            String::from("above¹"),
            String::new(),
            String::from("below"),
            String::new(),
            hairline(30),
            String::from("¹ the note"),
        ],
        "a definition written between two paragraphs is still only drawn at the answer's foot"
    );
}

#[test]
fn a_reference_whose_definition_never_came_draws_the_words_it_was_written_as() {
    let rows = markdown::rows("a note[^1] and one[^2]\n\n[^2]: the note that came", 30);

    assert_eq!(
        drawn(&rows),
        [
            String::from("a note[^1] and one¹"),
            String::new(),
            hairline(30),
            String::from("¹ the note that came"),
        ],
        "a reference no definition answers is the words it was written as, and the numbers count \
         the definitions that did arrive"
    );
}

#[test]
fn an_answer_that_wrote_no_definition_is_ruled_by_no_hairline() {
    let rows = markdown::rows("a note[^1] here", 30);

    assert_eq!(
        drawn(&rows),
        [String::from("a note[^1] here")],
        "a reference whose definition never arrived draws nothing else and no foot"
    );
    assert!(
        !drawn(&rows).iter().any(|row| row.contains('─')),
        "the foot is a hairline no definition of the answer stands behind, so none is drawn: {:?}",
        drawn(&rows)
    );
}

#[test]
fn a_definition_no_reference_names_is_drawn_nowhere() {
    let rows = markdown::rows(
        "a note[^1]\n\n[^1]: the used one\n\n[^9]: the unused one",
        30,
    );

    assert_eq!(
        drawn(&rows),
        [
            String::from("a note¹"),
            String::new(),
            hairline(30),
            String::from("¹ the used one"),
        ],
        "one definition per reference, so a definition no reference names is drawn neither at the \
         foot nor in the prose"
    );
    assert!(
        !drawn(&rows).iter().any(|row| row.contains("unused")),
        "and no word of it is drawn anywhere: {:?}",
        drawn(&rows)
    );
}

#[test]
fn a_reference_a_definition_writes_is_numbered_where_that_block_stands() {
    let rows = markdown::rows(
        "a note[^a] here\n\n[^a]: which points on[^b]\n\n[^b]: the b words",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            String::from("a note¹ here"),
            String::new(),
            hairline(40),
            String::from("¹ which points on²"),
            String::from("² the b words"),
        ],
        "a reference written inside a definition is read where that block stands, and its own \
         definition gathers under it"
    );
}

#[test]
fn a_reference_in_a_quote_and_one_in_a_table_cell_both_gather_at_the_foot() {
    let rows = markdown::rows(
        "> a quoted[^q] reference\n\n| cell | other |\n| --- | --- |\n| a table[^t] | plain |\n\n\
         [^q]: the quote's note\n\n[^t]: the table's note",
        40,
    );
    let drawn = drawn(&rows);

    let quoted = drawn
        .iter()
        .find(|row| row.contains("quoted"))
        .unwrap_or_else(|| panic!("the row the quote is drawn on: {drawn:?}"));
    assert!(
        quoted.starts_with("▏ a quoted¹ reference"),
        "a reference behind a bar draws its marker inside the block it was written in: {quoted:?}"
    );
    let cell = drawn
        .iter()
        .find(|row| row.contains("a table"))
        .expect("the row the table's body is drawn on");
    assert!(
        cell.contains("a table² │ plain"),
        "a reference in a cell draws its marker in the cell: {cell:?}"
    );

    let foot: Vec<&String> = drawn
        .iter()
        .skip_while(|row| !row.starts_with(&hairline(40)))
        .collect();
    assert_eq!(
        foot,
        [
            &hairline(40),
            &String::from("¹ the quote's note"),
            &String::from("² the table's note"),
        ],
        "both definitions stand at the foot of the answer, in the order their references were \
         read and behind one hairline: {drawn:?}"
    );
}

#[test]
fn an_alert_names_its_kind_on_the_row_above_its_words_in_the_kinds_own_ink() {
    for kind in kinds() {
        let rows = markdown::rows(&format!("> [!{}]\n> the gate is open", kind.written), 40);

        assert_eq!(
            drawn(&rows),
            [
                format!("▏ {}", kind.named),
                String::from("▏ the gate is open")
            ],
            "{} names its kind on the row above its words, behind the same bar: {rows:?}",
            kind.written
        );
        assert!(
            wears(&rows[0], kind.named, Look::plain(kind.ink)),
            "the name wears the kind's own ink and no face: {:?}",
            rows[0].spans()
        );
    }
}

#[test]
fn a_quote_holding_nothing_but_the_marker_draws_its_label_row_and_its_bar() {
    let rows = markdown::rows("> [!WARNING]", 40);
    let bar = Look::plain(Ink::Dim);

    assert_eq!(
        drawn(&rows),
        ["▏ Warning"],
        "the label is the head of a block with no words under it: {rows:?}"
    );
    assert!(
        wears(&rows[0], "Warning", Look::plain(Ink::Plain)),
        "the name wears the kind's ink and no face: {:?}",
        rows[0].spans()
    );
    assert_eq!(looks(&rows[0])[0], bar, "and the bar stands beside it");
}

#[test]
fn a_quote_that_held_nothing_but_its_label_leaves_the_block_under_it_a_row_of_its_own() {
    let rows = markdown::rows("> [!NOTE]\n\nwords after the quote", 24);

    assert_eq!(
        drawn(&rows),
        ["▏ Note", "", "words after the quote"],
        "the words of the block after the quote stand a row below it: {rows:?}"
    );
}

#[test]
fn an_alert_spelt_in_lower_or_mixed_case_draws_as_the_capitalised_one() {
    let capital = said(&markdown::rows("> [!TIP]\n> the gate is open", 40));

    for written in ["tip", "TiP", "tIp"] {
        assert_eq!(
            said(&markdown::rows(
                &format!("> [!{written}]\n> the gate is open"),
                40
            )),
            capital,
            "{written} is the same kind as TIP, drawn the same way"
        );
    }
}

#[test]
fn a_name_a_band_leaves_no_room_for_is_cut_at_its_tail_and_the_cut_is_marked() {
    let rows = markdown::rows("> [!IMPORTANT]", 8);

    assert_eq!(
        drawn(&rows),
        ["▏ Impor▸"],
        "the name is cut to the room the bar leaves and the cut is marked: {rows:?}"
    );
    assert_eq!(
        rows[0].width(),
        8,
        "a cut name fills the band it was cut to and never runs past it"
    );

    let fits = markdown::rows("> [!NOTE]", 6);
    assert_eq!(
        drawn(&fits),
        ["▏ Note"],
        "a name the band holds whole keeps its last letter: {fits:?}"
    );
}

#[test]
fn a_quote_whose_first_line_names_no_kind_draws_as_it_always_has() {
    for line in ["[!GREETING] words", "[INFO] words", "Note: words"] {
        let rows = markdown::rows(&format!("> {line}"), 40);

        assert_eq!(
            drawn(&rows),
            [format!("▏ {line}")],
            "a first line no kind answers to is the quote's own words, marker-like and all: \
             {rows:?}"
        );
    }
}

#[test]
fn an_items_words_are_laid_before_the_alert_that_stands_under_them() {
    let rows = markdown::rows(
        "- an item holding an alert\n  > [!CAUTION]\n  > its words hang under the item's gutter",
        40,
    );

    assert_eq!(
        drawn(&rows),
        [
            "• an item holding an alert",
            "",
            "▏   Caution",
            "▏   its words hang under the item's",
            "▏   gutter",
        ],
        "the item's words stand on their own row above the alert, and the label over the words it \
         names: {rows:?}"
    );
}

#[test]
fn an_alert_inside_a_list_item_takes_the_bullet_and_its_words_wrap_under_the_bar() {
    let rows = markdown::rows(
        "- > [!TIP]\n  > the gate is open and the road under it runs away to the north",
        20,
    );

    assert_eq!(
        drawn(&rows),
        [
            "▏ • Tip",
            "▏   the gate is open",
            "▏   and the road",
            "▏   under it runs",
            "▏   away to the",
            "▏   north",
        ],
        "the label is the block's first row, so the bullet stands beside it, and every row under it \
         hangs under the item's gutter and inside the quote's bar"
    );
    assert!(
        wears(&rows[0], "Tip", Look::plain(Ink::Ok)),
        "the label wears the kind's ink as it does at the frame's edge: {:?}",
        rows[0].spans()
    );
    for row in &rows {
        assert!(
            row.width() <= 20,
            "a row ran past the band it was laid out for: {row:?}"
        );
    }
}
