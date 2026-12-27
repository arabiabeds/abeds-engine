//! A table as a file that a spreadsheet opens.

use std::fmt::Write as _;

use abeds_db::{Error, Result};
use rust_xlsxwriter::{Format as Style, Workbook, XlsxError};

pub(super) enum Cell {
    Text(String),
    Number(f64),
}

impl From<f64> for Cell {
    fn from(number: f64) -> Self {
        Self::Number(number)
    }
}

impl From<String> for Cell {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

pub(super) struct Table {
    /// What the sheet of a workbook is called.
    pub name: String,
    pub header: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Format {
    Csv,
    Xlsx,
}

/// A file to save.
#[derive(Debug)]
pub struct Export {
    pub filename: String,
    pub content_type: &'static str,
    pub contents: Vec<u8>,
}

impl Table {
    /// Writes the file away from the threads that answer requests.
    pub async fn export(self, format: Format, filename: String) -> Result<Export> {
        laravel::task::spawn_blocking(move || {
            Ok(match format {
                Format::Csv => Export {
                    filename: format!("{filename}.csv"),
                    content_type: "text/csv; charset=utf-8",
                    contents: self.to_csv().into_bytes(),
                },
                Format::Xlsx => Export {
                    filename: format!("{filename}.xlsx"),
                    content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                    contents: self.to_xlsx().map_err(Error::from)?,
                },
            })
        })
        .await?
    }

    /// The mark at the beginning makes Excel read the letters of other alphabets.
    fn to_csv(&self) -> String {
        let mut file = String::from('\u{feff}');
        write_line(&mut file, self.header.iter().map(Into::into));
        for row in &self.rows {
            write_line(&mut file, row.iter().map(Cell::as_csv));
        }
        file
    }

    fn to_xlsx(&self) -> Result<Vec<u8>, XlsxError> {
        let mut workbook = Workbook::new();
        let sheet = workbook.add_worksheet().set_name(&self.name)?;
        sheet.write_row_with_format(0, 0, &self.header, &Style::new().set_bold())?;
        for (row, cells) in (1..).zip(&self.rows) {
            for (column, cell) in (0..).zip(cells) {
                match cell {
                    Cell::Text(text) => sheet.write_string(row, column, text)?,
                    Cell::Number(number) => sheet.write_number(row, column, *number)?,
                };
            }
        }
        workbook.save_to_buffer()
    }
}

impl Cell {
    /// A spreadsheet takes a text that begins like a formula for one, and a guest can have typed it. Behind an
    /// apostrophe it stays a text.
    fn as_csv(&self) -> String {
        match self {
            Self::Number(number) => number.to_string(),
            Self::Text(text) if text.starts_with(['=', '+', '-', '@', '\t', '\r']) && text.parse::<f64>().is_err() => {
                format!("'{text}")
            }
            Self::Text(text) => text.clone(),
        }
    }
}

fn write_line(file: &mut String, fields: impl Iterator<Item = String>) {
    for (at, field) in fields.enumerate() {
        if at > 0 {
            file.push(',');
        }
        if field.contains([',', '"', '\r', '\n']) || field.starts_with(char::is_whitespace) {
            let _ = write!(file, "\"{}\"", field.replace('"', "\"\""));
        } else {
            file.push_str(&field);
        }
    }
    file.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        let text = |text: &str| Cell::from(text.to_owned());
        Table {
            name: "Rezervasyonlar".to_owned(),
            header: vec!["Misafir".to_owned(), "Tutar".to_owned()],
            rows: vec![
                vec![text("Ömer \"Bey\", Çınar"), Cell::from(1234.5)],
                vec![text("=HYPERLINK(\"x\")"), Cell::from(-0.1)],
                vec![text("-12.5"), Cell::from(300.0)],
                vec![text(" two\nlines"), Cell::from(0.0)],
            ],
        }
    }

    #[test]
    fn a_csv_file_holds_every_text_as_a_text() {
        let expected = "\u{feff}Misafir,Tutar\n\"Ömer \"\"Bey\"\", Çınar\",1234.5\n\"'=HYPERLINK(\"\"x\"\")\",-0.1\n\
                        -12.5,300\n\" two\nlines\",0\n";
        assert_eq!(table().to_csv(), expected);
    }

    #[test]
    fn a_workbook_is_a_zip_file() {
        assert!(table().to_xlsx().unwrap().starts_with(b"PK"));
    }
}
