//! The picture an agency has on its documents.
//!
//! Anybody can send any file, and it ends up in the documents of others. So only a PNG or a JPEG is taken, known by
//! its first bytes and never by what the sender calls it, and only after it could be read to the end. A PNG is written
//! anew, which leaves out everything in it that is not the picture. A JPEG would lose quality and stays as it is.

use std::io::Cursor;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_db::Result;
use abeds_db::retail_logos::{self, Logo};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::{DynamicImage, ImageFormat, ImageReader};

use crate::{RetailService, input, no_such, reach, require};

const MAX_FILE: usize = 512 << 10;
/// The most the table takes.
const MAX_STORED: usize = 1 << 20;
const SIDE: std::ops::RangeInclusive<u32> = 16..=2000;

impl RetailService {
    /// The agency's own logo, for everybody who can reach the agency: it is on what they hand to customers.
    pub async fn logo(&self, who: &RetailPrincipal, agency_id: i64) -> Result<Logo> {
        reach(who, agency_id).await?;
        retail_logos::find(agency_id).await?.ok_or_else(|| no_such("logo"))
    }

    /// `data` is the file in base64, also as the `data:` address a browser makes of one.
    pub async fn set_logo(&self, who: &RetailPrincipal, agency_id: i64, data: String) -> Result<()> {
        require(who, Permission::ManageSubagencies)?;
        reach(who, agency_id).await?;
        let logo = laravel::task::spawn_blocking(move || read(&data)).await?;
        let logo = logo.map_err(|reason| input::invalid("data", reason))?;
        retail_logos::store(agency_id, &logo, &who.actor()).await
    }

    pub async fn delete_logo(&self, who: &RetailPrincipal, agency_id: i64) -> Result<()> {
        require(who, Permission::ManageSubagencies)?;
        reach(who, agency_id).await?;
        retail_logos::delete(agency_id).await
    }
}

fn read(data: &str) -> std::result::Result<Logo, &'static str> {
    const UNREADABLE: &str = "the logo is not a readable image";

    let data = data.trim();
    let data = match data.split_once(',') {
        Some((address, data)) if address.starts_with("data:") => data,
        _ => data,
    };
    let file = STANDARD.decode(data.replace(['\r', '\n'], ""));
    let file = file.map_err(|_| "data must be the image, base64 encoded")?;
    if file.is_empty() {
        return Err("the logo is empty");
    }
    if file.len() > MAX_FILE {
        return Err("the logo is larger than 512 KB");
    }
    let format = match image::guess_format(&file) {
        Ok(format @ (ImageFormat::Png | ImageFormat::Jpeg)) => format,
        _ => return Err("the logo must be a PNG or a JPEG image"),
    };
    let reader = || ImageReader::with_format(Cursor::new(&file), format);
    // The size first: a small file can hold a picture that fills the memory.
    let (width, height) = reader().into_dimensions().map_err(|_| UNREADABLE)?;
    if !SIDE.contains(&width) || !SIDE.contains(&height) {
        return Err("the logo must be between 16 and 2000 pixels on each side");
    }
    let picture = reader().decode().map_err(|_| UNREADABLE)?;
    if format == ImageFormat::Jpeg {
        return Ok(Logo {
            content_type: "image/jpeg".to_owned(),
            data: file,
        });
    }
    match to_png(&picture) {
        Some(data) if data.len() <= MAX_STORED => Ok(Logo {
            content_type: "image/png".to_owned(),
            data,
        }),
        _ => Err("the logo could not be processed; use a smaller image"),
    }
}

fn to_png(picture: &DynamicImage) -> Option<Vec<u8>> {
    let mut png = Cursor::new(Vec::new());
    picture.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(png.into_inner())
}
