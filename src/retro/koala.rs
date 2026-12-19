//! Koala Painter multicolor bitmaps for the Commodore 64 (`.koa`, `.kla`).
//!
//! The file is a C64 memory image: a two-byte load address (usually `$6000`), 8000 bytes of
//! bitmap, 1000 bytes of screen RAM, 1000 bytes of color RAM and the background color: 10003
//! bytes. Each 4 × 8 cell picks four colors: the background, both nibbles of its screen RAM byte
//! and its color RAM byte. Pixels are two bits, twice as wide as tall, so the 160 × 200 bitmap
//! is decoded as 320 × 200 with doubled pixels.

use super::{Indexed, Palette, read};
use crate::imaging::Loaded;
use std::path::Path;

/// Bitmap columns of 4-pixel-wide cells.
const COLUMNS: usize = 40;
/// Bitmap rows of 8-pixel-high cells.
const ROWS: usize = 25;
/// Offset of the bitmap after the load address.
const BITMAP: usize = 2;
/// Offset of screen RAM.
const SCREEN: usize = BITMAP + 8000;
/// Offset of color RAM.
const COLOR: usize = SCREEN + 1000;
/// Offset of the background color.
const BACKGROUND: usize = COLOR + 1000;

/// Philip "Pepto" Timmermann's measured PAL palette, as VICE ships it in `pepto-pal.vpl`.
const PEPTO: [u32; 16] = [
    0x000000, 0xFFFFFF, 0x68372B, 0x70A4B2, 0x6F3D86, 0x588D43, 0x352879, 0xB8C76F, 0x6F4F25,
    0x433900, 0x9A6759, 0x444444, 0x6C6C6C, 0x9AD284, 0x6C5EB5, 0x959595,
];
/// The Colodore palette, as VICE ships it in `colodore.vpl`.
const COLODORE: [u32; 16] = [
    0x000000, 0xFFFFFF, 0x96282E, 0x5BD6CE, 0x9F2DAD, 0x41B936, 0x2724C4, 0xEFF347, 0x9F4815,
    0x5E3500, 0xDA5F66, 0x474747, 0x787878, 0x91FF84, 0x6864FF, 0xAEAEAE,
];

/// Decodes the Koala Painter file at `path`.
///
/// # Errors
///
/// When the file cannot be read or is shorter than a Koala picture.
pub fn load(path: &Path, _preview: crate::codecs::Preview<'_>) -> Result<Loaded, String> {
    decode(&read(path, "Koala")?)?.into_loaded("Koala Painter", "image/x-koala")
}

/// Decodes a Koala Painter file held in memory.
///
/// # Errors
///
/// When the data is shorter than a Koala picture (10003 bytes).
pub fn decode(data: &[u8]) -> Result<Indexed, String> {
    if data.len() < BACKGROUND + 1 {
        return Err("Not a Koala Painter picture: too short".into());
    }

    let (width, height) = (COLUMNS * 8, ROWS * 8);
    let indices = (0..width * height)
        .map(|i| {
            let (x, y) = (i % width / 2, i / width);
            let cell = y / 8 * COLUMNS + x / 4;
            let byte = data[BITMAP + cell * 8 + y % 8];
            match (byte >> (6 - 2 * (x % 4))) & 3 {
                0 => data[BACKGROUND] & 15,
                1 => data[SCREEN + cell] >> 4,
                2 => data[SCREEN + cell] & 15,
                _ => data[COLOR + cell] & 15,
            }
        })
        .collect();

    Ok(Indexed {
        width: width as u32,
        height: height as u32,
        indices,
        palettes: vec![
            palette("Pepto (PAL)", &PEPTO),
            palette("Colodore", &COLODORE),
        ],
        cycles: Vec::new(),
        aspect: None,
        transparent: None,
    })
}

/// A palette from `0xRRGGBB` values.
fn palette(name: &str, colors: &[u32; 16]) -> Palette {
    Palette {
        name: name.into(),
        colors: colors
            .iter()
            .map(|&c| [(c >> 16) as u8, (c >> 8) as u8, c as u8])
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_bit_pair_picks_its_cell_color() {
        let mut data = vec![0u8; BACKGROUND + 1];
        data[..2].copy_from_slice(&[0x00, 0x60]);
        // First cell, first row: bit pairs 00 01 10 11.
        data[BITMAP] = 0b00_01_10_11;
        data[SCREEN] = 0x52;
        data[COLOR] = 0xF7;
        data[BACKGROUND] = 6;
        let image = decode(&data).unwrap();
        assert_eq!((image.width, image.height), (320, 200));
        assert_eq!(image.indices[..8], [6, 6, 5, 5, 2, 2, 7, 7]);
        assert_eq!(image.palettes[0].colors[6], [0x35, 0x28, 0x79]);
        assert!(decode(&data[..9000]).is_err());
    }
}
