use super::{Big, FLOOR, SHORT, Span, Value, drawn};

use crate::ink::Ink;
use crate::pen;

pub(crate) fn pair(left: impl std::fmt::Display, right: impl std::fmt::Display) -> String {
    format!("{left} / {right}")
}

pub(crate) fn share(part: u64, whole: u64) -> Option<u8> {
    if whole == 0 {
        return None;
    }
    let percent = (u128::from(part) * 100 + u128::from(whole) / 2) / u128::from(whole);
    Some(u8::try_from(percent.min(100)).unwrap_or(100))
}

pub(crate) fn hit_rate(percent: u8) -> String {
    format!("{percent}%")
}

pub(crate) fn tokens(count: u64) -> String {
    spelling(count).text
}

pub(crate) struct Spelling {
    pub(crate) text: String,
    pub(crate) figure: String,
    pub(crate) unit: String,
    pub(crate) at: u16,
}

impl Spelling {
    fn of(figure: String, unit: &str) -> Spelling {
        // `at` counts the row's drawn columns, so the unit opens past the SCALE cells of the figure.
        let at = pen::cells(&figure).saturating_mul(crate::size::SCALE);
        Spelling {
            text: format!("{figure}{unit}"),
            figure,
            unit: unit.to_owned(),
            at,
        }
    }

    pub(crate) fn value(self) -> Value {
        let mut big = vec![Span {
            at: 0,
            words: self.figure,
            ink: Ink::Plain,
            big: Big::Figure,
        }];
        if !self.unit.is_empty() {
            big.push(Span {
                at: self.at,
                words: self.unit,
                ink: Ink::Plain,
                big: Big::Unit,
            });
        }
        Value {
            big,
            ..Value::new(self.text)
        }
    }
}

pub(crate) fn spelling(count: u64) -> Spelling {
    if count < 1_000 {
        return Spelling::of(count.to_string(), "");
    }
    let tenths = count.saturating_add(50) / 100;
    if tenths < 10_000 {
        return scaled(tenths, 1, "k");
    }
    scaled(count.saturating_add(5_000) / 10_000, 2, "M")
}

fn scaled(parts: u64, places: u32, unit: &str) -> Spelling {
    let divisor = 10u64.pow(places);
    let whole = parts / divisor;
    let fraction = parts % divisor;
    let figure = match fraction {
        0 => whole.to_string(),
        fraction => {
            let decimals = format!("{fraction:0width$}", width = places as usize);
            format!("{whole}.{}", decimals.trim_end_matches('0'))
        }
    };
    Spelling::of(figure, unit)
}

pub(crate) fn more(count: usize) -> String {
    format!("+{count} more")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Halves {
    pub(super) left: usize,
    pub(super) right: usize,
}

impl Halves {
    pub(crate) fn of<'a>(spellings: impl Iterator<Item = &'a str>) -> Halves {
        spellings
            .filter_map(|spelling| spelling.split_once(" / "))
            .fold(Halves::default(), |shared, (one, two)| Halves {
                left: shared.left.max(drawn(one)),
                right: shared.right.max(drawn(two)),
            })
    }
}

pub(crate) fn padded(spelling: &str, shared: Halves) -> String {
    let Some((one, two)) = spelling.split_once(" / ") else {
        return spelling.to_owned();
    };
    format!("{} / {}", hung(one, shared.left), hung(two, shared.right))
}

fn hung(text: &str, columns: usize) -> String {
    let room = columns.saturating_sub(drawn(text));
    let mut hung = pen::blank(u16::try_from(room).unwrap_or(u16::MAX));
    hung.push_str(text);
    hung
}

pub(crate) fn tail(path: &str, columns: usize) -> String {
    if drawn(path) <= columns {
        return path.to_owned();
    }
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    for start in 0..parts.len() {
        let tail = format!("…/{}", parts[start..].join("/"));
        if drawn(&tail) <= columns {
            return tail;
        }
    }
    String::new()
}

pub(crate) fn head(name: &str, columns: usize) -> String {
    if drawn(name) <= columns {
        return name.to_owned();
    }
    let mut kept: Vec<&str> = Vec::new();
    let mut width = 0;
    for (index, part) in name.split('-').enumerate() {
        let next = width + drawn(part) + usize::from(index > 0);
        if next + 1 > columns {
            break;
        }
        kept.push(part);
        width = next;
    }
    if kept.is_empty() {
        return String::new();
    }
    format!("{}…", kept.join("-"))
}

pub(crate) fn short_id(guid: &str) -> &str {
    match guid.char_indices().nth(SHORT) {
        Some((end, _)) => &guid[..end],
        None => guid,
    }
}

pub(crate) const FIELD: u16 = 10;

pub(super) const VALUE: usize = (FLOOR - FIELD) as usize;

pub(crate) const GAP: &str = " · ";
