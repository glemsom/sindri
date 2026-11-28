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
        held.hold(picture, || Some(made(picture)));
        held.place(picture, *cells, None);
    }
    held.pass()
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
