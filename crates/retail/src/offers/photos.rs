//! The photos of the hotels in an offer.
//!
//! They are downloaded for each paper and never kept. The addresses are those a search had, so an agent cannot make this
//! server call another one. A photo that does not come, or not in time, is left out: the offer is good without it.
//!
//! On the paper a photo is four centimetres wide. It goes in as large as a printer can show, because the originals of
//! twenty hotels are too much for an e-mail.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::time::Duration;

use abeds_db::retail_offers::Line;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, ImageReader, Limits};
use laravel::http::client;
use laravel::stream::TryStreamExt as _;
use laravel::task;
use tokio::time::{Instant, timeout_at};

const MAX_FILE: usize = 2 << 20;
/// What a photo can take in memory while it is made smaller. A small file can hold a huge one.
const MAX_UNPACKED: u64 = 64 << 20;
/// In dots, for the longer side.
const SIDE: u32 = 640;
const QUALITY: u8 = 82;

/// How many are on their way at a time.
const AT_ONCE: usize = 6;
/// For one photo, and for all of them.
const PATIENCE: Duration = Duration::from_secs(5);
const PATIENCE_FOR_ALL: Duration = Duration::from_secs(15);

/// JPEG files, by the address of the original.
#[derive(Default)]
pub(crate) struct Photos(HashMap<String, Vec<u8>>);

impl Photos {
    pub async fn of(lines: &[Line]) -> Self {
        let end = Instant::now() + PATIENCE_FOR_ALL;
        let addresses = lines.iter().map(|line| line.image_url.clone());
        let addresses: HashSet<String> = addresses.filter(|url| url.starts_with("https://")).collect();
        let photos = task::map(addresses, AT_ONCE, async |url| {
            let end = end.min(Instant::now() + PATIENCE);
            let photo = timeout_at(end, download(&url)).await;
            let photo = photo.unwrap_or_else(|_| Err(laravel::Error::msg("it takes too long")));
            if let Err(error) = &photo {
                tracing::warn!(%error, url, "an offer is made without the photo of a hotel");
            }
            laravel::Result::<_>::Ok(photo.ok().map(|photo| (url, photo)))
        });
        Self(photos.await.unwrap_or_default().into_iter().flatten().collect())
    }

    pub fn get(&self, url: &str) -> Option<&[u8]> {
        self.0.get(url).map(Vec::as_slice)
    }
}

async fn download(url: &str) -> laravel::Result<Vec<u8>> {
    let mut chunks = client::get(url).ensure_successful().stream().await?.chunks();
    let mut file = Vec::new();
    while let Some(chunk) = chunks.try_next().await? {
        if file.len() + chunk.len() > MAX_FILE {
            return Err(laravel::Error::msg("it is too large"));
        }
        file.extend_from_slice(&chunk);
    }
    task::spawn_blocking(move || smaller(&file)).await?
}

fn smaller(file: &[u8]) -> laravel::Result<Vec<u8>> {
    let format = image::guess_format(file)?;
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
        return Err(laravel::Error::msg("it is neither a PNG nor a JPEG"));
    }
    let mut reader = ImageReader::with_format(Cursor::new(file), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_UNPACKED);
    reader.limits(limits);
    let mut photo = reader.decode()?;
    if photo.width().max(photo.height()) > SIDE {
        photo = photo.thumbnail(SIDE, SIDE);
    }
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, QUALITY).encode_image(&photo.into_rgb8())?;
    Ok(jpeg)
}

#[cfg(test)]
mod tests {
    use image::DynamicImage;

    use super::*;

    fn file(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
        let mut file = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(width, height)
            .write_to(&mut file, format)
            .unwrap();
        file.into_inner()
    }

    #[test]
    fn a_photo_goes_in_as_a_small_jpeg() {
        let size = |file: &[u8]| {
            let photo = image::load_from_memory_with_format(&smaller(file).unwrap(), ImageFormat::Jpeg);
            photo.map(|photo| (photo.width(), photo.height())).unwrap()
        };
        assert_eq!(size(&file(2000, 1000, ImageFormat::Jpeg)), (640, 320));
        assert_eq!(size(&file(30, 40, ImageFormat::Png)), (30, 40));

        assert!(smaller(b"GIF89a").is_err());
        assert!(smaller(&file(30, 40, ImageFormat::Png)[..60]).is_err());
        assert!(smaller(&file(6000, 6000, ImageFormat::Png)).is_err());
    }
}
