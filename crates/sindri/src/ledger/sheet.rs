use ratatui::layout::Rect;

use super::{FIELD, Fact, Halves, Kind, value_columns};

pub(super) const MIN_COLUMN: u16 = 40;

pub(super) const COLUMN_GAP: u16 = 2;

pub(super) const SCREEN_BLOCKS: [(&str, &[Kind]); 8] = [
    ("run", &[Kind::Wire, Kind::Model, Kind::Route, Kind::Think]),
    ("meters", &[Kind::Turns, Kind::Ctx, Kind::Cache]),
    (
        "spend",
        &[
            Kind::Input,
            Kind::Output,
            Kind::Total,
            Kind::Cached,
            Kind::Reasoning,
        ],
    ),
    ("place", &[Kind::Workspace, Kind::Branch, Kind::Commit]),
    ("stop", &[Kind::Stopped, Kind::Exit, Kind::Start, Kind::End]),
    ("confine", &[Kind::Sandbox]),
    ("skills", &[Kind::Skills]),
    ("session", &[Kind::Session, Kind::Temp]),
];

#[derive(Default)]
pub(super) struct Flow {
    pub(super) columns: Vec<Column>,
    pub(super) went: usize,
}

pub(super) struct Column {
    pub(super) x: u16,
    pub(super) width: u16,
    pub(super) blocks: Vec<Placed>,
}

pub(super) struct Placed {
    pub(super) label: &'static str,
    pub(super) ruled: bool,
    pub(super) rows: Vec<Fact>,
}

pub(super) fn sheet(known: &[Fact], area: Rect) -> Flow {
    let blocks = blocks(known);
    if area.width == 0 || area.height == 0 || blocks.is_empty() {
        return Flow::default();
    }
    let holds = columns(area.width, blocks.len());
    for count in 1..=holds {
        let sheet = flow(
            &blocks,
            area,
            count,
            column_width(area.width, count),
            area.height,
        );
        if sheet.went == 0 {
            return sheet;
        }
    }
    let width = column_width(area.width, holds);
    match area.height {
        0 | 1 => flow(&blocks, area, holds, width, area.height),
        height => flow(&blocks, area, holds, width, height - 1),
    }
}

pub(super) fn blocks(known: &[Fact]) -> Vec<(&'static str, Vec<&Fact>)> {
    SCREEN_BLOCKS
        .iter()
        .map(|(label, kinds)| {
            let facts: Vec<&Fact> = known
                .iter()
                .filter(|fact| kinds.contains(&fact.kind))
                .collect();
            (*label, facts)
        })
        .filter(|(_, facts)| !facts.is_empty())
        .collect()
}

pub(super) fn flow(
    blocks: &[(&'static str, Vec<&Fact>)],
    area: Rect,
    count: usize,
    width: u16,
    rows: u16,
) -> Flow {
    let mut columns: Vec<Column> = (0..count)
        .map(|at| Column {
            x: area
                .x
                .saturating_add((at as u16).saturating_mul(width.saturating_add(COLUMN_GAP))),
            width,
            blocks: Vec::new(),
        })
        .collect();
    let mut room = vec![rows; count];
    let mut went = 0;
    let mut at = 0;
    for (index, (label, facts)) in blocks.iter().enumerate() {
        let drawn: Vec<Fact> = facts
            .iter()
            .filter_map(|fact| fact.fitted(value_columns(fact, width)))
            .collect();
        if drawn.is_empty() {
            went += facts.len();
            continue;
        }
        let height = u16::try_from(drawn.len())
            .unwrap_or(u16::MAX)
            .saturating_add(1);
        let needs = |column: &Column| height + u16::from(!column.blocks.is_empty());
        let Some(place) = (at..count).find(|column| room[*column] >= needs(&columns[*column]))
        else {
            went += blocks[index..]
                .iter()
                .map(|(_, facts)| facts.len())
                .sum::<usize>();
            break;
        };
        went += facts.len() - drawn.len();
        room[place] -= needs(&columns[place]);
        at = place;
        let ruled = !columns[place].blocks.is_empty();
        columns[place].blocks.push(Placed {
            label,
            ruled,
            rows: drawn,
        });
    }
    columns.retain(|column| !column.blocks.is_empty());
    Flow { columns, went }
}

pub(super) fn columns(width: u16, blocks: usize) -> usize {
    let holds = (width.saturating_add(COLUMN_GAP)) / (MIN_COLUMN + COLUMN_GAP);
    usize::from(holds.max(1)).min(blocks)
}

pub(super) fn column_width(width: u16, count: usize) -> u16 {
    let Some(count) = u16::try_from(count).ok().filter(|count| *count > 0) else {
        return 0;
    };
    width
        .saturating_sub(COLUMN_GAP.saturating_mul(count - 1))
        .checked_div(count)
        .unwrap_or(0)
}

pub(crate) fn value_room(width: u16) -> usize {
    usize::from(width).saturating_sub(usize::from(FIELD))
}

pub(super) fn aligned<'a>(facts: &mut [Fact], blocks: impl IntoIterator<Item = &'a [Kind]>) {
    for block in blocks {
        let shared = Halves::of(
            facts
                .iter()
                .filter(|fact| block.contains(&fact.kind))
                .map(|fact| fact.value.text()),
        );
        for fact in facts.iter_mut().filter(|fact| block.contains(&fact.kind)) {
            fact.value.align(shared);
        }
    }
}
