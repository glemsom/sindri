use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Liberation Sans, under the SIL Open Font License, which travels beside it in `fonts/`: the
/// one face a diagram's labels are set in, whatever the machine has installed.
const LABEL_FONT: &[u8] = include_bytes!("../fonts/LiberationSans-Regular.ttf");

/// The family the bundled font is filed under. A drawing naming a family nothing here
/// carries falls back to the sans-serif face, so this is that face too.
const LABEL_FAMILY: &str = "Liberation Sans";

/// The most cells one picture may take, on either axis: no terminal is two hundred columns of
/// a single picture, and no transcript a hundred rows. The ceiling is also what stands between
/// a hostile SVG's declared size and an allocation of gigabytes, before a pixel is asked for.
const MAX_COLS: u16 = 200;
const MAX_ROWS: u16 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellSize {
    width: u32,
    height: u32,
}

impl CellSize {
    pub const NOMINAL: CellSize = CellSize {
        width: 10,
        height: 20,
    };

    pub fn new(width: u32, height: u32) -> CellSize {
        CellSize {
            width: width.max(1),
            height: height.max(1),
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }
}

impl Default for CellSize {
    fn default() -> CellSize {
        CellSize::NOMINAL
    }
}

/// The cells a picture may be fitted into: no picture of a frame's own takes more, and a band or a
/// line gives it less.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    cols: u16,
    rows: u16,
}

impl Room {
    pub(crate) const MAX: Room = Room {
        cols: MAX_COLS,
        rows: MAX_ROWS,
    };

    pub(crate) fn new(cols: u16, rows: u16) -> Room {
        Room { cols, rows }
    }

    pub fn cols(&self) -> u16 {
        self.cols
    }

    pub fn rows(&self) -> u16 {
        self.rows
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Footprint {
    cols: u16,
    rows: u16,
}

impl Footprint {
    pub(crate) fn new(cols: u16, rows: u16) -> Footprint {
        Footprint { cols, rows }
    }

    pub fn cols(&self) -> u16 {
        self.cols
    }

    pub fn rows(&self) -> u16 {
        self.rows
    }

    pub(crate) fn of(width: u32, height: u32, cell: CellSize) -> Result<Footprint, Refusal> {
        let cols = cells(width as f32, cell.width());
        let rows = cells(height as f32, cell.height());
        match cols == 0 || rows == 0 {
            true => Err(Refusal::Sizeless),
            false => Ok(Footprint { cols, rows }),
        }
    }

    /// These cells shrunk into `room`: one scale on both axes, so the picture keeps its shape, and
    /// never grown. The room is the one place a shape is given up.
    pub(crate) fn fitted(self, room: Room) -> Footprint {
        let room = Room {
            cols: room.cols.clamp(1, MAX_COLS),
            rows: room.rows.clamp(1, MAX_ROWS),
        };
        let scale = (f64::from(room.cols) / f64::from(self.cols))
            .min(f64::from(room.rows) / f64::from(self.rows))
            .min(1.0);
        let ratio = f64::from(self.rows) / f64::from(self.cols);
        let cols = whole(f64::from(self.cols) * scale, room.cols);
        Footprint {
            cols,
            rows: whole(f64::from(cols) * ratio, room.rows),
        }
    }

    pub fn pixels(&self, cell: CellSize) -> (u32, u32) {
        (
            u32::from(self.cols) * cell.width(),
            u32::from(self.rows) * cell.height(),
        )
    }
}

#[derive(Clone, Debug)]
pub struct Svg {
    tree: Arc<usvg::Tree>,
    rasterises: Arc<AtomicUsize>,
}

/// One parse is one drawing: two handles to the same tree are the same drawing, so a picture
/// copied for every row it stands on is one picture and not a second parse.
impl PartialEq for Svg {
    fn eq(&self, other: &Svg) -> bool {
        Arc::ptr_eq(&self.tree, &other.tree)
    }
}

impl Eq for Svg {}

impl Svg {
    pub fn parse(svg: &str) -> Result<Svg, Refusal> {
        let tree = usvg::Tree::from_str(svg, options()).map_err(|error| Refusal::Unreadable {
            reason: error.to_string(),
        })?;
        Ok(Svg {
            tree: Arc::new(tree),
            rasterises: Arc::new(AtomicUsize::new(0)),
        })
    }

    pub fn size(&self) -> (u32, u32) {
        let size = self.tree.size();
        (size.width() as u32, size.height() as u32)
    }

    pub fn footprint(&self, cell: CellSize) -> Result<Footprint, Refusal> {
        let (width, height) = self.size();
        let footprint = Footprint::of(width, height, cell)?;
        if footprint.cols() > MAX_COLS || footprint.rows() > MAX_ROWS {
            return Err(Refusal::TooLarge {
                cols: footprint.cols(),
                rows: footprint.rows(),
            });
        }
        Ok(footprint)
    }

    pub fn rasterise(&self, cell: CellSize) -> Result<image::RgbaImage, Refusal> {
        let (width, height) = self.footprint(cell)?.pixels(cell);
        self.rasterise_at((width, height))
    }

    pub fn rasterise_at(&self, (width, height): (u32, u32)) -> Result<image::RgbaImage, Refusal> {
        let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or(Refusal::Unrenderable)?;

        let size = self.tree.size();
        // One scale for both axes: the footprint rounds each axis up to a whole cell, and
        // scaling them apart would tilt every diagram. The translate splits what is left over.
        let scale = (width as f32 / size.width()).min(height as f32 / size.height());
        let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(
            (width as f32 - size.width() * scale) / 2.0,
            (height as f32 - size.height() * scale) / 2.0,
        );
        resvg::render(&self.tree, transform, &mut pixmap.as_mut());
        self.rasterises.fetch_add(1, Ordering::Relaxed);

        image::RgbaImage::from_raw(width, height, pixmap.take_demultiplied())
            .ok_or(Refusal::Unrenderable)
    }

    pub fn rasterises(&self) -> usize {
        self.rasterises.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Unreadable {
        reason: String,
    },
    /// Unreachable today — `usvg` refuses a zero size and falls back for a viewBox it cannot
    /// use — and kept as the guard between the fit's scale and a division by zero.
    Sizeless,
    TooLarge {
        cols: u16,
        rows: u16,
    },
    Unrenderable,
}

impl Refusal {
    pub fn message(&self) -> String {
        match self {
            Refusal::Unreadable { reason } => format!("the picture could not be read: {reason}"),
            Refusal::Sizeless => {
                String::from("the picture has no size, so there is nothing to draw")
            }
            Refusal::TooLarge { cols, rows } => format!(
                "the picture needs {cols} by {rows} cells and no transcript has room for it"
            ),
            Refusal::Unrenderable => {
                String::from("the picture could not be drawn at the size it takes")
            }
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message())
    }
}

/// The options every parse is done with, made once so a hundred pictures load the font once.
/// A font database with nothing in it does not fail: `usvg` converts a label to no paths and it
/// vanishes. So one bundled font is loaded, and this crate's `usvg` cannot read the machine's.
fn options() -> &'static usvg::Options<'static> {
    static OPTIONS: OnceLock<usvg::Options<'static>> = OnceLock::new();
    OPTIONS.get_or_init(|| {
        let mut options = usvg::Options {
            font_family: LABEL_FAMILY.to_owned(),
            ..usvg::Options::default()
        };
        let database = options.fontdb_mut();
        database.load_font_data(LABEL_FONT.to_vec());
        database.set_sans_serif_family(LABEL_FAMILY);
        options
    })
}

fn whole(cells: f64, room: u16) -> u16 {
    let cells = cells.floor().max(1.0);
    u16::try_from(cells as u64).unwrap_or(room).min(room).max(1)
}

fn cells(pixels: f32, cell: u32) -> u16 {
    let whole = (pixels / cell as f32).ceil();
    if whole < 1.0 {
        0
    } else if whole >= f32::from(u16::MAX) {
        u16::MAX
    } else {
        whole as u16
    }
}
