use std::sync::atomic::{AtomicU32, Ordering};

use base64::Engine;
use ratatui::layout::Rect;

use crate::graphics::CellSize;

/// The first identity a picture is held under, and the one past the last: an identity is the
/// terminal's own name for an image, so one launch numbers its pictures from the same place and
/// stops before the range a terminal keeps for itself.
const FIRST: u32 = 1024;
const MOST: u32 = 0x8000_0000;

/// The identity every picture is placed under, and the depth it is placed at. Kitty draws an image
/// under a cell that carries a background only below `INT32_MIN / 2`, and a seam's edge ink is one
/// such cell; two images at the frame's one depth stand in the order of their identities.
pub(crate) const PLACEMENT: u32 = 1;
pub(crate) const DEPTH: i64 = i32::MIN as i64 / 2 - 1;

/// The most a chunk of a picture carries, and the one chunk no more follows.
const CHUNK: usize = 4096;

static NEXT: AtomicU32 = AtomicU32::new(FIRST);

/// A picture the terminal keeps: what it was made from, the cells it takes, and the cell it was
/// drawn at. Two of them are one picture to the terminal when all three are the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept<K> {
    key: K,
    cols: u16,
    rows: u16,
    cell: CellSize,
}

impl<K> Kept<K> {
    pub fn of(key: K, cols: u16, rows: u16, cell: CellSize) -> Kept<K> {
        Kept {
            key,
            cols,
            rows,
            cell,
        }
    }

    /// The whole of the picture's pixels, on the ground it is placed at.
    fn whole(&self) -> image::math::Rect {
        image::math::Rect {
            x: 0,
            y: 0,
            width: u32::from(self.cols) * self.cell.width(),
            height: u32::from(self.rows) * self.cell.height(),
        }
    }
}

/// The cells a picture stands on and the pixels of it they show.
type Stood = (Rect, Option<image::math::Rect>);

#[derive(Clone)]
struct Place<K> {
    kept: Kept<K>,
    id: u32,
    speech: Speech,
    now: Option<Stood>,
}

/// How the terminal is told of a picture: by the holder, as the pixels it sends until they are sent,
/// or by the client itself, where the frame's own cells speak for it and the holder only keeps it.
#[derive(Clone)]
enum Speech {
    Sent {
        pixels: Option<image::RgbaImage>,
        told: Option<Stood>,
    },
    Cells,
}

/// What a client brings a picture the holder is to keep: the pixels the terminal is sent as the
/// image it holds, or the fact that the client tells the terminal of it in the frame's own cells.
#[derive(Clone)]
pub enum Told {
    Pixels(image::RgbaImage),
    Cells,
}

/// What a terminal keeps: the pictures it holds, sent once under an identity of their own and put
/// on the cells they stand on with no pixel travelling, and the order one frame's bytes go in.
#[derive(Clone)]
pub struct Held<K> {
    places: Vec<Place<K>>,
    frame: Vec<u32>,
    sent: usize,
    rastered: usize,
}

impl<K> Default for Held<K> {
    fn default() -> Held<K> {
        Held {
            places: Vec::new(),
            frame: Vec::new(),
            sent: 0,
            rastered: 0,
        }
    }
}

impl<K: Clone + PartialEq> Held<K> {
    /// Holds the picture at the size it is drawn for, sending its pixels only where the terminal
    /// holds none for it: a picture the terminal already keeps is no image made again. `make` is
    /// handed the identity it is held under, and answers what the terminal is told of it.
    pub fn hold(&mut self, kept: &Kept<K>, make: impl FnOnce(u32) -> Option<Told>) {
        if self.places.iter().any(|place| place.kept == *kept) {
            return;
        }
        let id = identity();
        let Some(told) = make(id) else {
            return;
        };
        self.rastered += 1;
        self.places.push(Place {
            kept: kept.clone(),
            id,
            speech: match told {
                Told::Pixels(pixels) => Speech::Sent {
                    pixels: Some(pixels),
                    told: None,
                },
                Told::Cells => Speech::Cells,
            },
            now: None,
        });
    }

    /// Stands the picture on the cells the frame gives it, showing the window of its pixels they
    /// are read through, or the whole of it: answers the identity it stands under, which a client
    /// that tells the terminal of its picture itself names in the frame's own cells.
    pub fn place(
        &mut self,
        kept: &Kept<K>,
        cells: Rect,
        shows: Option<image::math::Rect>,
    ) -> Option<u32> {
        let place = self.places.iter_mut().find(|place| place.kept == *kept)?;
        place.now = Some((cells, shows));
        if !self.frame.contains(&place.id) {
            self.frame.push(place.id);
        }
        Some(place.id)
    }

    /// The bytes that bring the terminal up to date for one pass, in the order it must apply
    /// them: a picture the frame no longer stands given back first, then a transmission or a bare
    /// placement for each picture in the frame's own order.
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
                    sent.extend(upload(id, stood.0, window, &pixels));
                    images += 1;
                }
                None if *told != Some(stood) => sent.extend(placed(id, stood.0, window)),
                None => {}
            }
            *told = Some(stood);
        }
        self.sent += images;
        sent
    }

    /// The bytes that give back every picture the terminal holds, and none held after.
    pub fn forget(&mut self) -> Vec<u8> {
        self.frame.clear();
        std::mem::take(&mut self.places)
            .into_iter()
            .filter(|place| matches!(place.speech, Speech::Sent { told: Some(_), .. }))
            .flat_map(|place| given(place.id))
            .collect()
    }

    /// The pictures the terminal was sent, and the images made for them.
    pub fn sent(&self) -> usize {
        self.sent
    }

    pub fn rastered(&self) -> usize {
        self.rastered
    }
}

/// The bytes that give every picture any terminal holds back, for a way out with no account of
/// them to ask: no placement is left standing and no image is left stored.
pub fn give_back() -> Vec<u8> {
    b"\x1b_Ga=d,d=A,q=2\x1b\\".to_vec()
}

fn identity() -> u32 {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    assert!(id < MOST, "picture identities exhausted");
    id
}

/// The head a picture is sent and put under: its identity, the frame's placement and depth, the
/// cells it takes, and the window of its pixels they show. `C=1` keeps a tall placement from
/// scrolling, and `q=2` leaves no reply to read as the reader's next keystroke.
fn head(action: &str, id: u32, cells: Rect, window: image::math::Rect) -> String {
    format!(
        "a={action},i={id},p={PLACEMENT},q=2,z={DEPTH},C=1,c={},r={},x={},y={},w={},h={}",
        cells.width, cells.height, window.x, window.y, window.width, window.height
    )
}

/// One picture sent as the image a terminal keeps: its pixels as a PNG, in the chunks the protocol
/// allows, under its identity and at the cells it stands on.
fn upload(id: u32, cells: Rect, window: image::math::Rect, pixels: &image::RgbaImage) -> Vec<u8> {
    let head = head("T,f=100", id, cells, window);
    let mut sent = format!("\x1b7\x1b[{};{}H", cells.y + 1, cells.x + 1).into_bytes();
    transmit(&mut sent, &head, &encoded(pixels));
    sent.extend_from_slice(b"\x1b8");
    sent
}

/// The image the terminal already holds, put on the cells it stands on now: no byte of it is sent
/// again, and the placement it is put under is the one it was held by.
fn placed(id: u32, cells: Rect, window: image::math::Rect) -> Vec<u8> {
    let mut sent = format!("\x1b7\x1b[{};{}H", cells.y + 1, cells.x + 1).into_bytes();
    sent.extend_from_slice(format!("\x1b_G{}\x1b\\", head("p", id, cells, window)).as_bytes());
    sent.extend_from_slice(b"\x1b8");
    sent
}

/// The bytes that give a picture back by the identity it was held under, and free the image the
/// terminal stores for it, because a picture the frame no longer stands is never put back under
/// that identity.
fn given(id: u32) -> Vec<u8> {
    format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\").into_bytes()
}

/// The pixels as a PNG in base64: the encoder writes into a buffer in memory, and a picture a
/// frame holds is inside the format's bounds, so no step here can fail.
pub(crate) fn encoded(pixels: &image::RgbaImage) -> String {
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(pixels.clone())
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a picture in memory encodes as a PNG");
    base64::engine::general_purpose::STANDARD.encode(png)
}

/// One image, in the chunks the protocol allows: the first chunk carries the head, and each chunk
/// after it says only whether another follows.
pub(crate) fn transmit(sent: &mut Vec<u8>, head: &str, encoded: &str) {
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
