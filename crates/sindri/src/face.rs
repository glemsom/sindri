use ratatui::layout::Rect;

use crate::graphics::CellSize;
use crate::held::{Held, Kept, Told};
use crate::picture::{Picture, Surface};

const FACE_PNG: &[u8] = include_bytes!("../face.png");

const SOURCE: &str = "face.png";

pub const CAP: u16 = 12;

pub fn over_rail(cols: u16, surface: &Surface) -> Option<Picture> {
    match surface.draws() {
        true => surface
            .clone()
            .across(cols)
            .band(CAP)
            .carried(SOURCE, FACE_PNG)
            .ok(),
        false => None,
    }
}

/// The face one frame asks the terminal for: the picture and the cells it stands on.
#[derive(Clone, Debug)]
pub struct Face {
    picture: Picture,
    area: Rect,
    cell: CellSize,
}

impl Face {
    pub fn new(picture: Picture, area: Rect, cell: CellSize) -> Face {
        Face {
            picture,
            area,
            cell,
        }
    }

    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    pub fn area(&self) -> Rect {
        self.area
    }

    pub fn cell(&self) -> CellSize {
        self.cell
    }

    /// Holds the face's picture at the size it is drawn for and puts it on the cells it stands on,
    /// through the terminal's own account of what it keeps.
    pub fn stand(&self, held: &mut Held) {
        let cells = self.picture.cells();
        let kept = Kept::of(
            self.picture.source().to_owned(),
            cells.cols(),
            cells.rows(),
            self.cell,
        )
        .over_planes();
        held.hold(&kept, |_| {
            self.picture.rasterise(self.cell).map(Told::Pixels)
        });
        held.place(&kept, self.area, None);
    }
}
