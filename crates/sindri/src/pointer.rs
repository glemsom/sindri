use crate::mark::Cell;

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
