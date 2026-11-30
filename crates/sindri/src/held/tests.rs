use ratatui::layout::Rect;

use super::*;
use crate::graphics::CellSize;
use crate::pulse::Turning;

const CELL: CellSize = CellSize::NOMINAL;

fn kept(source: &'static str, cols: u16, rows: u16, cell: CellSize) -> Kept {
    Kept::of(source, cols, rows, cell)
}

fn made(picture: &Kept) -> image::RgbaImage {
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
fn stood(held: &mut Held, frame: &[(Kept, Rect)]) -> Vec<u8> {
    for (picture, cells) in frame {
        held.hold(picture, |_| {
            Some(Told::Pixels(Pixels::Still(made(picture))))
        });
        held.place(picture, *cells, None);
    }
    held.pass()
}

/// One pass of a frame that stands one picture on these cells and leaves it at this motion.
fn turned(held: &mut Held, picture: &Kept, cells: Rect, motion: Motion) -> Vec<u8> {
    held.hold(picture, |_| Some(Told::Pixels(frame(picture, motion))));
    held.place(picture, cells, None);
    held.turn(picture, motion);
    held.pass()
}

/// The pixels a picture is held as at this motion: the one image, or the image and a frame past it
/// dimmed all over.
fn frame(picture: &Kept, motion: Motion) -> Pixels {
    let root = made(picture);
    match motion {
        Motion::Still => Pixels::Still(root),
        Motion::Turning(_) => {
            let mut dimmed = root.clone();
            for pixel in dimmed.pixels_mut() {
                pixel.0[0] = pixel.0[0].saturating_sub(4);
            }
            Pixels::Turning(root, vec![dimmed])
        }
    }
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
    held.hold(&band, |_| Some(Told::Pixels(Pixels::Still(made(&band)))));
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
fn a_picture_over_planes_keeps_its_depth_when_uploaded_and_moved() {
    let mut held = Held::default();
    let band = kept("band", 4, 4, CELL);
    let face = kept("face", 4, 2, CELL).over_planes();
    let depth = |sent: &str| {
        sent.split_once(",z=")
            .and_then(|(_, rest)| rest.split(',').next())
            .unwrap()
            .parse::<i64>()
            .unwrap()
    };
    let band_depth = depth(&written(&stood(
        &mut held,
        &[(band.clone(), Rect::new(0, 0, 4, 4))],
    )));
    let uploaded = written(&stood(
        &mut held,
        &[
            (band.clone(), Rect::new(0, 0, 4, 4)),
            (face.clone(), Rect::new(0, 0, 4, 2)),
        ],
    ));
    let face_depth = depth(&uploaded);
    assert!(face_depth > band_depth);
    assert!(face_depth < i64::from(i32::MIN) / 2);

    let moved = written(&stood(
        &mut held,
        &[(band, Rect::new(0, 0, 4, 4)), (face, Rect::new(1, 0, 4, 2))],
    ));
    assert!(moved.contains("a=p"));
    assert!(!moved.contains("a=T"));
    assert_eq!(depth(&moved), face_depth);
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
fn a_picture_is_put_under_the_frames_one_placement_at_the_whole_of_its_pixels() {
    let mut held = Held::default();
    let band = kept("band", 4, 2, CELL);
    let sent = written(&stood(&mut held, &[(band.clone(), Rect::new(2, 3, 4, 2))]));

    let head = sent
        .split_once("_Ga=T,")
        .and_then(|(_, rest)| rest.split(';').next())
        .expect("a head on the picture the frame sends");
    assert!(
        head.contains(&format!("p={PLACEMENT},")),
        "every picture of a frame is put under the frame's one placement, so two of them stand in \
         the order of their identities: {head:?}"
    );
    let depth: i64 = head
        .split_once("z=")
        .and_then(|(_, rest)| rest.split(',').next())
        .and_then(|value| value.parse().ok())
        .expect("a depth on the ground the frame places");
    assert!(
        depth < -1_073_741_824,
        "a picture is placed below the depth at which a terminal draws an image under a cell that \
         carries a background, and a seam's edge ink is one such cell: {depth}"
    );
    let whole = format!(
        "x=0,y=0,w={},h={}",
        4 * band.cell.width(),
        2 * band.cell.height()
    );
    assert!(
        head.contains(&whole),
        "and a frame that names no window of it shows the whole of its pixels: {head:?}"
    );
}

#[test]
fn a_picture_is_sent_with_the_frames_it_is_turned_through_and_told_its_loop_once() {
    let mut held = Held::default();
    let face = kept("face", 4, 2, CELL);
    let cells = Rect::new(2, 3, 4, 2);
    let flight = Motion::Turning(Some(Turning::FLIGHT));

    let sent = written(&turned(&mut held, &face, cells, flight));

    assert_eq!(
        sent.matches("a=T").count(),
        1,
        "the picture is sent once, however many frames it is turned through: {sent:?}"
    );
    assert_eq!(
        sent.matches("a=f").count(),
        1,
        "and the frame past the root travels as frame data composed onto it: {sent:?}"
    );
    assert_eq!(
        sent.matches("a=a").count(),
        3,
        "one gap for each of the two frames the terminal keeps, and the run that spends them: \
         {sent:?}"
    );
    for frame in 1..=2 {
        assert!(
            sent.contains(&format!("r={frame},z={}", Turning::FLIGHT.gap_ms())),
            "each frame the terminal keeps is told the gap the motion is in: {sent:?}"
        );
    }
    assert!(
        turned(&mut held, &face, cells, flight).is_empty(),
        "and a pass whose picture stood where it stood and turned at the loop it was told answers \
         no byte at all"
    );
}

#[test]
fn a_picture_held_still_is_one_image_and_is_told_no_loop() {
    let mut held = Held::default();
    let face = kept("face", 4, 2, CELL);

    let sent = written(&turned(
        &mut held,
        &face,
        Rect::new(2, 3, 4, 2),
        Motion::Still,
    ));

    assert_eq!(
        sent.matches("a=T").count(),
        1,
        "a picture the terminal turns nothing of is the one image it is: {sent:?}"
    );
    assert!(
        !sent.contains("a=f") && !sent.contains("a=a"),
        "and neither frame data nor a loop travels with it: {sent:?}"
    );
}

#[test]
fn a_picture_that_stopped_turning_is_told_to_hold_its_frame_and_sends_no_pixel() {
    let mut held = Held::default();
    let face = kept("face", 4, 2, CELL);
    let cells = Rect::new(2, 3, 4, 2);
    turned(
        &mut held,
        &face,
        cells,
        Motion::Turning(Some(Turning::FLIGHT)),
    );

    let sent = written(&turned(&mut held, &face, cells, Motion::Turning(None)));

    assert_eq!(
        sent.matches("a=a").count(),
        1,
        "a picture whose turning stopped is told one thing: {sent:?}"
    );
    assert!(
        sent.contains("s=1"),
        "that it holds the frame it is on: {sent:?}"
    );
    assert!(
        !sent.contains("a=T") && !sent.contains("a=f") && !sent.contains("a=p"),
        "and it neither travels again nor is placed again where it stood: {sent:?}"
    );
}

#[test]
fn a_picture_held_turning_is_given_back_with_every_other_it_holds() {
    let mut held = Held::default();
    let face = kept("face", 4, 2, CELL);
    let band = kept("band", 4, 4, CELL);
    held.hold(&face, |_| {
        Some(Told::Pixels(frame(&face, Motion::Turning(None))))
    });
    held.turn(&face, Motion::Turning(Some(Turning::FLIGHT)));
    stood(
        &mut held,
        &[(face, Rect::new(2, 3, 4, 2)), (band, Rect::new(0, 0, 4, 4))],
    );

    let given = written(&held.forget());

    assert_eq!(
        given.matches("a=d").count(),
        2,
        "the picture the terminal was sent, and the one it was turned through, are given back \
         together: {given:?}"
    );
    assert!(held.forget().is_empty(), "and none is held after");
}

#[test]
fn the_frames_and_turning_of_a_picture_are_asked_under_an_identity_no_picture_is_held_by() {
    let asked = written(&frames_asked());

    assert!(
        asked.contains("e=f,c=1,X=1") && asked.contains("e=a"),
        "the two features asked for are the frames a picture is kept in and the animation of \
         them: {asked:?}"
    );
    assert_eq!(
        asked.matches(&format!("i={ASKED}")).count(),
        2,
        "and both are asked under one identity, which no picture a frame stands is ever held by: \
         {asked:?}"
    );
}

#[test]
fn a_loop_that_flashes_is_turned_by_its_own_cycles_and_left_standing() {
    let mut held = Held::default();
    let face = kept("face", 4, 2, CELL);

    let sent = written(&turned(
        &mut held,
        &face,
        Rect::new(2, 3, 4, 2),
        Motion::Turning(Some(Turning::FLASH)),
    ));

    assert!(
        sent.contains(&format!("z={}", Turning::FLASH.gap_ms())),
        "a failed run's picture turns at the gap it flashes in: {sent:?}"
    );
    assert!(
        sent.contains("s=3,v=2"),
        "and the terminal is told to turn it two cycles and then leave it standing: {sent:?}"
    );
}
