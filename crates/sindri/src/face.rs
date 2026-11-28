use ratatui::layout::Rect;

use crate::graphics::CellSize;
use crate::held::{Held, Kept, Motion, Pixels, Told};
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

/// The light each frame past the root is drawn in, in the order the terminal turns them.
const BREATH: [f32; 3] = [0.8, 0.6, 0.8];

/// The frames the face is turned through past the picture as it is carried, each one composed onto
/// it in the overwrite mode.
pub fn frames(root: &image::RgbaImage) -> Vec<image::RgbaImage> {
    let mut frames = Vec::with_capacity(BREATH.len());
    for light in BREATH {
        let mut frame = root.clone();
        for pixel in frame.pixels_mut() {
            for channel in &mut pixel.0[..3] {
                *channel = (f32::from(*channel) * light).round() as u8;
            }
        }
        frames.push(frame);
    }
    frames
}

/// The face one frame asks the terminal for: the picture, the cells it stands on, and the motion.
#[derive(Clone, Debug)]
pub struct Face {
    picture: Picture,
    area: Rect,
    cell: CellSize,
    motion: Motion,
}

impl Face {
    pub fn new(picture: Picture, area: Rect, cell: CellSize, motion: Motion) -> Face {
        Face {
            picture,
            area,
            cell,
            motion,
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

    pub fn motion(&self) -> Motion {
        self.motion
    }

    /// Holds the face's picture at the size it is drawn for, puts it on the cells it stands on and
    /// leaves it turning at the loop the frame asks for, through the terminal's own account of what
    /// it keeps.
    pub fn stand(&self, held: &mut Held) {
        let cells = self.picture.cells();
        let kept = Kept::of(
            self.picture.source().to_owned(),
            cells.cols(),
            cells.rows(),
            self.cell,
        );
        held.hold(&kept, |_| self.pixels().map(Told::Pixels));
        held.place(&kept, self.area, None);
        held.turn(&kept, self.motion);
    }

    /// The pixels the face is held as: the picture as it is carried where the terminal turns
    /// nothing, and the frames past it where the motion turns them.
    fn pixels(&self) -> Option<Pixels> {
        let root = self.picture.rasterise(self.cell)?;
        Some(match self.motion {
            Motion::Still => Pixels::Still(root),
            Motion::Turning(_) => {
                let past = frames(&root);
                Pixels::Turning(root, past)
            }
        })
    }
}
