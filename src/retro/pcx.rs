//! ZSoft PC Paintbrush (`.pcx`): a 128-byte header, run-length coded scanlines, and for 256
//! colors a VGA palette appended at the end of the file.
//!
//! Supported: one plane of 1, 2, 4 or 8 bits per pixel, and the EGA layout of four 1-bit planes
//! per scanline. True-color PCX (three 8-bit planes) is left to other viewers.

use super::{EGA_DEFAULT, Indexed, Palette, ega_rgb, read, screen_aspect};
use crate::imaging::Loaded;
use std::path::Path;

/// Size of the fixed header.
const HEADER: usize = 128;
/// Marker byte before the 768-byte VGA palette at the end of a 256-color file.
const VGA_MARKER: u8 = 0x0C;

/// Decodes the PCX file at `path`.
///
/// # Errors
///
/// When the file cannot be read, is not a PCX file, uses an unsupported layout, or is
/// truncated.
pub fn load(path: &Path, _preview: crate::codecs::Preview<'_>) -> Result<Loaded, String> {
    decode(&read(path, "PCX")?)?.into_loaded("PCX", "image/vnd.zbrush.pcx")
}

/// The header fields the decoder needs.
struct Header {
    /// Bits per pixel in each plane: 1, 2, 4 or 8.
    bits: u8,
    /// Planes per scanline: 1, or 4 for EGA 16-color images.
    planes: u8,
    /// Bytes per scanline in each plane, at least enough for the width.
    bytes_per_line: usize,
    /// Image width, from the inclusive `xmin..=xmax` window.
    width: u32,
    /// Image height, from the inclusive `ymin..=ymax` window.
    height: u32,
}

impl Header {
    /// Reads and checks the header.
    fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() < HEADER || data[0] != 0x0A || data[2] != 1 {
            return Err("Not a run-length coded PCX file".into());
        }

        let word = |at: usize| u32::from(u16::from_le_bytes([data[at], data[at + 1]]));
        let (xmin, ymin, xmax, ymax) = (word(4), word(6), word(8), word(10));
        if xmax < xmin || ymax < ymin {
            return Err("PCX window is empty".into());
        }

        let header = Self {
            bits: data[3],
            planes: data[65],
            bytes_per_line: word(66) as usize,
            width: xmax - xmin + 1,
            height: ymax - ymin + 1,
        };
        crate::imaging::validate_size(header.width, header.height)?;
        let supported = matches!((header.planes, header.bits), (1, 1 | 2 | 4 | 8) | (4, 1));
        if !supported {
            return Err(format!(
                "PCX with {} planes of {} bits is not supported",
                header.planes, header.bits
            ));
        }

        if header.bytes_per_line * 8 < header.width as usize * usize::from(header.bits) {
            return Err("PCX scanlines are shorter than the image width".into());
        }

        Ok(header)
    }
}

/// Decodes a PCX file held in memory.
///
/// # Errors
///
/// See [`load`].
pub fn decode(data: &[u8]) -> Result<Indexed, String> {
    let header = Header::parse(data)?;
    let line = header.bytes_per_line * usize::from(header.planes);
    let size = line * header.height as usize;
    let packed = unpack(&data[HEADER..], size);
    if packed.len() < size {
        return Err("PCX image data is truncated".into());
    }

    let mut indices = Vec::with_capacity(header.width as usize * header.height as usize);
    for scanline in packed.chunks_exact(line) {
        indices.extend((0..header.width as usize).map(|x| pixel(&header, scanline, x)));
    }

    Ok(Indexed {
        width: header.width,
        height: header.height,
        indices,
        palettes: vec![palette(data, &header)],
        cycles: Vec::new(),
        aspect: screen_aspect(header.width, header.height),
        transparent: None,
    })
}

/// Expands PCX run-length data: a byte with both top bits set repeats the next byte by its low
/// six bits; any other byte is a literal.
fn unpack(data: &[u8], limit: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(limit);
    let mut bytes = data.iter().copied();
    while out.len() < limit {
        let Some(byte) = bytes.next() else { break };
        if byte & 0xC0 == 0xC0 {
            let Some(value) = bytes.next() else { break };
            out.resize(out.len() + usize::from(byte & 0x3F), value);
        } else {
            out.push(byte);
        }
    }

    out.truncate(limit);
    out
}

/// The palette index of pixel `x` in one decoded scanline (all planes).
fn pixel(header: &Header, scanline: &[u8], x: usize) -> u8 {
    let bit = |plane: usize, x: usize, bits: usize| {
        let offset = plane * header.bytes_per_line + x * bits / 8;
        let shift = 8 - bits - (x * bits % 8);
        (scanline[offset] >> shift) & ((1u16 << bits) - 1) as u8
    };
    if header.planes == 4 {
        return (0..4).fold(0, |index, plane| index | (bit(plane, x, 1) << plane));
    }

    bit(0, x, usize::from(header.bits))
}

/// The palette for `header`'s layout: the VGA palette at the end of 256-color files, the
/// header's 16 colors otherwise, with EGA defaults when those are all zero and black and white
/// for monochrome images.
fn palette(data: &[u8], header: &Header) -> Palette {
    let rgb = |bytes: &[u8]| bytes.as_chunks::<3>().0.to_vec();
    if header.bits == 8 {
        let start = data.len().saturating_sub(769);
        if data.len() >= HEADER + 769 && data[start] == VGA_MARKER {
            return named("VGA", rgb(&data[start + 1..]));
        }

        return named("Grayscale", (0..=255).map(|v| [v, v, v]).collect());
    }

    if header.bits == 1 && header.planes == 1 {
        return named("Monochrome", vec![[0, 0, 0], [255, 255, 255]]);
    }

    let colors = &data[16..64];
    if colors.iter().all(|&c| c == 0) {
        return named(
            "EGA default",
            EGA_DEFAULT.iter().map(|&v| ega_rgb(v)).collect(),
        );
    }

    named("File", rgb(colors))
}

/// A palette called `name`.
fn named(name: &str, colors: Vec<[u8; 3]>) -> Palette {
    Palette {
        name: name.into(),
        colors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A header for a `width` × `height` image with the given layout.
    fn header(width: u16, height: u16, bits: u8, planes: u8, bytes_per_line: u16) -> Vec<u8> {
        let mut h = vec![0u8; HEADER];
        h[..4].copy_from_slice(&[0x0A, 5, 1, bits]);
        h[8..10].copy_from_slice(&(width - 1).to_le_bytes());
        h[10..12].copy_from_slice(&(height - 1).to_le_bytes());
        h[65] = planes;
        h[66..68].copy_from_slice(&bytes_per_line.to_le_bytes());
        h
    }

    #[test]
    fn decodes_256_colors_with_runs_and_the_vga_palette() {
        let mut file = header(3, 2, 8, 1, 4);
        // Row 0: a run of three 0xC5 (a literal that needs a run of one would be 0xC1 0xC5),
        // then padding; row 1: literals 1, 2, 3 and padding.
        file.extend([0xC3, 0xC5, 0x00, 0x01, 0x02, 0x03, 0x00]);
        file.push(VGA_MARKER);
        file.extend((0..=255u8).flat_map(|i| [i, 0, 255 - i]));
        let image = decode(&file).unwrap();
        assert_eq!((image.width, image.height), (3, 2));
        assert_eq!(image.indices, [0xC5, 0xC5, 0xC5, 1, 2, 3]);
        assert_eq!(image.palettes[0].colors[2], [2, 0, 253]);
    }

    #[test]
    fn decodes_ega_planes_with_default_colors() {
        let mut file = header(8, 1, 1, 4, 1);
        // Planes 0 to 3 of one scanline: pixel 0 gets index 0b1111, pixel 7 index 0b0001.
        file.extend([0b1000_0001, 0b1000_0000, 0b1000_0000, 0b1000_0000]);
        let image = decode(&file).unwrap();
        assert_eq!(image.indices, [15, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(image.palettes[0].name, "EGA default");
        assert_eq!(image.palettes[0].colors[6], [170, 85, 0]);
    }

    #[test]
    fn rejects_other_files_and_true_color() {
        assert!(decode(b"GIF89a").is_err());
        assert!(decode(&header(2, 2, 8, 3, 2)).is_err());
    }
}
