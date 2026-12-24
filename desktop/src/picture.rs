//! The images of the clipboard: Windows uses bitmaps, the other devices use PNG or JPEG.

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, ImageResult, Limits, Rgba, RgbaImage};
use std::io::Cursor;
use std::path::Path;

/// The side of a small picture: a notification is not larger.
const SMALL: u32 = 728;

/// A bitmap of Windows, as a PNG file.
pub(crate) fn png_from_bitmap(bitmap: &[u8]) -> ImageResult<Vec<u8>> {
    let picture = image::load_from_memory_with_format(bitmap, ImageFormat::Bmp)?;
    write(&DynamicImage::ImageRgb8(picture.into_rgb8()), ImageFormat::Png)
}

/// An image as Windows apps expect it.
pub(crate) struct Placed {
    /// Keeps the transparency, for the apps that can read it.
    pub(crate) png: Vec<u8>,
    /// For all the others.
    pub(crate) bitmap: Vec<u8>,
}

/// Prepares an image of any known type.
pub(crate) fn place(file: Vec<u8>) -> ImageResult<Placed> {
    let is_png = image::guess_format(&file)? == ImageFormat::Png;
    let picture = image::load_from_memory(&file)?;
    let bitmap =
        write(&DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(flat(&picture)).into_rgb8()), ImageFormat::Bmp)?;
    let png = if is_png { file } else { write(&picture, ImageFormat::Png)? };
    Ok(Placed { png, bitmap })
}

/// Reads a picture, unless it needs too much memory: a small file can promise a huge picture.
fn decoder(file: &Path) -> ImageResult<impl ImageDecoder> {
    let decoder = ImageReader::open(file)?.with_guessed_format()?.into_decoder()?;
    Limits::default().reserve(decoder.total_bytes())?;
    Ok(decoder)
}

/// A small version of a photo, in the direction it was taken.
pub(crate) fn thumbnail(file: &Path) -> ImageResult<Vec<u8>> {
    let mut decoder = decoder(file)?;
    let orientation = decoder.orientation()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    if picture.width() > SMALL || picture.height() > SMALL {
        picture = picture.thumbnail(SMALL, SMALL);
    }
    picture.apply_orientation(orientation);
    write(&DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(flat(&picture)).into_rgb8()), ImageFormat::Jpeg)
}

/// Without transparency: what was transparent would be black.
fn flat(picture: &DynamicImage) -> RgbaImage {
    let mut flat = RgbaImage::from_pixel(picture.width(), picture.height(), Rgba([255; 4]));
    image::imageops::overlay(&mut flat, &picture.to_rgba8(), 0, 0);
    flat
}

fn write(picture: &DynamicImage, format: ImageFormat) -> ImageResult<Vec<u8>> {
    let mut file = Cursor::new(Vec::new());
    picture.write_to(&mut file, format)?;
    Ok(file.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transparent_image_becomes_white_for_the_old_apps_only() {
        let picture = DynamicImage::ImageRgba8(RgbaImage::from_pixel(3, 2, Rgba([10, 20, 30, 0])));
        let png = write(&picture, ImageFormat::Png).unwrap();
        let placed = place(png.clone()).unwrap();
        assert!(placed.png == png);
        let back = image::load_from_memory(&png_from_bitmap(&placed.bitmap).unwrap()).unwrap().into_rgba8();
        assert_eq!((back.width(), back.height()), (3, 2));
        assert!(back.pixels().all(|pixel| pixel.0 == [255; 4]));
    }

    #[test]
    fn a_jpeg_is_also_given_as_png() {
        let picture = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(8, 8, image::Rgb([200, 100, 50])));
        let placed = place(write(&picture, ImageFormat::Jpeg).unwrap()).unwrap();
        assert_eq!(image::guess_format(&placed.png).unwrap(), ImageFormat::Png);
    }

    #[test]
    fn a_large_photo_becomes_small_and_a_small_one_stays() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("no extension");
        for (given, expected) in [((2000, 1000), (728, 364)), ((40, 30), (40, 30))] {
            let picture = DynamicImage::ImageRgba8(RgbaImage::new(given.0, given.1));
            std::fs::write(&file, write(&picture, ImageFormat::Png).unwrap()).unwrap();
            let small = image::load_from_memory(&thumbnail(&file).unwrap()).unwrap();
            assert_eq!((small.width(), small.height()), expected);
        }
    }

    #[test]
    fn a_small_file_cannot_take_all_the_memory() {
        // The start of a PNG file of 60000 x 60000 pixels: 14 GB once it is read.
        let mut start = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\xea\x60\0\0\xea\x60\x08\x06\0\0\0".to_vec();
        start.extend(0x80d2_7542_u32.to_be_bytes());
        start.extend(b"\0\0\0\x01IDAT");
        let file = tempfile::NamedTempFile::new().unwrap().into_temp_path();
        std::fs::write(&file, start).unwrap();
        assert!(matches!(decoder(&file).map(drop), Err(image::ImageError::Limits(_))));
    }

    #[test]
    fn something_else_is_refused() {
        assert!(place(b"not an image".to_vec()).is_err());
        assert!(png_from_bitmap(b"BM").is_err());
    }
}
