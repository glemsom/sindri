use std::any::Any;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use base64::Engine;
use ratatui::layout::Rect;

use crate::graphics::{CellSize, Footprint};

/// An identity is the terminal's own name for an image: one launch numbers its pictures from
/// `FIRST` and stops at `MOST`, before the range a terminal keeps for itself.
const FIRST: u32 = 1024;
const MOST: u32 = 0x8000_0000;

/// Kitty draws images under cell backgrounds only below `INT32_MIN / 2`. Leave room above
/// the planes for pictures, so replacing a plane cannot cover a retained picture.
const PLACEMENT: u32 = 1;
const DEPTH: i64 = i32::MIN as i64 / 2 - 2;

/// The protocol bounds the encoded command, and four base64 characters carry three bytes: `RAW`
/// is the bytes one chunk carries.
const CHUNK: usize = 4096;
pub(crate) const RAW: usize = CHUNK / 4 * 3;

static NEXT: AtomicU32 = AtomicU32::new(FIRST);

pub trait Material: Any {
    fn same(&self, other: &dyn Material) -> bool;
}

impl<T: Any + PartialEq> Material for T {
    fn same(&self, other: &dyn Material) -> bool {
        (other as &dyn Any)
            .downcast_ref::<T>()
            .is_some_and(|other| other == self)
    }
}

#[derive(Clone)]
pub struct Kept {
    material: Rc<dyn Material>,
    cols: u16,
    rows: u16,
    cell: CellSize,
    depth: i64,
}

impl Kept {
    pub fn of(material: impl Material, cols: u16, rows: u16, cell: CellSize) -> Kept {
        Kept {
            material: Rc::new(material),
            cols,
            rows,
            cell,
            depth: DEPTH,
        }
    }

    pub(crate) fn over_planes(mut self) -> Self {
        self.depth = DEPTH + 1;
        self
    }

    fn same(&self, other: &Kept) -> bool {
        (self.cols, self.rows, self.cell, self.depth)
            == (other.cols, other.rows, other.cell, other.depth)
            && self.material.same(other.material.as_ref())
    }

    fn whole(&self) -> image::math::Rect {
        let (width, height) = Footprint::new(self.cols, self.rows).pixels(self.cell);
        image::math::Rect {
            x: 0,
            y: 0,
            width,
            height,
        }
    }
}

type Stood = (Rect, Option<image::math::Rect>);

#[derive(Clone)]
struct Place {
    kept: Kept,
    id: u32,
    speech: Speech,
    now: Option<Stood>,
}

#[derive(Clone)]
enum Speech {
    Sent {
        pixels: Option<image::RgbaImage>,
        told: Option<Stood>,
    },
    Cells,
}

#[derive(Clone)]
pub enum Told {
    Pixels(image::RgbaImage),
    Cells,
}

#[derive(Clone, Default)]
pub struct Held {
    places: Vec<Place>,
    frame: Vec<u32>,
    sent: usize,
    rastered: usize,
}

impl Held {
    pub fn hold(&mut self, kept: &Kept, make: impl FnOnce(u32) -> Option<Told>) {
        if self.places.iter().any(|place| place.kept.same(kept)) {
            return;
        }
        let id = identity();
        let Some(told) = make(id) else {
            return;
        };
        self.rastered += 1;
        let speech = match told {
            Told::Pixels(pixels) => Speech::Sent {
                pixels: Some(pixels),
                told: None,
            },
            Told::Cells => Speech::Cells,
        };
        self.places.push(Place {
            kept: kept.clone(),
            id,
            speech,
            now: None,
        });
    }

    pub fn place(
        &mut self,
        kept: &Kept,
        cells: Rect,
        shows: Option<image::math::Rect>,
    ) -> Option<u32> {
        let place = self.places.iter_mut().find(|place| place.kept.same(kept))?;
        place.now = Some((cells, shows));
        if !self.frame.contains(&place.id) {
            self.frame.push(place.id);
        }
        Some(place.id)
    }

    /// The bytes for one pass, in the order the terminal must apply them: a picture the frame no
    /// longer stands is given back before any transmission or placement.
    pub fn pass(&mut self) -> Vec<u8> {
        let mut sent = Vec::new();
        for place in &self.places {
            let Speech::Sent { told, .. } = &place.speech else {
                continue;
            };
            if place.now.is_none() && told.is_some() {
                sent.extend(given(place.id));
            }
        }
        self.places.retain(|place| place.now.is_some());
        let mut images = 0;
        for id in std::mem::take(&mut self.frame) {
            let Some(place) = self.places.iter_mut().find(|place| place.id == id) else {
                continue;
            };
            let Some(stood) = place.now.take() else {
                continue;
            };
            let window = stood.1.unwrap_or_else(|| place.kept.whole());
            let Speech::Sent { pixels, told } = &mut place.speech else {
                continue;
            };
            match pixels.take() {
                Some(pixels) => {
                    sent.extend(upload(id, stood.0, window, &pixels, place.kept.depth));
                    images += 1;
                }
                None if *told != Some(stood) => {
                    sent.extend(placed(id, stood.0, window, place.kept.depth))
                }
                None => {}
            }
            *told = Some(stood);
        }
        self.sent += images;
        sent
    }

    pub fn forget(&mut self) -> Vec<u8> {
        self.frame.clear();
        std::mem::take(&mut self.places)
            .into_iter()
            .filter(|place| matches!(place.speech, Speech::Sent { told: Some(_), .. }))
            .flat_map(|place| given(place.id))
            .collect()
    }

    pub fn sent(&self) -> usize {
        self.sent
    }

    pub fn rastered(&self) -> usize {
        self.rastered
    }
}

/// `d=A` frees every placement and every stored image at once, and `q=2` leaves no reply.
pub fn give_back() -> Vec<u8> {
    b"\x1b_Ga=d,d=A,q=2\x1b\\".to_vec()
}

fn identity() -> u32 {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    assert!(id < MOST, "picture identities exhausted");
    id
}

/// `C=1` keeps a tall placement from scrolling, and `q=2` leaves no reply to be read as the
/// reader's next keystroke.
fn head(action: &str, id: u32, cells: Rect, window: image::math::Rect, depth: i64) -> String {
    format!(
        "a={action},i={id},p={PLACEMENT},q=2,z={depth},C=1,c={},r={},x={},y={},w={},h={}",
        cells.width, cells.height, window.x, window.y, window.width, window.height
    )
}

fn upload(
    id: u32,
    cells: Rect,
    window: image::math::Rect,
    pixels: &image::RgbaImage,
    depth: i64,
) -> Vec<u8> {
    let head = head("T,f=100", id, cells, window, depth);
    let mut sent = format!("\x1b7\x1b[{};{}H", cells.y + 1, cells.x + 1).into_bytes();
    transmit(&mut sent, &head, &encoded(pixels));
    sent.extend_from_slice(b"\x1b8");
    sent
}

fn placed(id: u32, cells: Rect, window: image::math::Rect, depth: i64) -> Vec<u8> {
    let mut sent = format!("\x1b7\x1b[{};{}H", cells.y + 1, cells.x + 1).into_bytes();
    sent.extend_from_slice(
        format!("\x1b_G{}\x1b\\", head("p", id, cells, window, depth)).as_bytes(),
    );
    sent.extend_from_slice(b"\x1b8");
    sent
}

/// `d=I` gives a picture back by its identity and frees the image the terminal stores for it.
fn given(id: u32) -> Vec<u8> {
    format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\").into_bytes()
}

/// Writing to an in-memory buffer cannot fail, and a picture a frame holds is inside PNG's bounds.
fn encoded(pixels: &image::RgbaImage) -> String {
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(pixels.clone())
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a picture in memory encodes as a PNG");
    base64::engine::general_purpose::STANDARD.encode(png)
}

/// The first chunk carries the head; each chunk after it says only whether another follows.
fn transmit(sent: &mut Vec<u8>, head: &str, encoded: &str) {
    for (index, chunk) in encoded.as_bytes().chunks(CHUNK).enumerate() {
        let more = usize::from((index + 1) * CHUNK < encoded.len());
        match index {
            0 => sent.extend_from_slice(format!("\x1b_G{head},m={more};").as_bytes()),
            _ => sent.extend_from_slice(format!("\x1b_Gm={more};").as_bytes()),
        }
        sent.extend_from_slice(chunk);
        sent.extend_from_slice(b"\x1b\\");
    }
}

#[cfg(test)]
mod tests;
