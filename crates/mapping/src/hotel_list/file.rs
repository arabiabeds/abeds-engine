//! Reads the list that a supplier has sent.

use std::collections::HashSet;
use std::fs;

use abeds_db::{Error, Result};
use abeds_matching::geo::Point;
use calamine::{Reader as _, open_workbook_auto};
use serde::{Deserialize, Serialize};

use super::positions::Anchor;
use super::settings::{Column, Columns, Format, Input};
use crate::csv;

/// A hotel in the list of a supplier.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Listed {
    /// Unique in the list. Every file of the job goes by it.
    pub external_id: String,
    pub name: String,
    /// What the file says, 0 when it says nothing. It can be on a scale of its own.
    pub lat_raw: f64,
    pub lon_raw: f64,
    pub city: String,
    pub country: String,
    /// Where the hotel is, once somebody has found out. Both are `None` when nobody can tell.
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub anchor: Anchor,
}

impl Listed {
    pub fn position(&self) -> Option<Point> {
        Point::new(self.lat?, self.lon?)
    }
}

pub(super) fn read(input: &Input) -> Result<Vec<Listed>> {
    let table = match input.format() {
        Format::Csv => text(input),
        Format::Workbook => sheet(input),
    };
    let listed = table.and_then(|table| hotels(table, &input.columns, input.has_header));
    listed.map_err(|error| Error::msg(format!("{}: {error}", input.path.display())))
}

fn text(input: &Input) -> Result<Vec<Vec<String>>> {
    let bytes = fs::read(&input.path)?;
    let text = String::from_utf8(bytes).map_err(|_| Error::msg("this is no UTF-8: save the file as UTF-8 first"))?;
    let records = csv::records_of(&text, input.delimiter).map_err(|mistake| Error::msg(mistake.to_string()))?;
    Ok(records.into_iter().map(|record| record.values).collect())
}

/// The cells of a sheet as text. A column that is empty in every row still counts, so that a position stays what it is.
fn sheet(input: &Input) -> Result<Vec<Vec<String>>> {
    let broken = |error: calamine::Error| Error::msg(error.to_string());
    let mut workbook = open_workbook_auto(&input.path).map_err(broken)?;
    let sheet = workbook.worksheet_range_at(input.sheet.get() - 1);
    let sheet = sheet.ok_or_else(|| Error::msg(format!("there is no sheet {}", input.sheet)))?;
    let sheet = sheet.map_err(broken)?;
    let Some(end) = sheet.end() else {
        return Ok(Vec::new());
    };
    let sheet = sheet.range((0, 0), end);
    let rows = sheet.rows();
    Ok(rows.map(|row| row.iter().map(ToString::to_string).collect()).collect())
}

/// The rows with a name. Without one there is nothing to find a hotel by.
fn hotels(mut table: Vec<Vec<String>>, columns: &Columns, has_header: bool) -> Result<Vec<Listed>> {
    table.retain(|row| row.iter().any(|cell| !cell.trim().is_empty()));
    if table.is_empty() {
        return Err(Error::msg("the file is empty"));
    }
    let header = if has_header { table.remove(0) } else { Vec::new() };
    let find = |column: &Option<Column>| column.as_ref().map(|column| column.find(&header)).transpose();
    let name = columns.name.find(&header)?;
    let [external_id, lat, lon, city, country] = [
        find(&columns.external_id)?,
        find(&columns.lat)?,
        find(&columns.lon)?,
        find(&columns.city)?,
        find(&columns.country)?,
    ];
    let mut listed = Vec::with_capacity(table.len());
    let mut taken = HashSet::new();
    for (row, number) in table.iter().zip(1..) {
        let cell = |at: Option<usize>| at.and_then(|at| row.get(at)).map_or("", |cell| cell.trim());
        let name = cell(Some(name));
        if name.is_empty() {
            continue;
        }
        let external_id = unique(clean_id(cell(external_id)), number, &mut taken);
        listed.push(Listed {
            external_id,
            name: name.to_owned(),
            lat_raw: number_in(cell(lat)),
            lon_raw: number_in(cell(lon)),
            city: cell(city).to_owned(),
            country: cell(country).to_owned(),
            ..Listed::default()
        });
    }
    Ok(listed)
}

/// An id that no other row has. One that is missing or there twice gets the number of its row, because two rows with one id
/// would become one hotel.
fn unique(id: &str, number: usize, taken: &mut HashSet<String>) -> String {
    let mut id = if id.is_empty() {
        format!("row{number}")
    } else {
        id.to_owned()
    };
    if taken.contains(&id) {
        id = format!("{id}#{number}");
    }
    taken.insert(id.clone());
    id
}

/// A spreadsheet can make 162015.0 of the id 162015, and the company catalogue does not know that one.
fn clean_id(id: &str) -> &str {
    let whole = id.strip_suffix(".0");
    let is_number = |digits: &&str| !digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_digit());
    whole.filter(is_number).unwrap_or(id)
}

/// The number in a cell, or 0, which stands for no position. A single comma is the sign before the decimals. Several ones
/// are between the thousands, and so is one beside a dot.
fn number_in(cell: &str) -> f64 {
    let mut digits: String = cell.split_whitespace().collect();
    let is_decimal = digits.matches(',').count() == 1 && !digits.contains('.');
    digits = digits.replace(',', if is_decimal { "." } else { "" });
    digits
        .parse()
        .ok()
        .filter(|number: &f64| number.is_finite())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns() -> Columns {
        serde_json::from_str(r#"{"name": "name", "external_id": "id", "lat": "lat", "lon": "lon", "city": 4}"#).unwrap()
    }

    #[test]
    fn a_spreadsheet_does_not_change_an_id() {
        let ids = ["162015.0", "162015", "AB12.0", "1.05", ".0", ""];
        assert_eq!(ids.map(clean_id), ["162015", "162015", "AB12.0", "1.05", ".0", ""]);
    }

    #[test]
    fn numbers_are_read_however_they_are_written() {
        let cells = [
            "37942333",
            "36,60125",
            "1,234.5",
            "37,942,333",
            "41 054",
            "n/a",
            "NaN",
            "",
        ];
        let numbers = [37942333.0, 36.60125, 1234.5, 37942333.0, 41054.0, 0.0, 0.0, 0.0];
        assert_eq!(cells.map(number_in), numbers);
    }

    #[test]
    fn every_hotel_has_an_id_of_its_own() -> Result<()> {
        let table = [
            &["", ""][..],
            &["id", "name", "lat", "lon", "town"],
            &["162015.0", "Güllü  Konakları", "37942333", "27434544", "Selçuk"],
            &["", "No Id Hotel"],
            &["162015", "Duplicate Id", "", ""],
            &["9", " ", "1", "1"],
        ];
        let table = table.map(|row| Vec::from_iter(row.iter().map(|cell| cell.to_string())));
        let listed = hotels(table.into(), &columns(), true)?;
        let ids = Vec::from_iter(
            listed
                .iter()
                .map(|hotel| (hotel.external_id.as_str(), hotel.name.as_str())),
        );
        assert_eq!(
            ids,
            [
                ("162015", "Güllü  Konakları"),
                ("row2", "No Id Hotel"),
                ("162015#3", "Duplicate Id")
            ]
        );
        assert_eq!(
            (listed[0].lat_raw, listed[0].lon_raw, &*listed[0].city),
            (37942333.0, 27434544.0, "Selçuk")
        );
        assert_eq!((listed[1].lat_raw, &*listed[1].city), (0.0, ""));
        Ok(())
    }
}
