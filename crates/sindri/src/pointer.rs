use crate::link;
use crate::mark::Cell;

/// Whether a terminal reports a pointer, read off the names it gives itself: the terminals that
/// place a hyperlink are the ones asked, and the one that says nothing reports none.
pub fn speaks(term: Option<&str>, program: Option<&str>, vte: Option<&str>) -> bool {
    link::speaks(term, program, vte)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
    Wheel(Notch),
    Press(Cell),
    Drag(Cell),
    Release(Cell),
}

pub(crate) const ROWS: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notch {
    Up,
    Down,
}

#[cfg(test)]
mod tests;
