//! Sheets of A4 that are filled from top to bottom, and the PDF file they become.
//!
//! A PDF knows nothing of lines or paragraphs, only of glyphs at a place. So the text is broken into lines here, and
//! what no longer fits goes on at the top of the next sheet. The places are those of the documents of the Go service,
//! because both hand them out at the same time.
//!
//! Lengths are millimetres from the top left corner, and only the size of a letter is in points.

use std::sync::LazyLock;

use abeds_db::retail_logos::Logo;
use abeds_db::{Error, Result};
use krilla::Document;
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Size, Transform};
use krilla::image::Image;
use krilla::metadata::Metadata;
use krilla::page::PageSettings;
use krilla::paint::{Fill, Stroke};
use krilla::text::{Font, GlyphId, KrillaGlyph};
use skrifa::charmap::Charmap;
use skrifa::instance::{LocationRef, Size as FontSize};
use skrifa::metrics::GlyphMetrics;
use skrifa::{FontRef, MetadataProvider};

/// Points in a millimetre.
const POINTS: f64 = 72.0 / 25.4;
const SHEET: (f64, f64) = (595.28 / POINTS, 841.89 / POINTS);
const MARGIN: f64 = 18.0;
const BOTTOM: f64 = SHEET.1 - MARGIN;
/// How wide the text can be.
pub(super) const WIDTH: f64 = SHEET.0 - 2.0 * MARGIN;
/// Between the edge of a cell and its text.
const PADDING: f64 = 28.35 / POINTS / 10.0;
const HAIRLINE: f64 = 0.567;

/// The width of the column with the names of the fields.
const NAMES: f64 = 48.0;
/// The room a logo has.
const LOGO: (f64, f64) = (50.0, 14.0);

pub(super) type Color = [u8; 3];
pub(super) const BRAND: Color = [0x31, 0x2F, 0x63];
pub(super) const ACCENT: Color = [0xFF, 0x53, 0x75];
pub(super) const MUTED: Color = [0x7B, 0x7B, 0x88];
pub(super) const INK: Color = [0x1F, 0x1F, 0x1F];
const RULE: Color = [0xE8, 0xE8, 0xEC];

/// The fonts every PDF reader has cannot write Turkish, so ours go into the file. Its licence is beside them.
static REGULAR: LazyLock<Face> = LazyLock::new(|| Face::of(include_bytes!("../../fonts/DejaVuSans.ttf")));
static BOLD: LazyLock<Face> = LazyLock::new(|| Face::of(include_bytes!("../../fonts/DejaVuSans-Bold.ttf")));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Weight {
    Regular,
    Bold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Align {
    Left,
    Right,
}

/// What a document looks like, before it is a file.
#[derive(Debug)]
pub struct Paper {
    title: String,
    pub sheets: Vec<Sheet>,
    /// How far the text stands from the margin.
    indent: f64,
    /// Where the next cell begins.
    x: f64,
    y: f64,
    weight: Weight,
    size: f64,
    color: Color,
}

#[derive(Debug, Default)]
pub struct Sheet {
    pub texts: Vec<Text>,
    /// The left ends of the lines between two parts. Each is as wide as the text can be.
    pub rules: Vec<(f64, f64)>,
    pub pictures: Vec<Placed>,
}

/// A place on a paper to come back to: the number of the sheet, and how far down.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mark(usize, f64);

/// One line of text. `y` is where its letters stand.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub x: f64,
    pub y: f64,
    pub is_bold: bool,
    pub size: f64,
    pub color: [u8; 3],
    pub text: String,
}

#[derive(Debug)]
pub struct Placed {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    picture: Image,
}

impl Paper {
    pub(super) fn new(title: String) -> Self {
        Self {
            title,
            sheets: vec![Sheet::default()],
            indent: 0.0,
            x: MARGIN,
            y: MARGIN,
            weight: Weight::Regular,
            size: 9.0,
            color: INK,
        }
    }

    /// The name a reader of the file shows.
    pub fn title(&self) -> &str {
        &self.title
    }

    pub(super) fn pen(&mut self, weight: Weight, size: f64, color: Color) {
        (self.weight, self.size, self.color) = (weight, size, color);
    }

    /// Writes one line into a cell. The next cell is right beside it, until [`feed`](Self::feed).
    pub(super) fn cell(&mut self, width: f64, height: f64, text: &str, align: Align) {
        if self.y + height > BOTTOM {
            let x = self.x;
            self.turn();
            self.x = x;
        }
        if !text.is_empty() {
            let indent = match align {
                Align::Left => PADDING,
                Align::Right => width - PADDING - self.width_of(text),
            };
            let line = Text {
                x: self.x + indent,
                y: self.y + 0.5 * height + 0.3 * self.size / POINTS,
                is_bold: self.weight == Weight::Bold,
                size: self.size,
                color: self.color,
                text: text.to_owned(),
            };
            self.sheet().texts.push(line);
        }
        self.x += width;
    }

    /// Goes down by `height`, back to the left.
    pub(super) fn feed(&mut self, height: f64) {
        self.x = MARGIN + self.indent;
        self.y += height;
    }

    /// What follows stands this far from the margin, beside a photo for example.
    pub(super) fn indent(&mut self, by: f64) {
        self.indent = by;
        self.x = MARGIN + by;
    }

    pub(super) fn mark(&self) -> Mark {
        Mark(self.sheets.len(), self.y)
    }

    /// Goes down to `below` a mark, when the text has not come that far yet.
    pub(super) fn feed_to(&mut self, mark: Mark, below: f64) {
        let Mark(sheet, y) = mark;
        if sheet == self.sheets.len() {
            self.y = self.y.max(y + below);
        }
        self.feed(0.0);
    }

    /// Writes one line at the right end of this one, and comes back. Long texts can end on the next sheet, so what
    /// belongs beside their beginning is written first.
    pub(super) fn at_the_end(&mut self, width: f64, height: f64, text: &str) {
        let back = (self.x, self.y);
        self.x = MARGIN + WIDTH - width;
        self.cell(width, height, text, Align::Right);
        (self.x, self.y) = back;
    }

    /// A line of its own.
    pub(super) fn line(&mut self, height: f64, text: &str, align: Align) {
        self.cell(WIDTH, height, text, align);
        self.feed(height);
    }

    /// Writes as many lines as the text needs in a column, each of this height.
    pub(super) fn column(&mut self, width: f64, height: f64, text: &str) {
        let most = ((width - 2.0 * PADDING) * 1000.0 / (self.size / POINTS)).ceil() as u32;
        let left = self.x;
        for line in broken(text, most, |letter| self.face().letter(letter).1) {
            self.cell(width, height, &line, Align::Left);
            self.x = left;
            self.y += height;
        }
        self.feed(0.0);
    }

    /// As wide as the text can be.
    pub(super) fn paragraph(&mut self, height: f64, text: &str) {
        self.column(WIDTH - self.indent, height, text);
    }

    /// The line between two parts.
    pub(super) fn rule(&mut self) {
        self.feed(2.0);
        let end = (self.x, self.y);
        self.sheet().rules.push(end);
        self.feed(4.0);
    }

    /// Begins a new sheet when there is less room than this, so that a heading is not left alone at the bottom.
    pub(super) fn keep_together(&mut self, height: f64) {
        if BOTTOM - self.y < height {
            self.turn();
        }
    }

    /// A name and its value beside it. Either can take several lines, and the next field is below both.
    pub(super) fn field(&mut self, name: &str, value: &str) {
        self.pen(Weight::Regular, 9.0, MUTED);
        let fits = self.width_of(name) <= NAMES - 2.0 * PADDING;
        if fits {
            self.cell(NAMES, 6.0, name, Align::Left);
            self.pen(Weight::Bold, 11.0, INK);
            self.column(WIDTH - NAMES, 6.0, value);
            return;
        }
        if self.y > BOTTOM - 24.0 {
            self.turn();
        }
        let top = self.y;
        self.column(NAMES - 2.0, 4.5, name);
        let below = self.y;
        (self.x, self.y) = (MARGIN + NAMES, top);
        self.pen(Weight::Bold, 11.0, INK);
        self.column(WIDTH - NAMES, 6.0, value);
        self.y = self.y.max(below);
        self.feed(1.0);
    }

    /// A detail of the field above it.
    pub(super) fn detail(&mut self, text: &str) {
        self.pen(Weight::Regular, 8.5, MUTED);
        self.x += NAMES;
        self.column(WIDTH - NAMES, 4.5, text);
    }

    /// What one row costs: the text on the left, and the amount in a column on the right.
    pub(super) fn row(&mut self, text: &str, amount: &str, weight: Weight) {
        const AMOUNTS: f64 = 42.0;

        self.pen(weight, 10.0, INK);
        self.keep_together(6.0);
        self.at_the_end(AMOUNTS, 6.0, amount);
        self.column(WIDTH - AMOUNTS, 6.0, text);
    }

    pub(super) fn heading(&mut self, text: &str) {
        self.pen(Weight::Bold, 10.0, BRAND);
        self.line(6.0, text, Align::Left);
    }

    /// Puts a logo at the left, and what follows on the same line. `false` when it is no picture we can read.
    pub(super) fn logo(&mut self, logo: Logo) -> bool {
        let read = if logo.content_type == "image/jpeg" {
            Image::from_jpeg
        } else {
            Image::from_png
        };
        read(logo.data.into(), false).is_ok_and(|picture| self.place(picture, LOGO))
    }

    /// Puts a JPEG here, as large as `room` allows. `false` when it cannot be read.
    pub(super) fn photo(&mut self, jpeg: &[u8], room: (f64, f64)) -> bool {
        let picture = Image::from_jpeg(jpeg.to_vec().into(), false);
        picture.is_ok_and(|picture| self.place(picture, room))
    }

    fn place(&mut self, picture: Image, room: (f64, f64)) -> bool {
        let (across, down) = picture.size();
        if across == 0 || down == 0 {
            return false;
        }
        let (across, down) = (f64::from(across), f64::from(down));
        let (mut width, mut height) = (room.0, room.0 * down / across);
        if height > room.1 {
            (width, height) = (room.1 * across / down, room.1);
        }
        let (x, y) = (self.x, self.y);
        self.sheet().pictures.push(Placed {
            x,
            y,
            width,
            height,
            picture,
        });
        true
    }

    fn turn(&mut self) {
        self.sheets.push(Sheet::default());
        self.y = MARGIN;
        self.feed(0.0);
    }

    fn sheet(&mut self) -> &mut Sheet {
        self.sheets.last_mut().expect("a paper has a sheet from the start")
    }

    fn face(&self) -> &'static Face {
        Face::with(self.weight == Weight::Bold)
    }

    fn width_of(&self, text: &str) -> f64 {
        let width: u32 = text.chars().map(|letter| self.face().letter(letter).1).sum();
        f64::from(width) * (self.size / POINTS) / 1000.0
    }

    /// The file. It takes some milliseconds of computing.
    pub fn to_pdf(&self, language: &str) -> Result<Vec<u8>> {
        let mut document = Document::new();
        document.set_metadata(
            Metadata::new()
                .title(self.title.clone())
                .creator("ArabiaBeds".to_owned())
                .language(language.to_owned()),
        );
        let (width, height) = (points(SHEET.0), points(SHEET.1));
        for sheet in &self.sheets {
            let settings = PageSettings::from_wh(width, height).expect("the size of A4 is one");
            let mut page = document.start_page_with(settings);
            let mut surface = page.surface();
            for placed in &sheet.pictures {
                if let Some(size) = Size::from_wh(points(placed.width), points(placed.height)) {
                    surface.push_transform(&Transform::from_translate(points(placed.x), points(placed.y)));
                    surface.draw_image(placed.picture.clone(), size);
                    surface.pop();
                }
            }
            surface.set_fill(None);
            surface.set_stroke(Some(Stroke {
                paint: paint(RULE).into(),
                width: HAIRLINE as f32,
                ..Stroke::default()
            }));
            for (x, y) in &sheet.rules {
                let mut path = PathBuilder::new();
                path.move_to(points(*x), points(*y));
                path.line_to(points(x + WIDTH), points(*y));
                if let Some(path) = path.finish() {
                    surface.draw_path(&path);
                }
            }
            surface.set_stroke(None);
            for line in &sheet.texts {
                surface.set_fill(Some(Fill {
                    paint: paint(line.color).into(),
                    ..Fill::default()
                }));
                let face = Face::with(line.is_bold);
                surface.draw_glyphs(
                    Point::from_xy(points(line.x), points(line.y)),
                    &face.glyphs(&line.text),
                    face.font.clone(),
                    &line.text,
                    line.size as f32,
                    false,
                );
            }
            surface.finish();
            page.finish();
        }
        let file = document.finish();
        file.map_err(|error| Error::msg(format!("a PDF cannot be written: {error:?}")))
    }
}

/// One of the fonts, and how wide its letters are.
struct Face {
    font: Font,
    letters: Charmap<'static>,
    metrics: GlyphMetrics<'static>,
    units_per_em: f64,
}

impl Face {
    fn of(file: &'static [u8]) -> Self {
        const BROKEN: &str = "our own font can be read";

        let font = FontRef::new(file).expect(BROKEN);
        let metrics = font.glyph_metrics(FontSize::unscaled(), LocationRef::default());
        let units_per_em = font.metrics(FontSize::unscaled(), LocationRef::default()).units_per_em;
        Self {
            font: Font::new(file.into(), 0).expect(BROKEN),
            letters: font.charmap(),
            metrics,
            units_per_em: units_per_em.into(),
        }
    }

    fn with(is_bold: bool) -> &'static Self {
        if is_bold { &BOLD } else { &REGULAR }
    }

    /// The glyph of a letter, or the empty box for one the font does not have, and its width in thousandths of the size
    /// of the letters.
    fn letter(&self, letter: char) -> (skrifa::GlyphId, u32) {
        let glyph = self.letters.map(letter).unwrap_or(skrifa::GlyphId::NOTDEF);
        let width = self.metrics.advance_width(glyph).unwrap_or_default();
        (glyph, (f64::from(width) * 1000.0 / self.units_per_em).round() as u32)
    }

    fn glyphs(&self, text: &str) -> Vec<KrillaGlyph> {
        let glyph = |(at, letter): (usize, char)| {
            let (glyph, width) = self.letter(letter);
            let covers = at..at + letter.len_utf8();
            KrillaGlyph::new(
                GlyphId::new(glyph.to_u32()),
                width as f32 / 1000.0,
                0.0,
                0.0,
                0.0,
                covers,
                None,
            )
        };
        let visible = text.char_indices().filter(|(_, letter)| !letter.is_control());
        visible.map(glyph).collect()
    }
}

/// Breaks a text into lines of at most this width, at its last space when it has one.
fn broken(text: &str, most: u32, width_of: impl Fn(char) -> u32) -> Vec<String> {
    let letters: Vec<char> = text.chars().filter(|letter| *letter != '\r').collect();
    let end = letters
        .iter()
        .rposition(|letter| *letter != '\n')
        .map_or(0, |last| last + 1);
    let mut lines = Vec::new();
    let (mut start, mut at, mut width) = (0, 0, 0);
    let mut space = None;
    let mut take = |from: usize, to: usize| lines.push(letters[from..to].iter().collect());
    while at < end {
        let letter = letters[at];
        if letter == '\n' {
            take(start, at);
            at += 1;
            (start, width, space) = (at, 0, None);
            continue;
        }
        if letter == ' ' {
            space = Some(at);
        }
        width += width_of(letter);
        if width <= most {
            at += 1;
            continue;
        }
        if let Some(space) = space {
            take(start, space);
            at = space + 1;
        } else {
            // A line has at least one letter, however narrow it is.
            at = at.max(start + 1);
            take(start, at);
        }
        (start, width, space) = (at, 0, None);
    }
    take(start, end);
    lines
}

fn points(millimetres: f64) -> f32 {
    (millimetres * POINTS) as f32
}

fn paint([red, green, blue]: Color) -> rgb::Color {
    rgb::Color::new(red, green, blue)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_broken_at_its_spaces() {
        let lines = |text| broken(text, 5, |_| 1);
        assert_eq!(lines("one two three"), ["one", "two", "three"]);
        assert_eq!(lines("one t wo"), ["one t", "wo"]);
        assert_eq!(lines("seventeen"), ["seven", "teen"]);
        assert_eq!(lines("a\r\n\nb\n\n"), ["a", "", "b"]);
        assert_eq!(lines(""), [""]);
        assert_eq!(broken("ab", 0, |_| 1), ["a", "b", ""]);
    }

    #[test]
    fn what_does_not_fit_goes_on_at_the_next_sheet() {
        let mut paper = Paper::new("Made up".to_owned());
        for _ in 0..50 {
            paper.line(6.0, "Çift kişilik, ğüşıöç İ", Align::Left);
        }
        assert_eq!(paper.sheets.len(), 2);
        assert_eq!(paper.sheets[0].texts.len(), 43);
        assert_eq!(paper.sheets[1].texts[0].y, paper.sheets[0].texts[0].y);

        let file = paper.to_pdf("tr").unwrap();
        assert!(file.starts_with(b"%PDF-"));
        // Only the letters that are used go in.
        assert!(file.len() < 40_000, "{}", file.len());
    }
}
