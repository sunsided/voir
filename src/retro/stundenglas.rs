//! Room pictures of *Das Stundenglas* (Weltenschmiede, 1990, DOS/EGA): `BILDnn.BLD`.
//!
//! Each file is PackBits data that expands to four bit planes of 80 × 132 bytes, plane 0 first,
//! for a 640 × 132 picture in 16 colors. The colors live in `PALETTEN.BIN` beside the pictures:
//! one 32-byte block per picture, holding 16 EGA attribute values for day (even bytes) and night
//! (odd bytes). The layout follows the extraction tools that were checked against the original
//! game's screen.

use super::{EGA_DEFAULT, Indexed, Palette, ega_rgb, packbits, read, screen_aspect};
use crate::imaging::Loaded;
use std::path::{Path, PathBuf};

/// Picture width in pixels.
const WIDTH: usize = 640;
/// Picture height in pixels: the room view above the game's status area.
const HEIGHT: usize = 132;
/// Bytes per bit plane.
const PLANE: usize = WIDTH / 8 * HEIGHT;

/// Decodes the picture at `path`, with day and night palettes when `PALETTEN.BIN` is next to it.
///
/// # Errors
///
/// When the file cannot be read or expands to less than four planes.
pub fn load(path: &Path, _preview: crate::codecs::Preview<'_>) -> Result<Loaded, String> {
    let mut image = decode(&read(path, "Stundenglas")?)?;
    if let Some(number) = picture_number(path)
        && let Some(palettes) = palettes_beside(path)
            .and_then(|file| std::fs::read(file).ok())
            .and_then(|data| day_and_night(&data, number))
    {
        image.palettes.splice(0..0, palettes);
    }

    image.into_loaded("Das Stundenglas", "image/x-stundenglas-bld")
}

/// Decodes the pixels of a `.BLD` file held in memory, colored with the EGA default palette.
///
/// # Errors
///
/// When the data expands to less than four planes.
pub fn decode(data: &[u8]) -> Result<Indexed, String> {
    let planes = packbits(data, 4 * PLANE);
    if planes.len() < 4 * PLANE {
        return Err("Stundenglas picture data is truncated".into());
    }

    let indices = (0..WIDTH * HEIGHT)
        .map(|i| {
            let (byte, shift) = (i / 8, 7 - i % 8);
            (0..4).fold(0u8, |index, plane| {
                index | (((planes[plane * PLANE + byte] >> shift) & 1) << plane)
            })
        })
        .collect();

    Ok(Indexed {
        width: WIDTH as u32,
        height: HEIGHT as u32,
        indices,
        palettes: vec![ega("EGA default", &EGA_DEFAULT)],
        cycles: Vec::new(),
        aspect: screen_aspect(640, 350),
        transparent: None,
    })
}

/// The day and night palettes of picture `number` (1-based) from `PALETTEN.BIN` data.
pub fn day_and_night(data: &[u8], number: usize) -> Option<[Palette; 2]> {
    let block = data.get(number.checked_sub(1)? * 32..number * 32)?;
    let pick =
        |offset: usize| -> Vec<u8> { block.iter().skip(offset).step_by(2).copied().collect() };

    Some([ega("Day", &pick(0)), ega("Night", &pick(1))])
}

/// A palette from EGA attribute values; only their low six bits count.
fn ega(name: &str, values: &[u8]) -> Palette {
    Palette {
        name: name.into(),
        colors: values.iter().map(|&v| ega_rgb(v & 0x3F)).collect(),
    }
}

/// The picture number in a `BILDnn.BLD` file name.
fn picture_number(path: &Path) -> Option<usize> {
    let stem = path.file_stem()?.to_str()?;
    let digits = stem
        .get(..4)?
        .eq_ignore_ascii_case("BILD")
        .then(|| &stem[4..])?;

    digits.parse().ok().filter(|&n| n > 0)
}

/// `PALETTEN.BIN` in the picture's directory, in any letter case.
fn palettes_beside(path: &Path) -> Option<PathBuf> {
    std::fs::read_dir(path.parent()?)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("PALETTEN.BIN"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_four_planes_into_indices() {
        // Plane 0 all ones, plane 2 all ones, planes 1 and 3 zero: every pixel is index 5.
        let mut data = Vec::new();
        for value in [0xFF, 0x00, 0xFF, 0x00] {
            for _ in 0..PLANE / 128 {
                data.extend([0x81, value]);
            }

            data.extend([(0x100 - (PLANE % 128 - 1)) as u8, value]);
        }

        data.extend([0, 0, 0, 0]);
        let image = decode(&data).unwrap();
        assert!(image.indices.iter().all(|&i| i == 5));
        assert_eq!(image.aspect, Some(480.0 / 350.0));
        assert!(decode(&[0x81, 0]).is_err());
    }

    #[test]
    fn reads_day_and_night_palettes_for_a_picture() {
        let mut data = vec![0u8; 3 * 32];
        data[32] = 0x40 | 63;
        data[33] = 1;
        let [day, night] = day_and_night(&data, 2).unwrap();
        assert_eq!(day.colors[0], [255, 255, 255]);
        assert_eq!(night.colors[0], [0, 0, 170]);
        assert_eq!(day.colors.len(), 16);
        assert!(day_and_night(&data, 4).is_none());
        assert_eq!(picture_number(Path::new("/x/bild07.bld")), Some(7));
        assert_eq!(picture_number(Path::new("/x/IMAGES.BLD")), None);
    }
}
