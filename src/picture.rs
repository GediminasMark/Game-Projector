//! Platform-independent: the owner's picture for the output, read from a file.

use std::path::Path;

use image::imageops::FilterType;

/// The picture at `path`, scaled to cover `width`×`height` (the middle of it), as rows of BGRX.
pub fn load(path: &Path, width: u32, height: u32) -> Option<Vec<u8>> {
    // By content, not by the file's extension.
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let picture = reader.decode().ok()?.resize_to_fill(width, height, FilterType::Triangle);
    let mut pixels = picture.into_rgba8().into_raw();
    for px in pixels.as_chunks_mut::<4>().0 {
        // Over black where it's see-through.
        let alpha = u16::from(px[3]);
        for c in &mut px[..3] {
            *c = (u16::from(*c) * alpha / 255) as u8;
        }
        px.swap(0, 2);
    }
    Some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, picture: image::DynamicImage) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("game-projector-{}-{name}", std::process::id()));
        picture.save(&path).unwrap();
        path
    }

    #[test]
    fn covers_the_screen_in_windows_byte_order() {
        for name in ["a.png", "a.jpg", "a.webp", "a.bmp"] {
            let path = file(name, image::RgbImage::from_pixel(30, 10, image::Rgb([200, 100, 0])).into());
            let pixels = load(&path, 16, 9).unwrap();
            std::fs::remove_file(path).unwrap();
            assert_eq!(pixels.len(), 16 * 9 * 4);
            // JPEG isn't exact.
            for (got, want) in pixels[..3].iter().zip([0u8, 100, 200]) {
                assert!(got.abs_diff(want) < 6, "{name}: {:?}", &pixels[..3]);
            }
        }
    }

    #[test]
    fn a_bad_file_is_no_picture() {
        assert!(load(Path::new("Cargo.toml"), 16, 9).is_none());
        assert!(load(Path::new("no-such-file.png"), 16, 9).is_none());
    }
}
