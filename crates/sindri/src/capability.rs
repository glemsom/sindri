use sindri_core::config::Environment;

use crate::graphics::CellSize;
use crate::link;
use crate::palette::Palette;
use crate::picture;
use crate::pictures::Pictures;
use crate::size;

/// `CSI 16 t`: asks how many pixels one cell is. A terminal that knows answers
/// `CSI 6 ; height ; width t` and one that cannot says nothing, hence the bounded wait.
const ASK_CELL: &[u8] = b"\x1b[16t";

/// Home, a cursor report, a space over a two-by-two block, and the report that answers it: a terminal
/// that drew the space at size moved its cursor two cells and one that reads no sizing moved it none.
/// The screen is erased after the answer, because the block is no cell of any frame.
const ASK_SIZING: &[u8] = b"\x1b[H\x1b[6n\x1b]66;s=2; \x1b\\\x1b[6n\x1b[2J";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    Cell,
    Sizing,
}

impl Question {
    pub fn asked(&self) -> Vec<u8> {
        match self {
            Question::Cell => ASK_CELL.to_vec(),
            Question::Sizing => ASK_SIZING.to_vec(),
        }
    }
}

pub trait Asked {
    fn winsize(&self) -> Option<CellSize>;
    fn ask(&self, question: Question) -> Option<Vec<u8>>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Answers {
    cell: Option<CellSize>,
    sized: bool,
}

impl Answers {
    pub fn silent() -> Answers {
        Answers::default()
    }

    pub fn at(cell: CellSize) -> Answers {
        Answers {
            cell: Some(cell),
            ..Answers::default()
        }
    }

    pub fn sized(self) -> Answers {
        Answers {
            sized: true,
            ..self
        }
    }
}

impl Asked for Answers {
    fn winsize(&self) -> Option<CellSize> {
        self.cell
    }

    fn ask(&self, question: Question) -> Option<Vec<u8>> {
        match question {
            Question::Cell => None,
            Question::Sizing => Some(match self.sized {
                true => b"\x1b[1;1R\x1b[1;3R".to_vec(),
                false => b"\x1b[1;1R\x1b[1;1R".to_vec(),
            }),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Capabilities {
    cell: CellSize,
    palette: Palette,
    sizing: bool,
    pointer: bool,
    pictures: Pictures,
    face: bool,
}

impl Default for Capabilities {
    fn default() -> Capabilities {
        Capabilities {
            cell: CellSize::NOMINAL,
            palette: Palette::default(),
            sizing: false,
            pointer: false,
            pictures: Pictures::none(),
            face: true,
        }
    }
}

impl Capabilities {
    pub fn probed(
        environment: &impl Environment,
        asked: &impl Asked,
        face: bool,
    ) -> (Capabilities, Vec<u8>) {
        let (term, program, vte) = (
            environment.var("TERM"),
            environment.var("TERM_PROGRAM"),
            environment.var("VTE_VERSION"),
        );
        let (cell, mut typed) = match asked.winsize() {
            Some(cell) => (cell, Vec::new()),
            None => match asked.ask(Question::Cell) {
                Some(bytes) => {
                    let (cell, keys) = cell_reply(&bytes);
                    (cell.unwrap_or(CellSize::NOMINAL), keys)
                }
                None => (CellSize::NOMINAL, Vec::new()),
            },
        };
        let palette = Palette::probed(
            environment.var("NO_COLOR").as_deref(),
            term.as_deref(),
            environment.var("COLORTERM").as_deref(),
        );
        let pictures = match picture::speaks_kitty(term.as_deref(), program.as_deref()) {
            true => Pictures::kitty(cell),
            false => Pictures::none(),
        };
        let sizing = size::speaks(term.as_deref(), program.as_deref())
            && match asked.ask(Question::Sizing) {
                Some(bytes) => {
                    let (sized, keys) = sizing_reply(&bytes);
                    typed.extend(keys);
                    sized
                }
                None => false,
            };
        let pointer = link::speaks(term.as_deref(), program.as_deref(), vte.as_deref());
        (
            Capabilities {
                cell,
                palette,
                sizing,
                pointer,
                pictures,
                face,
            },
            typed,
        )
    }

    pub fn faced(self, drawn: bool) -> Capabilities {
        Capabilities {
            face: drawn,
            ..self
        }
    }

    pub fn reporting(self, reports: bool) -> Capabilities {
        Capabilities {
            pointer: reports,
            ..self
        }
    }

    pub fn celled(self, cell: CellSize) -> Capabilities {
        Capabilities {
            cell,
            pictures: self.pictures.celled(cell),
            ..self
        }
    }

    pub fn cell(&self) -> CellSize {
        self.cell
    }

    pub fn palette(&self) -> Palette {
        self.palette
    }

    pub fn sizes_text(&self) -> bool {
        self.sizing
    }

    pub fn reports_pointer(&self) -> bool {
        self.pointer
    }

    pub fn pictures(&self) -> &Pictures {
        &self.pictures
    }

    pub fn pictures_mut(&mut self) -> &mut Pictures {
        &mut self.pictures
    }

    pub fn draws_face(&self) -> bool {
        self.face
    }
}

/// The cell size a terminal's answer carries, and the bytes that were not that answer: a key typed
/// while the launch waited is a key, not a reply.
fn cell_reply(bytes: &[u8]) -> (Option<CellSize>, Vec<u8>) {
    let mut cell = None;
    let mut typed = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if cell.is_none()
            && let Some((length, answer)) = cell_at(&bytes[at..])
        {
            cell = Some(answer);
            at += length;
            continue;
        }
        typed.push(bytes[at]);
        at += 1;
    }
    (cell, typed)
}

fn cell_at(bytes: &[u8]) -> Option<(usize, CellSize)> {
    const OPENING: &[u8] = b"\x1b[6;";
    let params = bytes.strip_prefix(OPENING)?;
    let end = params.iter().position(|byte| *byte == b't')?;
    let (height, width) = std::str::from_utf8(&params[..end]).ok()?.split_once(';')?;
    Some((
        end + OPENING.len() + 1,
        CellSize::new(width.parse().ok()?, height.parse().ok()?),
    ))
}

/// The answer the terminal's two cursor reports carry, and the keys that arrived beside them: the
/// cursor is two cells further along only where the block was drawn at size.
fn sizing_reply(bytes: &[u8]) -> (bool, Vec<u8>) {
    let (reports, typed) = reports(bytes);
    let sized = match reports.as_slice() {
        [before, after, ..] => after.1.saturating_sub(before.1) >= 2,
        _ => false,
    };
    (sized, typed)
}

fn reports(bytes: &[u8]) -> (Vec<(u16, u16)>, Vec<u8>) {
    let mut reports = Vec::new();
    let mut typed = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if let Some((length, report)) = report_at(&bytes[at..]) {
            reports.push(report);
            at += length;
            continue;
        }
        typed.push(bytes[at]);
        at += 1;
    }
    (reports, typed)
}

fn report_at(bytes: &[u8]) -> Option<(usize, (u16, u16))> {
    const OPENING: &[u8] = b"\x1b[";
    let params = bytes.strip_prefix(OPENING)?;
    let end = params.iter().position(|byte| *byte == b'R')?;
    let (row, column) = std::str::from_utf8(&params[..end]).ok()?.split_once(';')?;
    Some((
        end + OPENING.len() + 1,
        (row.parse().ok()?, column.parse().ok()?),
    ))
}

#[doc(hidden)]
pub mod caps {
    use std::collections::BTreeMap;

    use super::*;

    pub fn pictured() -> Capabilities {
        probed(
            &[("TERM", "xterm-kitty"), ("COLORTERM", "truecolor")],
            Answers::silent(),
        )
    }

    pub fn sized() -> Capabilities {
        probed(
            &[("TERM", "xterm-kitty"), ("COLORTERM", "truecolor")],
            Answers::silent().sized(),
        )
    }

    pub fn pointing() -> Capabilities {
        probed(
            &[("VTE_VERSION", "5000"), ("COLORTERM", "truecolor")],
            Answers::silent(),
        )
    }

    pub fn inked(palette: Palette) -> Capabilities {
        probed(
            match palette {
                Palette::SLOTS => &[("NO_COLOR", "1")],
                Palette::ANSI => &[("TERM", "xterm-256color")],
                _ => &[("COLORTERM", "truecolor")],
            },
            Answers::silent(),
        )
    }

    pub fn kitty() -> Capabilities {
        probed(
            &[("TERM", "xterm-kitty"), ("COLORTERM", "truecolor")],
            Answers::at(CellSize::NOMINAL).sized(),
        )
    }

    pub fn at(cell: CellSize) -> Capabilities {
        probed(
            &[("TERM", "xterm-kitty"), ("COLORTERM", "truecolor")],
            Answers::at(cell),
        )
    }

    pub fn uncoloured() -> Capabilities {
        probed(
            &[
                ("TERM", "xterm-kitty"),
                ("NO_COLOR", "1"),
                ("COLORTERM", "truecolor"),
            ],
            Answers::at(CellSize::NOMINAL).sized(),
        )
    }

    pub fn greys() -> Capabilities {
        probed(
            &[("TERM", "xterm-kitty")],
            Answers::at(CellSize::NOMINAL).sized(),
        )
    }

    pub fn faced(face: bool) -> Capabilities {
        let terms = BTreeMap::from([
            (String::from("TERM"), String::from("xterm-kitty")),
            (String::from("COLORTERM"), String::from("truecolor")),
        ]);
        Capabilities::probed(&terms, &Answers::at(CellSize::NOMINAL).sized(), face).0
    }

    fn probed(terms: &[(&str, &str)], answers: Answers) -> Capabilities {
        let terms: BTreeMap<String, String> = terms
            .iter()
            .map(|(key, value)| (String::from(*key), String::from(*value)))
            .collect();
        Capabilities::probed(&terms, &answers, true).0
    }
}

#[cfg(test)]
mod tests;
