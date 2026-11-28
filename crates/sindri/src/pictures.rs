use std::fmt::Write as _;

use base64::Engine;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::graphics::{CellSize, Footprint};
use crate::held::{Held, Kept, Told};
use crate::picture::Picture;

/// The glyph a terminal reads a picture out of, one cell of it at a time.
pub const PLACEHOLDER: char = '\u{10EEEE}';

/// The most raw bytes a chunk of a picture carries: the protocol's own bound is on the encoded
/// command, and four characters carry three bytes.
const CHUNK: usize = 4096 / 4 * 3;

/// The pictures the frame draws in the terminal's own cells, and the holder that keeps what the
/// terminal holds of them: a picture is sent under an identity once, and every frame after it is the
/// cells it stands on and no byte at all.
#[derive(Clone, Default)]
pub struct Pictures {
    cell: Option<CellSize>,
    held: Held<String>,
}

impl Pictures {
    pub fn none() -> Pictures {
        Pictures::default()
    }

    pub fn kitty(cell: CellSize) -> Pictures {
        Pictures {
            cell: Some(cell),
            held: Held::default(),
        }
    }

    pub fn cell(&self) -> Option<CellSize> {
        self.cell
    }

    /// The same client at another cell size, keeping what it holds: a picture drawn at another cell
    /// is another picture, sent under an identity of its own and made from its pixels again.
    pub fn celled(mut self, cell: CellSize) -> Pictures {
        if self.draws() {
            self.cell = Some(cell);
        }
        self
    }

    pub fn draws(&self) -> bool {
        self.cell.is_some()
    }

    /// The pictures the frame has made into pixels, one raster pass each.
    pub fn rastered(&self) -> usize {
        self.held.rastered()
    }

    /// Draws the picture over the cells of `shown`: every cell of it is a placeholder the terminal
    /// reads the image out of, and the image itself travels the first time the frame stands it.
    pub fn place(&mut self, picture: &Picture, cell: CellSize, shown: Rect, buffer: &mut Buffer) {
        if self.cell.is_none() {
            return;
        }
        let cells = picture.cells();
        let kept = Kept::of(picture.source().to_owned(), cells.cols(), cells.rows(), cell);
        let mut said = String::new();
        self.held.hold(&kept, |id| {
            let pixels = picture.rasterise(cell)?;
            said = sent(id, &pixels);
            Some(Told::Cells)
        });
        let Some(id) = self.held.place(&kept, shown, None) else {
            return;
        };
        place(id, cells, shown, &said, buffer);
    }

    /// The frame's pass: a picture no row of this frame stood is the holder's to drop, and the
    /// terminal is told nothing of it, because a picture the frame speaks in cells says where it
    /// stands in the cells themselves.
    pub fn pass(&mut self) {
        self.held.pass();
    }
}

impl std::fmt::Debug for Pictures {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Pictures")
            .field("draws", &self.draws())
            .field("rastered", &self.rastered())
            .finish()
    }
}

/// The picture as the terminal's own placeholders: the first cell of every row carries that row's
/// glyphs and the moves that put them where they stand, and the transmission of the image rides on
/// the first row the first time the frame stands the picture.
fn place(id: u32, cells: Footprint, shown: Rect, sent: &str, buffer: &mut Buffer) {
    let [extra, red, green, blue] = id.to_be_bytes();
    let ink = format!("\x1b[38;2;{red};{green};{blue}m");
    let width = shown.width.min(cells.cols());
    let height = shown.height.min(cells.rows());
    for row in 0..height {
        let mut symbol = match row {
            0 => String::from(sent),
            _ => String::new(),
        };
        let _ = write!(
            symbol,
            "\x1b[s{ink}{PLACEHOLDER}{}{}{}",
            mark(row),
            mark(0),
            mark(u16::from(extra)),
        );
        symbol.extend(std::iter::repeat_n(
            PLACEHOLDER,
            usize::from(width.saturating_sub(1)),
        ));
        let _ = write!(
            symbol,
            "\x1b[u\x1b[{}C\x1b[{}B",
            shown.width.saturating_sub(1),
            shown.height.saturating_sub(1),
        );
        for x in 1..width {
            if let Some(cell) = buffer.cell_mut((shown.x + x, shown.y + row)) {
                cell.set_skip(true);
            }
        }
        if let Some(cell) = buffer.cell_mut((shown.x, shown.y + row)) {
            cell.set_symbol(&symbol);
        }
    }
}

/// The picture sent as the image the terminal keeps under its identity for the placeholders to
/// read: its pixels as they are, in the chunks the protocol allows.
fn sent(id: u32, pixels: &image::RgbaImage) -> String {
    let head = format!(
        "i={id},a=T,U=1,f=32,t=d,s={},v={}",
        pixels.width(),
        pixels.height()
    );
    let raw = pixels.as_raw();
    let mut said = String::new();
    for (index, chunk) in raw.chunks(CHUNK).enumerate() {
        let more = usize::from((index + 1) * CHUNK < raw.len());
        match index {
            0 => said.push_str(&format!("\x1b_Gq=2,{head},m={more};")),
            _ => said.push_str(&format!("\x1b_Gq=2,m={more};")),
        }
        said.push_str(&base64::engine::general_purpose::STANDARD.encode(chunk));
        said.push_str("\x1b\\");
    }
    said
}

/// The mark a placeholder carries the row and the column of its cell in, and the one it names the
/// image by: a cell past the table's end is read as the first.
fn mark(index: u16) -> char {
    MARKS.chars().nth(usize::from(index)).unwrap_or('\u{305}')
}

/// The marks a terminal counts a placeholder's row, column and image out of, in its own order.
const MARKS: &str = concat!(
    "\u{305}\u{30D}\u{30E}\u{310}\u{312}\u{33D}\u{33E}\u{33F}\u{346}\u{34A}\u{34B}\u{34C}\u{350}\u{351}\u{352}\u{357}\u{35B}\u{363}\u{364}\u{365}\u{366}\u{367}\u{368}\u{369}\u{36A}\u{36B}\u{36C}\u{36D}\u{36E}",
    "\u{36F}\u{483}\u{484}\u{485}\u{486}\u{487}\u{592}\u{593}\u{594}\u{595}\u{597}\u{598}\u{599}\u{59C}\u{59D}\u{59E}\u{59F}\u{5A0}\u{5A1}\u{5A8}\u{5A9}\u{5AB}\u{5AC}\u{5AF}\u{5C4}\u{610}\u{611}\u{612}\u{613}",
    "\u{614}\u{615}\u{616}\u{617}\u{657}\u{658}\u{659}\u{65A}\u{65B}\u{65D}\u{65E}\u{6D6}\u{6D7}\u{6D8}\u{6D9}\u{6DA}\u{6DB}\u{6DC}\u{6DF}\u{6E0}\u{6E1}\u{6E2}\u{6E4}\u{6E7}\u{6E8}\u{6EB}\u{6EC}\u{730}\u{732}",
    "\u{733}\u{735}\u{736}\u{73A}\u{73D}\u{73F}\u{740}\u{741}\u{743}\u{745}\u{747}\u{749}\u{74A}\u{7EB}\u{7EC}\u{7ED}\u{7EE}\u{7EF}\u{7F0}\u{7F1}\u{7F3}\u{816}\u{817}\u{818}\u{819}\u{81B}\u{81C}\u{81D}\u{81E}",
    "\u{81F}\u{820}\u{821}\u{822}\u{823}\u{825}\u{826}\u{827}\u{829}\u{82A}\u{82B}\u{82C}\u{82D}\u{951}\u{953}\u{954}\u{F82}\u{F83}\u{F86}\u{F87}\u{135D}\u{135E}\u{135F}\u{17DD}\u{193A}\u{1A17}\u{1A75}\u{1A76}\u{1A77}",
    "\u{1A78}\u{1A79}\u{1A7A}\u{1A7B}\u{1A7C}\u{1B6B}\u{1B6D}\u{1B6E}\u{1B6F}\u{1B70}\u{1B71}\u{1B72}\u{1B73}\u{1CD0}\u{1CD1}\u{1CD2}\u{1CDA}\u{1CDB}\u{1CE0}\u{1DC0}\u{1DC1}\u{1DC3}\u{1DC4}\u{1DC5}\u{1DC6}\u{1DC7}\u{1DC8}\u{1DC9}\u{1DCB}",
    "\u{1DCC}\u{1DD1}\u{1DD2}\u{1DD3}\u{1DD4}\u{1DD5}\u{1DD6}\u{1DD7}\u{1DD8}\u{1DD9}\u{1DDA}\u{1DDB}\u{1DDC}\u{1DDD}\u{1DDE}\u{1DDF}\u{1DE0}\u{1DE1}\u{1DE2}\u{1DE3}\u{1DE4}\u{1DE5}\u{1DE6}\u{1DFE}\u{20D0}\u{20D1}\u{20D4}\u{20D5}\u{20D6}",
    "\u{20D7}\u{20DB}\u{20DC}\u{20E1}\u{20E7}\u{20E9}\u{20F0}\u{2CEF}\u{2CF0}\u{2CF1}\u{2DE0}\u{2DE1}\u{2DE2}\u{2DE3}\u{2DE4}\u{2DE5}\u{2DE6}\u{2DE7}\u{2DE8}\u{2DE9}\u{2DEA}\u{2DEB}\u{2DEC}\u{2DED}\u{2DEE}\u{2DEF}\u{2DF0}\u{2DF1}\u{2DF2}",
    "\u{2DF3}\u{2DF4}\u{2DF5}\u{2DF6}\u{2DF7}\u{2DF8}\u{2DF9}\u{2DFA}\u{2DFB}\u{2DFC}\u{2DFD}\u{2DFE}\u{2DFF}\u{A66F}\u{A67C}\u{A67D}\u{A6F0}\u{A6F1}\u{A8E0}\u{A8E1}\u{A8E2}\u{A8E3}\u{A8E4}\u{A8E5}\u{A8E6}\u{A8E7}\u{A8E8}\u{A8E9}\u{A8EA}",
    "\u{A8EB}\u{A8EC}\u{A8ED}\u{A8EE}\u{A8EF}\u{A8F0}\u{A8F1}\u{AAB0}\u{AAB2}\u{AAB3}\u{AAB7}\u{AAB8}\u{AABE}\u{AABF}\u{AAC1}\u{FE20}\u{FE21}\u{FE22}\u{FE23}\u{FE24}\u{FE25}\u{FE26}\u{10A0F}\u{10A38}\u{1D185}\u{1D186}\u{1D187}\u{1D188}\u{1D189}",
    "\u{1D1AA}\u{1D1AB}\u{1D1AC}\u{1D1AD}\u{1D242}\u{1D243}\u{1D244}",
);
