use std::io::Cursor;
use std::path::{Path, PathBuf};

use crate::graphics::{self, CellSize, Footprint, Room, Svg};
use crate::link;

/// The ground a picture is drawn over and the room it may take: the workspace a target is read
/// against, the cell it is measured in, the rows its band gives it and the columns its line gives
/// it, and whether the terminal places pictures and sizes text at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Surface {
    workspace: Option<PathBuf>,
    cell: CellSize,
    draws: bool,
    sizing: bool,
    room: Room,
}

impl Default for Surface {
    fn default() -> Surface {
        Surface::of(None, CellSize::NOMINAL, false, false)
    }
}

impl Surface {
    pub fn none() -> Surface {
        Surface::default()
    }

    pub fn of(workspace: Option<&Path>, cell: CellSize, draws: bool, sizing: bool) -> Surface {
        Surface {
            workspace: workspace.map(Path::to_path_buf),
            cell,
            draws,
            sizing,
            room: Room::MAX,
        }
    }

    pub fn band(self, rows: u16) -> Surface {
        Surface {
            room: Room::new(self.room.cols(), rows),
            ..self
        }
    }

    pub fn across(self, cols: u16) -> Surface {
        Surface {
            room: Room::new(cols, self.room.rows()),
            ..self
        }
    }

    pub fn picture(&self, source: &str) -> Result<Picture, Refusal> {
        self.answered(source, material(resolve(source, self.workspace())?)?)
    }

    pub fn drawing(&self, source: &str, svg: Svg) -> Result<Picture, Refusal> {
        self.answered(source, Drawn::Drawing(svg))
    }

    pub fn carried(&self, source: &str, bytes: &'static [u8]) -> Result<Picture, Refusal> {
        self.answered(source, Drawn::Carried(bytes))
    }

    fn answered(&self, source: &str, drawn: Drawn) -> Result<Picture, Refusal> {
        let (width, height) = drawn.size()?;
        let cells = Footprint::of(width, height, self.cell)
            .map_err(Refusal::unreadable)?
            .fitted(self.room);
        Ok(Picture {
            source: source.to_owned(),
            drawn,
            cells,
        })
    }

    pub fn sizing(&self) -> bool {
        self.sizing
    }

    pub fn workspace(&self) -> Option<&Path> {
        self.workspace.as_deref()
    }

    pub fn cell(&self) -> CellSize {
        self.cell
    }

    pub fn draws(&self) -> bool {
        self.draws
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    source: String,
    drawn: Drawn,
    cells: Footprint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Drawn {
    Drawing(Svg),
    File(PathBuf),
    Carried(&'static [u8]),
}

impl Drawn {
    /// The size the material states before a pixel of it is made.
    fn size(&self) -> Result<(u32, u32), Refusal> {
        match self {
            Drawn::Drawing(svg) => Ok(svg.size()),
            Drawn::File(path) => image::image_dimensions(path).map_err(Refusal::unreadable),
            Drawn::Carried(bytes) => header(bytes),
        }
    }
}

impl Picture {
    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn cells(&self) -> Footprint {
        self.cells
    }

    pub fn rasterise(&self, cell: CellSize) -> Option<image::RgbaImage> {
        let (width, height) = self.cells.pixels(cell);
        match &self.drawn {
            Drawn::Drawing(svg) => svg.rasterise_at((width, height)).ok(),
            Drawn::File(path) => Some(raster(image::open(path).ok()?, (width, height), cell)),
            Drawn::Carried(bytes) => Some(raster(
                image::load_from_memory(bytes).ok()?,
                (width, height),
                cell,
            )),
        }
    }
}

pub fn words(source: &str, alt: &str) -> String {
    match alt.trim() {
        "" => source.to_owned(),
        alt => alt.to_owned(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Nowhere,
    Outside { source: String },
    Unreadable { reason: String },
}

impl Refusal {
    pub fn message(&self) -> String {
        match self {
            Refusal::Nowhere => String::from("there is no workspace to look for the picture in"),
            Refusal::Outside { source } => format!(
                "{source} is outside the workspace, and only a file the run could read is drawn"
            ),
            Refusal::Unreadable { reason } => format!("the picture could not be read: {reason}"),
        }
    }

    fn unreadable(error: impl std::fmt::Display) -> Refusal {
        Refusal::Unreadable {
            reason: error.to_string(),
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message())
    }
}

/// Whether this terminal speaks the Kitty graphics protocol, read off `TERM` and
/// `TERM_PROGRAM`: asking it costs a round trip this launch has spent on the cell size, and a
/// terminal naming neither is taken to place no picture, so the words stay whole.
pub fn speaks_kitty(term: Option<&str>, program: Option<&str>) -> bool {
    link::named(term, program, &["kitty", "ghostty", "wezterm"])
}

fn resolve(source: &str, workspace: Option<&Path>) -> Result<PathBuf, Refusal> {
    let Some(workspace) = workspace else {
        return Err(Refusal::Nowhere);
    };
    let root = workspace
        .canonicalize()
        .map_err(|error| Refusal::Unreadable {
            reason: error.to_string(),
        })?;
    let path = root
        .join(source)
        .canonicalize()
        .map_err(|error| Refusal::Unreadable {
            reason: error.to_string(),
        })?;
    match path.starts_with(&root) {
        true => Ok(path),
        false => Err(Refusal::Outside {
            source: source.to_owned(),
        }),
    }
}

/// The material a file gives: an SVG parsed once here, or the file whose header states its size.
fn material(path: PathBuf) -> Result<Drawn, Refusal> {
    if !is_svg(&path) {
        return Ok(Drawn::File(path));
    }
    let text = std::fs::read_to_string(&path).map_err(Refusal::unreadable)?;
    match Svg::parse(&text) {
        Ok(svg) => Ok(Drawn::Drawing(svg)),
        Err(graphics::Refusal::Unreadable { reason }) => Err(Refusal::Unreadable { reason }),
        Err(refusal) => Err(Refusal::unreadable(refusal)),
    }
}

fn header(bytes: &[u8]) -> Result<(u32, u32), Refusal> {
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(Refusal::unreadable)?;
    reader.into_dimensions().map_err(Refusal::unreadable)
}

const FLOOR: u8 = 16;

const SHARE: u32 = 4;

fn raster(
    picture: image::DynamicImage,
    (width, height): (u32, u32),
    cell: CellSize,
) -> image::RgbaImage {
    let source = picture.to_rgba8();
    let light = source
        .pixels()
        .map(|pixel| pixel[0].max(pixel[1]).max(pixel[2]))
        .max()
        .unwrap_or(0);
    let mut pixels = straight(
        image::imageops::resize(
            &inked(source),
            width,
            height,
            image::imageops::FilterType::Lanczos3,
        ),
        light,
    );
    feathered(&mut pixels, cell);
    pixels
}

/// Every pixel's colour spent on the alpha it is drawn with, because a sample mixes colours and not
/// alphas: a field the picture was laid on carries none, and a colour that was half field is a
/// lighter share of the light beside the head than the head was drawn with.
fn inked(mut pixels: image::RgbaImage) -> image::RgbaImage {
    for pixel in pixels.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for channel in 0..3 {
            pixel[channel] = ((u32::from(pixel[channel]) * alpha + 127) / 255) as u8;
        }
    }
    pixels
}

/// The colour poured back out of the alpha the sample spent, so the terminal is handed the picture
/// as it is written and not as it was held: a sample's ringing is held to the `light` the picture
/// reaches first, or a pixel brighter than its own alpha pours out as light it never carried.
fn straight(mut pixels: image::RgbaImage, light: u8) -> image::RgbaImage {
    for pixel in pixels.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            pixel.0[..3].fill(0);
            continue;
        }
        let most = (alpha * u32::from(light) + 127) / 255;
        for channel in 0..3 {
            let spent = u32::from(pixel[channel]).min(most);
            pixel[channel] = ((spent * 255 + alpha / 2) / alpha) as u8;
        }
    }
    pixels
}

fn feathered(pixels: &mut image::RgbaImage, cell: CellSize) {
    let (width, height) = pixels.dimensions();
    let across = feather(cell.width(), width);
    let down = feather(cell.height(), height);
    for (x, y, pixel) in pixels.enumerate_pixels_mut() {
        let light = pixel[3];
        pixel[3] = match light < FLOOR {
            true => 0,
            false => {
                (f32::from(light) * fade(x, width, across) * fade(y, height, down)).round() as u8
            }
        };
    }
}

fn feather(cell: u32, extent: u32) -> u32 {
    cell.min(extent / SHARE).max(1)
}

fn fade(at: u32, extent: u32, span: u32) -> f32 {
    let distance = at.min(extent.saturating_sub(1).saturating_sub(at));
    distance.min(span) as f32 / span as f32
}

fn is_svg(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
}
