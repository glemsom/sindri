use ratatui::layout::Rect;

use super::*;
use crate::graphics::CellSize;

const CELL: CellSize = CellSize::NOMINAL;

fn kept(source: &'static str, cols: u16, rows: u16, cell: CellSize) -> Kept<&'static str> {
    Kept::of(source, cols, rows, cell)
}

fn made(picture: &Kept<&'static str>) -> image::RgbaImage {
    image::RgbaImage::from_pixel(
        u32::from(picture.cols) * picture.cell.width(),
        u32::from(picture.rows) * picture.cell.height(),
        image::Rgba([9, 9, 9, 255]),
    )
}

/// The bytes as the sequence a terminal reads them as: every byte of the format is ASCII.
fn written(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("a sequence is printable")
}

/// One pass of a frame that stands these pictures on these cells.
fn stood(held: &mut Held<&'static str>, frame: &[(Kept<&'static str>, Rect)]) -> Vec<u8> {
    for (picture, cells) in frame {
        held.hold(picture, |_| Some(Told::Pixels(made(picture))));
        held.place(picture, *cells, None);
    }
    held.pass()
}

#[test]
fn a_picture_the_frame_speaks_for_stands_under_one_identity_and_sends_no_byte() {
    let mut held = Held::default();
    let band = kept("band", 4, 2, CELL);
    let cells = Rect::new(2, 3, 4, 2);

    held.hold(&band, |_| Some(Told::Cells));
    let first = held
        .place(&band, cells, None)
        .expect("the identity it stands under");
    assert!(
        held.pass().is_empty(),
        "a picture the frame tells of in its own cells is no byte of the pass"
    );

    let again = held
        .place(&band, cells, None)
        .expect("the identity it stands under");
    assert_eq!(
        first, again,
        "the terminal holds it under one identity, pass after pass"
    );
    assert!(held.pass().is_empty(), "and a repaint of it sends nothing");
    assert_eq!(
        (held.rastered(), held.sent()),
        (1, 0),
        "it is made into pixels once, and the holder never sends an image of it"
    );

    let moved = kept("band", 4, 2, CellSize::new(20, 40));
    held.hold(&moved, |_| Some(Told::Cells));
    let other = held
        .place(&moved, cells, None)
        .expect("the identity it stands under");
    assert_ne!(
        first, other,
        "and a picture at another cell size is another picture: {first} and {other}"
    );
    assert_eq!(held.rastered(), 2, "made again at the cell it is drawn at");
}

#[test]
fn forget_gives_back_the_pictures_the_holder_told_the_terminal_of_and_no_other() {
    let mut held = Held::default();
    let band = kept("band", 4, 2, CELL);
    let light = kept("light", 2, 1, CELL);
    held.hold(&band, |_| Some(Told::Pixels(made(&band))));
    held.hold(&light, |_| Some(Told::Cells));
    held.place(&band, Rect::new(2, 3, 4, 2), None);
    held.place(&light, Rect::new(3, 4, 2, 1), None);
    held.pass();

    let given = written(&held.forget());

    assert_eq!(
        given.matches("a=d").count(),
        1,
        "one picture was sent under an identity, and one image is given back: {given:?}"
    );
    assert!(
        held.forget().is_empty(),
        "and the ask after it holds nothing left to give back"
    );
}

#[test]
fn a_pass_sends_the_pictures_the_frame_stands_and_a_second_pass_sends_nothing() {
    let mut held = Held::default();
    let band = kept("band", 4, 2, CELL);
    let frame = [(band.clone(), Rect::new(2, 3, 4, 2))];

    let sent = written(&stood(&mut held, &frame));

    assert_eq!(
        sent.matches("a=T").count(),
        1,
        "the picture the frame stands is sent once: {sent:?}"
    );
    assert!(
        sent.contains("\x1b[4;3H"),
        "and it is sent at the cells it stands on: {sent:?}"
    );
    assert!(
        stood(&mut held, &frame).is_empty(),
        "a pass whose pictures stood where they stood answers no byte at all"
    );
}

#[test]
fn a_picture_put_on_other_cells_sends_no_pixel_of_it() {
    let mut held = Held::default();
    let band = kept("band", 4, 2, CELL);
    stood(&mut held, &[(band.clone(), Rect::new(2, 3, 4, 2))]);

    let sent = written(&stood(&mut held, &[(band, Rect::new(6, 5, 4, 2))]));

    assert!(
        !sent.contains("a=T"),
        "the terminal already holds the picture, so no pixel of it travels: {sent:?}"
    );
    assert_eq!(
        sent.matches("a=p").count(),
        1,
        "and the image it holds is put on the cells it stands on now: {sent:?}"
    );
    assert!(
        sent.contains("\x1b[6;7H"),
        "at those cells, which are the ones the frame gave it: {sent:?}"
    );
}

#[test]
fn a_picture_at_another_cell_size_or_another_size_is_another_picture() {
    let mut held = Held::default();
    let band = kept("band", 4, 2, CELL);
    let cells = Rect::new(2, 3, 4, 2);
    stood(&mut held, &[(band.clone(), cells)]);

    let sent = written(&stood(
        &mut held,
        &[(kept("band", 4, 2, CellSize::new(20, 40)), cells)],
    ));
    assert_eq!(
        sent.matches("a=T").count(),
        1,
        "the same picture drawn at another cell size is a picture the terminal does not hold, so \
         it is sent: {sent:?}"
    );

    let sent = written(&stood(&mut held, &[(kept("band", 6, 2, CELL), cells)]));
    assert_eq!(
        sent.matches("a=T").count(),
        1,
        "and so is the same picture at other cells: {sent:?}"
    );
    assert!(
        held.rastered() >= 3,
        "the two pictures at other sizes were made for the first time: {}",
        held.rastered()
    );
}

#[test]
fn forget_gives_back_each_picture_it_holds_and_none_after() {
    let mut held = Held::default();
    let band = kept("band", 4, 2, CELL);
    let light = kept("light", 2, 1, CELL);
    stood(
        &mut held,
        &[
            (band.clone(), Rect::new(2, 3, 4, 2)),
            (light.clone(), Rect::new(3, 4, 2, 1)),
        ],
    );

    let given = written(&held.forget());

    assert_eq!(
        given.matches("a=d").count(),
        2,
        "every picture the terminal holds is given back, one delete each: {given:?}"
    );
    assert!(
        held.forget().is_empty(),
        "and the second ask holds nothing to give back"
    );
    let again = written(&stood(&mut held, &[(band, Rect::new(2, 3, 4, 2))]));
    assert_eq!(
        again.matches("a=T").count(),
        1,
        "so a picture the frame stands again travels again: {again:?}"
    );
}

#[test]
fn a_picture_the_frame_no_longer_stands_is_given_back_before_the_ones_it_does() {
    let mut held = Held::default();
    let band = kept("band", 4, 2, CELL);
    let light = kept("light", 2, 1, CELL);
    let both = [
        (band.clone(), Rect::new(2, 3, 4, 2)),
        (light, Rect::new(3, 4, 2, 1)),
    ];
    stood(&mut held, &both);

    let sent = written(&stood(&mut held, &[(band, Rect::new(2, 3, 4, 2))]));

    assert_eq!(
        sent.matches("a=d").count(),
        1,
        "the picture the frame left is given back once: {sent:?}"
    );
    assert!(
        !sent.contains("a=T"),
        "and the one it still stands is not sent again: {sent:?}"
    );
}

#[test]
fn a_picture_held_after_another_stands_over_it() {
    let mut held = Held::default();
    let band = kept("band", 4, 2, CELL);
    let light = kept("light", 2, 1, CELL);
    let sent = written(&stood(
        &mut held,
        &[
            (band, Rect::new(2, 3, 4, 2)),
            (light, Rect::new(3, 4, 2, 1)),
        ],
    ));

    let ids: Vec<u32> = sent
        .match_indices("a=T,")
        .map(|(at, _)| {
            sent[at..]
                .split(",i=")
                .nth(1)
                .and_then(|rest| rest.split(',').next())
                .and_then(|id| id.parse().ok())
                .expect("an identity on every picture sent")
        })
        .collect();
    assert_eq!(
        ids.len(),
        2,
        "each picture is sent under an identity: {sent:?}"
    );
    assert!(
        ids[1] > ids[0],
        "two images at the frame's one depth stand in the order of their identities, so the one \
         held after stands over the one held before: {ids:?}"
    );

    let twice = written(&stood(
        &mut Held::default(),
        &[
            (kept("band", 4, 2, CELL), Rect::new(2, 3, 4, 2)),
            (kept("light", 2, 1, CELL), Rect::new(3, 4, 2, 1)),
        ],
    ));
    assert_ne!(
        twice, sent,
        "and no two pictures of the terminal's are held under one identity: {twice:?}"
    );
}

#[test]
fn a_picture_the_terminal_already_holds_is_no_image_made_again() {
    let mut held = Held::default();
    let band = kept("band", 4, 2, CELL);
    let frame = [(band, Rect::new(2, 3, 4, 2))];

    stood(&mut held, &frame);
    stood(&mut held, &frame);

    assert_eq!(
        (held.rastered(), held.sent()),
        (1, 1),
        "the picture is made and sent once, and the passes after it neither make nor send it"
    );
    let placed = stood(&mut held, &frame);
    assert!(
        placed.is_empty(),
        "and a picture that stood where it stood answers no byte: {placed:?}"
    );
}

#[test]
fn no_byte_a_picture_is_sent_or_put_with_asks_the_terminal_a_question() {
    let mut held = Held::default();
    let band = kept("band", 4, 2, CELL);
    stood(&mut held, &[(band.clone(), Rect::new(2, 3, 4, 2))]);
    let sent = written(&stood(&mut held, &[(band, Rect::new(3, 3, 4, 2))]));

    for command in sent.split("\u{1b}_G").skip(1) {
        let head = command.split(';').next().unwrap_or_default();
        assert!(
            head.contains("q=2"),
            "an answer to a picture's command is read as the reader's next keystroke: {head:?}"
        );
        assert!(
            head.contains("C=1"),
            "a picture taller than the screen is no picture the terminal scrolls: {head:?}"
        );
    }
    assert!(
        sent.contains("a=p"),
        "and a picture put on other cells is the one command the frame makes of a move: {sent:?}"
    );
}

#[test]
fn every_picture_is_placed_under_the_depth_a_cells_own_background_cannot_cover() {
    let mut held = Held::default();
    let sent = written(&stood(
        &mut held,
        &[(kept("band", 4, 2, CELL), Rect::new(2, 3, 4, 2))],
    ));

    let depth: i64 = sent
        .split_once("z=")
        .and_then(|(_, rest)| rest.split(',').next())
        .and_then(|value| value.parse().ok())
        .expect("a depth on the ground the frame places");
    assert!(
        depth < -1_073_741_824,
        "a picture is placed below the depth at which a terminal draws an image under a cell that \
         carries a background, and a seam's edge ink is one such cell: {depth}"
    );
}
