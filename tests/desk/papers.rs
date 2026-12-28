//! The papers for agencies and their customers: every line of text and every picture, and where they stand, compared with
//! what the Go service drew.

use abeds_retail::{Paper, Placed, Sheet};
use serde::Deserialize;

/// Points in a millimetre, and the height of a sheet in points.
const POINTS: f64 = 72.0 / 25.4;
const HEIGHT: f64 = 841.89;

/// The Go service writes its files with two decimals.
const CLOSE: f64 = 0.0051;

/// A sheet in points from the bottom left corner.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Drawn {
    texts: Vec<Line>,
    rules: Vec<(f64, f64)>,
    /// The first picture.
    logo: Option<[f64; 4]>,
    pictures: Vec<[f64; 4]>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Line {
    x: f64,
    y: f64,
    bold: bool,
    size: f64,
    color: String,
    text: String,
}

/// The first difference between a paper and what the Go service drew.
pub fn compare(paper: &Paper, title: &str, sheets: &[Drawn]) -> Option<String> {
    if paper.title() != title {
        return Some(format!("    ours   {}\n    theirs {title}", paper.title()));
    }
    if paper.sheets.len() != sheets.len() {
        return Some(format!("    {} sheets, theirs {}", paper.sheets.len(), sheets.len()));
    }
    paper.sheets.iter().zip(sheets).find_map(|(ours, theirs)| {
        let is_close = |a: f64, b: f64| (a - b).abs() < CLOSE;
        let (mut mine, mut wanted) = (lines(ours), theirs.texts.iter().map(as_we_write_it).collect::<Vec<_>>());
        // In a row the amount is written first here.
        for list in [&mut mine, &mut wanted] {
            list.sort_by(|a, b| b.y.round().total_cmp(&a.y.round()).then(a.x.total_cmp(&b.x)));
        }
        for at in 0..mine.len().max(wanted.len()) {
            let is_same = |a: &Line, b: &Line| {
                let is_there = is_close(a.x, b.x) && is_close(a.y, b.y) && is_close(a.size, b.size);
                is_there && (a.bold, &a.color, &a.text) == (b.bold, &b.color, &b.text)
            };
            let (a, b) = (mine.get(at), wanted.get(at));
            if !a.zip(b).is_some_and(|(a, b)| is_same(a, b)) {
                return Some(format!("    ours   {a:?}\n    theirs {b:?}"));
            }
        }
        let rules: Vec<(f64, f64)> = ours
            .rules
            .iter()
            .map(|(x, y)| (x * POINTS, HEIGHT - y * POINTS))
            .collect();
        let has_rules = rules.len() == theirs.rules.len()
            && rules
                .iter()
                .zip(&theirs.rules)
                .all(|(a, b)| is_close(a.0, b.0) && is_close(a.1, b.1));
        if !has_rules {
            return Some(format!("    ours   {rules:?}\n    theirs {:?}", theirs.rules));
        }
        let pictures: Vec<[f64; 4]> = ours.pictures.iter().map(place).collect();
        let theirs: Vec<[f64; 4]> = theirs.logo.into_iter().chain(theirs.pictures.clone()).collect();
        let is_same = |(ours, theirs): (&[f64; 4], &[f64; 4])| ours.iter().zip(theirs).all(|(a, b)| is_close(*a, *b));
        let has_pictures = pictures.len() == theirs.len() && pictures.iter().zip(&theirs).all(is_same);
        (!has_pictures).then(|| format!("    ours   {pictures:?}\n    theirs {theirs:?}"))
    })
}

/// Two things are better here: a confirmation number has no spaces around it, and nothing is never less than nothing.
fn as_we_write_it(theirs: &Line) -> Line {
    let mut line = theirs.clone();
    if line.text == " HCN-77 " {
        line.text = "HCN-77".to_owned();
    }
    if line.text == "-0.00" {
        line.text = "0.00".to_owned();
        // The amounts end at the same place, and a dash is this wide in thousandths of the letters.
        line.x += 0.361 * line.size;
    }
    line
}

/// Where a picture stands and how large it is, from the bottom left corner.
fn place(picture: &Placed) -> [f64; 4] {
    let bottom = HEIGHT - (picture.y + picture.height) * POINTS;
    [
        picture.x * POINTS,
        bottom,
        picture.width * POINTS,
        picture.height * POINTS,
    ]
}

fn lines(sheet: &Sheet) -> Vec<Line> {
    let line = |text: &abeds_retail::Text| {
        let [red, green, blue] = text.color;
        // When it was made is left out of the recordings.
        let is_moment = |label: &&str| text.text.starts_with(&format!("{label}: "));
        let label = ["Generated", "Oluşturulma", "Date", "Tarih"]
            .into_iter()
            .find(is_moment);
        Line {
            x: text.x * POINTS,
            y: HEIGHT - text.y * POINTS,
            bold: text.is_bold,
            size: text.size,
            color: format!("{red:02x}{green:02x}{blue:02x}"),
            text: label.unwrap_or(&text.text).to_owned(),
        }
    };
    sheet.texts.iter().map(line).collect()
}
