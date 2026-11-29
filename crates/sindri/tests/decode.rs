use sindri::composer::Key;
use sindri::decode::{Decoder, Event};
use sindri::mark::Cell;
use sindri::pointer::{Notch, Pointer};

fn events(chunks: &[&[u8]]) -> Vec<Event> {
    let mut decoder = Decoder::new();
    let mut events = Vec::new();
    for chunk in chunks {
        decoder.push(chunk);
        while let Some(event) = decoder.next_event() {
            events.push(event);
        }
    }
    events
}

fn event(bytes: &[u8]) -> Event {
    let mut all = events(&[bytes]);
    assert_eq!(
        all.len(),
        1,
        "one key is one event, and these bytes made {all:?}"
    );
    all.pop().expect("the event")
}

fn key(key: Key) -> Event {
    Event::Key(key)
}

#[test]
fn a_bare_escape_is_the_key_that_closes_a_screen() {
    assert_eq!(
        event(b"\x1b"),
        key(Key::Escape),
        "one ESC read on its own is the Esc key, and not the start of a sequence \
         that never came"
    );
}

#[test]
fn a_glyph_typed_is_one_key() {
    assert_eq!(event(b"a"), key(Key::Char('a')));
}

#[test]
fn a_glyph_split_across_two_reads_arrives_whole() {
    assert_eq!(events(&[&[0xe2, 0x9c], &[0x93]]), vec![key(Key::Char('✓'))]);
}

#[test]
fn ctrl_j_is_the_newline_every_terminal_sends() {
    assert_eq!(event(b"\n"), key(Key::Newline));
}

#[test]
fn a_reported_shift_enter_breaks_the_line() {
    assert_eq!(event(b"\x1b[13;2u"), key(Key::Newline));
}

#[test]
fn a_reported_ctrl_enter_breaks_the_line() {
    assert_eq!(
        event(b"\x1b[13;5u"),
        key(Key::Newline),
        "Ctrl+Enter is a line break of the draft, and never the key that sends one"
    );
}

#[test]
fn a_reported_enter_without_a_modifier_still_sends() {
    assert_eq!(event(b"\x1b[13u"), key(Key::Enter));
}

#[test]
fn a_reported_key_is_the_key_the_byte_beside_it_would_be() {
    // A terminal asked for the protocol reports the keys that name no glyph as `CSI code;mods u`,
    // so every key the frame answers has to be answered in that spelling too.
    for (bytes, named) in [
        (&b"\x1b[99;5u"[..], Key::Cancel),
        (&b"\x1b[113;5u"[..], Key::Quit),
        (&b"\x1b[120;5u"[..], Key::Drop),
        (&b"\x1b[117;5u"[..], Key::Clear),
        (&b"\x1b[106;5u"[..], Key::Newline),
        (&b"\x1b[104;5u"[..], Key::Backspace),
        (&b"\x1b[109;5u"[..], Key::Enter),
        (&b"\x1b[105;5u"[..], Key::Tab),
        (&b"\x1b[91;5u"[..], Key::Escape),
        (&b"\x1b[127u"[..], Key::Backspace),
        (&b"\x1b[27u"[..], Key::Escape),
        (&b"\x1b[9u"[..], Key::Tab),
        (&b"\x1b[9;2u"[..], Key::BackTab),
    ] {
        assert_eq!(
            event(bytes),
            key(named),
            "a report of {:?} is that key and no other",
            String::from_utf8_lossy(bytes)
        );
    }
}

#[test]
fn a_reported_space_with_shift_is_the_space_it_prints() {
    assert_eq!(
        event(b"\x1b[32;2u"),
        key(Key::Char(' ')),
        "Shift held over the space bar still types a space: space has no legacy spelling, so a \
         terminal asked to disambiguate reports the key instead of typing it"
    );
}

#[test]
fn a_reported_shift_backspace_is_the_backspace_it_deletes_with() {
    assert_eq!(
        event(b"\x1b[127;2u"),
        key(Key::Backspace),
        "a reader correcting a typo with shift still down means the backspace, and never \
         a key that does nothing"
    );
}

#[test]
fn a_report_of_a_key_shift_gives_another_glyph_is_no_glyph_at_all() {
    assert!(
        events(&[b"\x1b[49;2u"]).is_empty(),
        "a report names the unshifted key, so reading a glyph from it would type `1` where \
         the reader pressed `!`"
    );
}

#[test]
fn a_report_of_a_keypad_key_names_no_glyph_of_the_draft() {
    assert!(
        events(&[b"\x1b[57414;2u"]).is_empty(),
        "a keypad's key prints nothing, and the code it reports is no glyph to type"
    );
}

#[test]
fn a_lock_a_report_carries_beside_its_modifiers_names_no_other_key() {
    assert_eq!(
        event(b"\x1b[99;69u"),
        key(Key::Cancel),
        "caps lock and Ctrl"
    );
    assert_eq!(event(b"\x1b[113;133u"), key(Key::Quit), "num lock and Ctrl");
    assert_eq!(
        event(b"\x1b[13;66u"),
        key(Key::Newline),
        "caps lock and Shift"
    );
}

#[test]
fn a_report_of_an_alternate_key_is_the_key_before_the_colon() {
    assert_eq!(
        event(b"\x1b[13:13;2u"),
        key(Key::Newline),
        "a report says which glyph a layout makes of the key after a colon, and the key \
         before it is the one the frame answers"
    );
}

#[test]
fn a_report_nobody_answers_is_not_a_key() {
    assert!(
        events(&[b"\x1b[97;5u"]).is_empty(),
        "Ctrl-A names no act, and a report of it is not a glyph of the draft either"
    );
    assert!(
        events(&[b"\x1b[13;3u"]).is_empty(),
        "Alt+Enter names no act: a line break nobody asked for is worse than none"
    );
    assert_eq!(
        events(&[b"\x1b[97;5u", b"a"]),
        vec![key(Key::Char('a'))],
        "the key behind a report nobody answers is still read"
    );
}

#[test]
fn ctrl_x_is_the_byte_that_drops_the_newest_queued_prompt() {
    assert_eq!(event(b"\x18"), key(Key::Drop));
}

#[test]
fn ctrl_q_quits_and_ctrl_c_cancels() {
    assert_eq!(event(b"\x11"), key(Key::Quit));
    assert_eq!(event(b"\x03"), key(Key::Cancel));
}

#[test]
fn backspace_arrives_as_either_byte_raw_mode_leaves_it() {
    assert_eq!(event(b"\x7f"), key(Key::Backspace));
    assert_eq!(event(b"\x08"), key(Key::Backspace));
}

#[test]
fn the_arrows_arrive_in_either_spelling() {
    assert_eq!(event(b"\x1b[A"), key(Key::Up));
    assert_eq!(event(b"\x1bOB"), key(Key::Down), "the older spelling");
    assert_eq!(event(b"\x1b[C"), key(Key::Right));
    assert_eq!(event(b"\x1b[D"), key(Key::Left));
}

#[test]
fn home_and_end_arrive_in_either_spelling() {
    assert_eq!(event(b"\x1b[H"), key(Key::Home));
    assert_eq!(event(b"\x1b[1~"), key(Key::Home));
    assert_eq!(event(b"\x1b[F"), key(Key::End));
    assert_eq!(event(b"\x1b[4~"), key(Key::End));
}

#[test]
fn a_sequence_read_in_pieces_is_still_one_key() {
    assert_eq!(
        events(&[b"\x1b[", b"13;", b"2u"]),
        vec![key(Key::Newline)],
        "a key split across three reads is one key, not four"
    );
}

#[test]
fn a_bracketed_paste_is_one_event_however_many_lines_it_holds() {
    assert_eq!(
        event(b"\x1b[200~one\r\ntwo\rthree\x1b[201~"),
        Event::Paste(String::from("one\r\ntwo\rthree")),
        "the clipboard's text, whole, and not one event per line"
    );
}

#[test]
fn a_bracketed_paste_split_across_reads_is_one_event() {
    assert_eq!(
        events(&[b"\x1b[200~one\r", b"two\r", b"three", b"\x1b[201~"]),
        vec![Event::Paste(String::from("one\rtwo\rthree"))],
        "a paste arrives a read at a time, and the reads are one paste"
    );
}

#[test]
fn a_paste_that_has_not_ended_yet_is_not_a_key() {
    assert!(
        events(&[b"\x1b[200~one\r"]).is_empty(),
        "no line break inside a paste can escape as the key that sends it"
    );
}

#[test]
fn a_paste_that_arrives_as_a_burst_sends_nothing() {
    let events = events(&[b"one\rtwo\r"]);
    assert!(
        !events.contains(&key(Key::Enter)),
        "a terminal without bracketed paste sends a paste as pressed keys, and \
         no line break in one may send: {events:?}"
    );
    assert_eq!(events.len(), 8, "one event per glyph and per line break");
}

#[test]
fn the_enter_key_is_told_from_a_paste_line_break() {
    assert_eq!(
        event(b"\r"),
        key(Key::Enter),
        "a carriage return read on its own is the key that sends"
    );
    assert_eq!(
        events(&[b"one\rtwo"]),
        vec![
            key(Key::Char('o')),
            key(Key::Char('n')),
            key(Key::Char('e')),
            key(Key::Newline),
            key(Key::Char('t')),
            key(Key::Char('w')),
            key(Key::Char('o')),
        ],
        "the same byte inside a burst is a paste's line break, and no line break may send"
    );
}

#[test]
fn a_page_up_and_a_page_down_arrive_as_the_keys_that_move_the_transcript() {
    assert_eq!(
        event(b"\x1b[5~"),
        key(Key::PageUp),
        "`PgUp` is `CSI 5~`, and it is the key the transcript moves back with rather \
         than a glyph of the draft"
    );
    assert_eq!(event(b"\x1b[6~"), key(Key::PageDown));
}

#[test]
fn ctrl_d_arrives_as_the_key_that_moves_the_transcript_on() {
    assert_eq!(event(b"\x04"), key(Key::Forward));
    assert_eq!(
        event(b"\x1b[100;5u"),
        key(Key::Forward),
        "a terminal that reports the keys names `Ctrl-D` as the code of the glyph it \
         stands on, and it is the same key the byte was"
    );
}

#[test]
fn ctrl_y_is_not_a_transcript_copy_key() {
    assert!(events(&[b"\x19"]).is_empty());
    assert!(events(&[b"\x1b[121;5u"]).is_empty());
}

#[test]
fn ctrl_o_arrives_as_the_key_that_opens_the_newest_works_fold() {
    assert_eq!(
        event(b"\x0f"),
        key(Key::Fold),
        "`Ctrl-O` is one control byte and the key the newest settled work is opened with, \
         never a glyph of the draft"
    );
    assert_eq!(
        event(b"\x1b[111;5u"),
        key(Key::Fold),
        "and a terminal that reports keys names it as the code of the glyph it stands on, \
         which is the same key the byte was"
    );
}

#[test]
fn a_shifted_arrow_arrives_as_the_key_that_grows_the_mark() {
    assert_eq!(
        event(b"\x1b[1;2A"),
        key(Key::ShiftUp),
        "a modified arrow carries its modifiers between the bracket and the final \
         byte, which is how a terminal says shift was held"
    );
    assert_eq!(event(b"\x1b[1;2B"), key(Key::ShiftDown));
}

#[test]
fn a_shifted_sideways_arrow_arrives_as_the_key_that_walks_a_fence() {
    assert_eq!(
        event(b"\x1b[1;2C"),
        key(Key::ShiftRight),
        "the right arrow with shift held is the one that walks a marked fence on"
    );
    assert_eq!(
        event(b"\x1b[1;2D"),
        key(Key::ShiftLeft),
        "and the left one walks it back"
    );
}

#[test]
fn the_answer_to_a_picture_query_is_the_terminals_and_never_a_key() {
    assert_eq!(
        events(&[b"\x1b_Gi=337;EINVAL: dimensions required\x1b\\"]),
        vec![],
        "a terminal answers a picture query on the APC string, and the words of an answer are \
         not glyphs the reader typed"
    );
}

#[test]
fn an_answer_read_in_pieces_is_swallowed_until_it_ends() {
    assert_eq!(
        events(&[b"\x1b_Gi=33", b"7;OK\x1b", b"\\"]),
        vec![],
        "an answer split across three reads carries no key until the string that ends it \
         lands, and none after"
    );
}

#[test]
fn a_key_after_an_answer_is_read_again() {
    assert_eq!(
        events(&[b"\x1b_Gi=337;OK\x1b\\a"]),
        vec![key(Key::Char('a'))],
        "the answer ends where the terminal says it does, and the next byte is the reader's own"
    );
}

#[test]
fn a_key_after_a_paste_is_read_again() {
    assert_eq!(
        events(&[b"\x1b[200~a\x1b[201~", b"\r"]),
        vec![Event::Paste(String::from("a")), key(Key::Enter)],
        "the paste ends where its sequence ends, and the next key is a key"
    );
}

#[test]
fn a_terminal_that_reports_focus_is_heard_as_the_window_being_read_and_left() {
    assert_eq!(
        event(b"\x1b[I"),
        Event::Focus(true),
        "`CSI I` is the report a terminal sends when its window becomes the one being read, \
         and it is no key: nothing a reader types arrives as it"
    );
    assert_eq!(
        event(b"\x1b[O"),
        Event::Focus(false),
        "and `CSI O` is the report that nobody is looking"
    );
}

#[test]
fn a_notch_of_the_wheel_is_the_pointer_moving_the_transcript() {
    assert_eq!(
        event(b"\x1b[<64;5;3M"),
        Event::Pointer(Pointer::Wheel(Notch::Up)),
        "`CSI < 64 ; x ; y M` is one notch of the wheel up, and never a key"
    );
    assert_eq!(
        event(b"\x1b[<65;5;3M"),
        Event::Pointer(Pointer::Wheel(Notch::Down))
    );
}

#[test]
fn a_press_names_the_cell_it_landed_on() {
    assert_eq!(
        event(b"\x1b[<0;10;5M"),
        Event::Pointer(Pointer::Press(Cell::new(4, 9))),
        "a report counts from one and a frame's cells from nothing, so the tenth column of \
         the fifth row is the cell nine across and four down"
    );
}

#[test]
fn motion_and_release_report_cells_and_other_buttons_are_ignored() {
    assert_eq!(
        event(b"\x1b[<32;10;5M"),
        Event::Pointer(Pointer::Drag(Cell::new(4, 9)))
    );
    assert_eq!(
        event(b"\x1b[<0;10;5m"),
        Event::Pointer(Pointer::Release(Cell::new(4, 9)))
    );
    assert!(events(&[b"\x1b[<2;10;5M"]).is_empty());
}

#[test]
fn a_pointer_report_in_two_reads_is_one_event() {
    assert_eq!(
        events(&[&b"\x1b[<0;1"[..], &b"0;5M"[..]]),
        vec![Event::Pointer(Pointer::Press(Cell::new(4, 9)))],
        "a report arrives a read at a time as any sequence does, and its reads are one press"
    );
}
