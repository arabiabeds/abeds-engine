//! Reads a list of values separated by commas, as a spreadsheet writes it.
//!
//! It is strict about quotes. Read generously, one quote too many swallows the lines behind it, and nobody notices that
//! they are missing.
//!
//! [`records`] reads a text at once, and [`records_of`] one that somebody else has written. [`Table`] goes through a file
//! that may be larger than the memory.

use std::collections::HashMap;
use std::fmt;
use std::io::BufRead;

use abeds_db::{Error, Result};

/// One record. A value in quotes can hold line breaks, so a record can go over several lines.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Record {
    /// The line of the file it starts on, from 1.
    pub line: usize,
    pub values: Vec<String>,
}

/// Where a file cannot be read, and why.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Mistake {
    line: usize,
    /// In bytes, from 1.
    column: usize,
    message: &'static str,
}

impl fmt::Display for Mistake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "parse error on line {}, column {}: {}",
            self.line, self.column, self.message
        )
    }
}

/// The records of a file. The mark that Excel puts at the start of a file is no part of the first value.
pub(crate) fn records(text: &str) -> std::result::Result<Vec<Record>, Mistake> {
    read(Reader::new(text))
}

/// The records of a file whose values stand between other signs than commas. A quote inside a value is no mistake there
/// unless the value itself stands in quotes, because a hotel may be called `Hotel "Paradise"`.
pub(crate) fn records_of(text: &str, separator: char) -> std::result::Result<Vec<Record>, Mistake> {
    read(Reader {
        separator,
        quotes_are_text: true,
        ..Reader::new(text)
    })
}

fn read(mut reader: Reader<'_>) -> std::result::Result<Vec<Record>, Mistake> {
    let mut records = Vec::new();
    while !reader.rest.is_empty() {
        let line = reader.line;
        let mut values = vec![reader.value()?];
        while reader.rest.starts_with(reader.separator) {
            reader.take(reader.separator.len_utf8());
            values.push(reader.value()?);
        }
        reader.take(line_end(reader.rest).unwrap_or(0));
        records.push(Record { line, values });
    }
    Ok(records)
}

/// A file whose first record names its columns.
pub(crate) struct Table<R> {
    file: R,
    /// How many lines are read.
    lines: usize,
    columns: HashMap<String, usize>,
}

/// A record of a [`Table`].
pub(crate) struct Row<'a> {
    columns: &'a HashMap<String, usize>,
    record: Record,
}

impl<R: BufRead> Table<R> {
    /// Fails when the file has not all of the `needed` columns.
    pub fn open(file: R, needed: &[&str]) -> Result<Self> {
        let mut table = Self {
            file,
            lines: 0,
            columns: HashMap::new(),
        };
        let header = table.record()?.ok_or_else(|| Error::msg("the file is empty"))?;
        let names = header.values.iter().map(|name| name.trim().to_lowercase());
        table.columns = names.zip(0..).collect();
        match needed.iter().find(|name| !table.columns.contains_key(**name)) {
            Some(missing) => Err(Error::msg(format!("the file has no column \"{missing}\""))),
            None => Ok(table),
        }
    }

    pub fn next(&mut self) -> Result<Option<Row<'_>>> {
        let record = self.record()?;
        Ok(record.map(|record| Row {
            columns: &self.columns,
            record,
        }))
    }

    /// How many lines are read.
    pub fn lines(&self) -> usize {
        self.lines
    }

    fn record(&mut self) -> Result<Option<Record>> {
        let before = self.lines;
        let mut text = String::new();
        let mut quotes = 0;
        loop {
            let start = text.len();
            if self.file.read_line(&mut text)? == 0 {
                break;
            }
            self.lines += 1;
            quotes += text[start..].matches('"').count();
            // Until its quote is closed, a value goes on in the next line.
            if quotes % 2 == 0 {
                break;
            }
        }
        let record = records(&text).map_err(|mistake| {
            let line = before + mistake.line;
            Error::msg(Mistake { line, ..mistake }.to_string())
        })?;
        Ok(record.into_iter().next().map(|record| {
            let line = before + record.line;
            Record { line, ..record }
        }))
    }
}

impl Row<'_> {
    /// Without the spaces around it. Empty when the file has no such column, or the record ends before it.
    pub fn get(&self, column: &str) -> &str {
        let value = self.columns.get(column).and_then(|at| self.record.values.get(*at));
        value.map_or("", |value| value.trim())
    }
}

struct Reader<'a> {
    rest: &'a str,
    line: usize,
    column: usize,
    separator: char,
    /// Whether a quote may stand inside a value without quotes.
    quotes_are_text: bool,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            rest: text.strip_prefix('\u{feff}').unwrap_or(text),
            line: 1,
            column: 1,
            separator: ',',
            quotes_are_text: false,
        }
    }

    fn value(&mut self) -> std::result::Result<String, Mistake> {
        if !self.rest.starts_with('"') {
            let end = self.rest.find([self.separator, '\n']).unwrap_or(self.rest.len());
            if !self.quotes_are_text
                && let Some(at) = self.rest[..end].find('"')
            {
                self.take(at);
                return Err(self.mistake("bare \" in non-quoted field"));
            }
            let value = self.take(end);
            return Ok(value.strip_suffix('\r').unwrap_or(value).to_owned());
        }
        self.take(1);
        let mut value = String::new();
        loop {
            let Some(end) = self.rest.find('"') else {
                self.take(self.rest.len());
                return Err(self.mistake(NO_END));
            };
            value.push_str(self.take(end));
            let quote = self.mistake(NO_END);
            self.take(1);
            if self.rest.starts_with('"') {
                // Two quotes stand for one.
                value.push_str(self.take(1));
            } else if self.rest.starts_with(self.separator) || line_end(self.rest).is_some() {
                return Ok(value);
            } else {
                return Err(quote);
            }
        }
    }

    fn take(&mut self, length: usize) -> &'a str {
        let (taken, rest) = self.rest.split_at(length);
        self.rest = rest;
        self.line += taken.matches('\n').count();
        self.column = match taken.rfind('\n') {
            Some(at) => length - at,
            None => self.column + length,
        };
        taken
    }

    fn mistake(&self, message: &'static str) -> Mistake {
        Mistake {
            line: self.line,
            column: self.column,
            message,
        }
    }
}

const NO_END: &str = "extraneous or missing \" in quoted-field";

/// How long the end of a line is, when there is one here. The end of the file is one, too.
fn line_end(rest: &str) -> Option<usize> {
    let end = ["\r\n", "\n"].into_iter().find(|end| rest.starts_with(end));
    end.map(str::len)
        .or_else(|| ["", "\r"].contains(&rest).then_some(rest.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(text: &str) -> Vec<(usize, Vec<String>)> {
        let records = records(text).unwrap();
        records.into_iter().map(|record| (record.line, record.values)).collect()
    }

    fn mistake(text: &str) -> String {
        records(text).unwrap_err().to_string()
    }

    #[test]
    fn values_come_with_the_line_they_start_on() {
        let text = "\u{feff}a,b\r\n\n\"1, \"\"2\"\"\r\n3\",\"\"\r\n x ,\"y\"";
        assert_eq!(
            values(text),
            [
                (1, vec!["a".to_owned(), "b".to_owned()]),
                (2, vec![String::new()]),
                (3, vec!["1, \"2\"\r\n3".to_owned(), String::new()]),
                (5, vec![" x ".to_owned(), "y".to_owned()]),
            ]
        );
        assert_eq!(values(""), []);
        assert_eq!(values("a,"), [(1, vec!["a".to_owned(), String::new()])]);
    }

    #[test]
    fn a_quote_out_of_place_is_named_by_its_position() {
        let bare = "parse error on line 2, column 4: bare \" in non-quoted field";
        assert_eq!(mistake("a,b\nx,y\"z\n"), bare);
        let inside = "parse error on line 2, column 4: extraneous or missing \" in quoted-field";
        assert_eq!(mistake("a,b\n\"xy\"z,1\n"), inside);
        let open = "parse error on line 2, column 6: extraneous or missing \" in quoted-field";
        assert_eq!(mistake("a,b\nx,\"yz"), open);
    }

    #[test]
    fn another_sign_can_separate_the_values() {
        let values = |text| {
            let records = records_of(text, ';')?;
            Ok::<_, Mistake>(Vec::from_iter(records.into_iter().map(|record| record.values)))
        };
        let read = values("1;Hotel \"Paradise\", Side;\"a;b\"\n").unwrap();
        assert_eq!(read, [["1", "Hotel \"Paradise\", Side", "a;b"]]);
        let inside = "parse error on line 1, column 9: extraneous or missing \" in quoted-field";
        assert_eq!(values("1;\"Hotel\" Side;2\n").unwrap_err().to_string(), inside);
    }

    #[test]
    fn a_table_is_read_by_the_names_of_its_columns() -> Result<()> {
        let file = "\u{feff}Id, WKT ,name\r\n1,\"POINT\n(0 0)\", A \r\n2\r\n";
        let mut table = Table::open(file.as_bytes(), &["id", "wkt"])?;
        let first = table.next()?.unwrap();
        let values = ["id", "wkt", "name", "height"].map(|column| first.get(column).to_owned());
        assert_eq!(values, ["1", "POINT\n(0 0)", "A", ""]);
        assert_eq!(table.lines(), 3);
        let second = table.next()?.unwrap();
        assert_eq!((second.get("id"), second.get("wkt")), ("2", ""));
        assert!(table.next()?.is_none());
        Ok(())
    }

    #[test]
    fn a_table_says_what_is_missing_and_where_it_is_broken() -> Result<()> {
        let refusal = |file: &str| {
            Table::open(file.as_bytes(), &["id", "wkt"])
                .map(drop)
                .unwrap_err()
                .to_string()
        };
        assert_eq!(refusal(""), "the file is empty");
        assert_eq!(refusal("id,name\n"), "the file has no column \"wkt\"");

        let mut table = Table::open(&b"id,wkt\n1,a\n2,b\"c\n3,d\n"[..], &["id"])?;
        table.next()?;
        let broken = "parse error on line 3, column 4: bare \" in non-quoted field";
        assert_eq!(table.next().map(drop).unwrap_err().to_string(), broken);
        Ok(())
    }
}
