//! A photo as a number of 64 bits: the difference hash, or dHash.
//!
//! The photo is shrunk to 9 by 8 grey cells, and every bit says whether a cell is brighter than the one to its right. It
//! stays nearly the same when a supplier scales a photo or saves it again.
//!
//! The Go service writes the same numbers into the same table. In an even area, such as a white sky, two cells differ by
//! nothing but the rounding of their sums. So the sums here run in its order.

use std::io::Cursor;

use image::{ImageFormat, ImageReader, Limits};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// The longest side of a photo that is read, in pixels. A small file can hold a huge one.
const SIDE: usize = 8_000;
const UNPACKED: u64 = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Photo {
    pub hash: u64,
    pub width: usize,
    pub height: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unreadable {
    /// Neither a JPEG nor a PNG.
    Unsupported,
    Broken,
}

impl Photo {
    pub fn read(file: &[u8]) -> Result<Self, Unreadable> {
        match image::guess_format(file) {
            Ok(ImageFormat::Jpeg) => jpeg(file),
            Ok(ImageFormat::Png) => png(file),
            _ => Err(Unreadable::Unsupported),
        }
    }

    /// `grey` tells how bright a pixel is, by its column and its line.
    fn new(width: usize, height: usize, grey: impl Fn(usize, usize) -> f64) -> Self {
        let (columns, lines) = (cells::<9>(width), cells::<8>(height));
        let shrunk = |line| columns.each_ref().map(|cell| cell.mean(|column| grey(column, line)));
        let shrunk = Vec::from_iter((0..height).map(shrunk));
        let mut hash = 0;
        for cell in &lines {
            let line: [f64; 9] = std::array::from_fn(|column| cell.mean(|line| shrunk[line][column]));
            for pair in line.windows(2) {
                hash = hash << 1 | u64::from(pair[0] > pair[1]);
            }
        }
        Self { hash, width, height }
    }
}

/// A JPEG stores how bright a pixel is apart from its colour, so nothing else is unpacked.
fn jpeg(file: &[u8]) -> Result<Photo, Unreadable> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::Luma)
        .set_max_width(SIDE)
        .set_max_height(SIDE);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(file), options);
    let pixels = decoder.decode().map_err(|_| Unreadable::Broken)?;
    let (width, height) = decoder.dimensions().ok_or(Unreadable::Broken)?;
    if width == 0 || pixels.len() != width * height {
        return Err(Unreadable::Broken);
    }
    let grey = |column, line| f64::from(pixels[line * width + column]);
    Ok(Photo::new(width, height, grey))
}

fn png(file: &[u8]) -> Result<Photo, Unreadable> {
    let mut reader = ImageReader::with_format(Cursor::new(file), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_alloc = Some(UNPACKED);
    reader.limits(limits);
    let photo = reader.decode().map_err(|_| Unreadable::Broken)?.into_rgb8();
    let grey = |column: usize, line: usize| {
        let [red, green, blue] = photo
            .get_pixel(column as u32, line as u32)
            .0
            .map(|part| f64::from(part) * 257.0);
        (0.299 * red + 0.587 * green + 0.114 * blue) / 257.0
    };
    Ok(Photo::new(photo.width() as usize, photo.height() as usize, grey))
}

/// The pixels that a cell covers along one side of the photo.
struct Cell {
    first: usize,
    /// The part that each of them has in the mean. Of the outer ones a cell may cover only a piece.
    shares: Vec<f64>,
}

/// Divides `pixels` among `N` cells of equal width.
fn cells<const N: usize>(pixels: usize) -> [Cell; N] {
    let width = pixels as f64 / N as f64;
    std::array::from_fn(|cell| {
        let (start, end) = (cell as f64 * width, (cell + 1) as f64 * width);
        let first = start.floor() as usize;
        let last = (end.ceil() as usize).clamp(first + 1, pixels.max(first + 1));
        let covered = |pixel| (end.min((pixel + 1) as f64) - start.max(pixel as f64)).max(0.0);
        let covered = Vec::from_iter((first..last).map(covered));
        let all: f64 = covered.iter().sum();
        Cell {
            first,
            shares: covered.into_iter().map(|part| part / all).collect(),
        }
    })
}

impl Cell {
    fn mean(&self, value: impl Fn(usize) -> f64) -> f64 {
        let parts = self.shares.iter().zip(self.first..);
        parts.fold(0.0, |sum, (share, pixel)| sum + value(pixel) * share)
    }
}

#[cfg(test)]
mod tests {
    use image::{DynamicImage, Rgb, RgbImage};

    use super::*;

    fn file(photo: &RgbImage, format: ImageFormat) -> Vec<u8> {
        let mut file = Cursor::new(Vec::new());
        DynamicImage::from(photo.clone()).write_to(&mut file, format).unwrap();
        file.into_inner()
    }

    /// Dark at the left and bright at the right, but for a dark window at the right of the upper half.
    fn house(width: u32, height: u32) -> RgbImage {
        RgbImage::from_fn(width, height, |x, y| {
            let is_window = x * 9 >= width * 7 && y * 2 < height;
            let grey = if is_window { 10 } else { (x * 200 / width + 20) as u8 };
            Rgb([grey, grey, grey])
        })
    }

    #[test]
    fn a_bit_says_that_it_gets_darker_to_the_right() {
        let photo = Photo::read(&file(&house(90, 80), ImageFormat::Png)).unwrap();
        assert_eq!((photo.width, photo.height), (90, 80));
        assert_eq!(photo.hash, 0x0202_0202_0000_0000);
    }

    #[test]
    fn a_photo_stays_the_same_when_it_is_scaled_and_saved_again() {
        let large = Photo::read(&file(&house(1000, 700), ImageFormat::Png)).unwrap();
        let small = Photo::read(&file(&house(350, 245), ImageFormat::Jpeg)).unwrap();
        assert!((large.hash ^ small.hash).count_ones() <= 2, "{large:x?} {small:x?}");
    }

    #[test]
    fn a_photo_can_be_smaller_than_the_cells() {
        let photo = Photo::read(&file(&house(3, 2), ImageFormat::Png)).unwrap();
        assert_eq!((photo.width, photo.height), (3, 2));
    }

    #[test]
    fn what_is_no_photo_is_refused() {
        assert_eq!(Photo::read(b"<html>"), Err(Unreadable::Unsupported));
        assert_eq!(Photo::read(b"RIFF\0\0\0\0WEBPVP8 "), Err(Unreadable::Unsupported));
        assert_eq!(
            Photo::read(b"\xff\xd8\xff\xe0 and nothing more"),
            Err(Unreadable::Broken)
        );
        let huge = file(&RgbImage::new(6_000, 6_000), ImageFormat::Png);
        assert_eq!(Photo::read(&huge), Err(Unreadable::Broken));
    }
}
