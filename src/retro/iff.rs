//! Electronic Arts IFF pictures, as Deluxe Paint wrote them: `FORM` … `ILBM` (Amiga, bit planes
//! interleaved per row) and `FORM` … `PBM ` (DOS, one byte per pixel).
//!
//! Chunks read: `BMHD` (size, planes, masking, compression, page size), `CMAP` (palette),
//! `CRNG` (palette cycling ranges), `CAMG` (Amiga display mode) and `BODY`. Extra-Half-Brite
//! images get their 32 darker colors; HAM and true-color images are refused.

use super::{Cycle, Indexed, Palette, amiga_aspect, packbits, read};
use crate::imaging::Loaded;
use std::path::Path;

/// `CAMG` flag for Extra-Half-Brite: indices 32–63 show colors 0–31 at half brightness.
const EXTRA_HALF_BRITE: u32 = 0x80;
/// `CAMG` flag for Hold-And-Modify, which encodes color changes instead of indices.
const HOLD_AND_MODIFY: u32 = 0x800;
/// `CRNG` flag: the range cycles.
const CYCLE_ACTIVE: u16 = 1;
/// `CRNG` flag: the range cycles downward.
const CYCLE_REVERSE: u16 = 2;
/// Deluxe Paint's fastest cycling rate: 60 steps per second.
const MAX_RATE: u16 = 16384;

/// Decodes the IFF picture at `path`.
///
/// # Errors
///
/// When the file cannot be read, is not an ILBM or PBM picture, uses HAM or more than eight
/// planes, or is truncated.
pub fn load(path: &Path, _preview: crate::codecs::Preview<'_>) -> Result<Loaded, String> {
    let data = read(path, "IFF")?;
    let format = if data.get(8..12) == Some(b"PBM ") {
        "IFF PBM"
    } else {
        "IFF ILBM"
    };

    decode(&data)?.into_loaded(format, "image/x-ilbm")
}

/// The `BMHD` fields the decoder needs.
#[derive(Clone, Copy)]
struct Header {
    /// Image width in pixels.
    width: u16,
    /// Image height in pixels.
    height: u16,
    /// Bit planes, 1 to 8 (bytes per pixel in PBM is always one).
    planes: u8,
    /// 1 means an extra mask plane follows the color planes of each row; 2 means
    /// [`Self::transparent`] marks transparent pixels.
    masking: u8,
    /// 1 means each row is ByteRun1 (PackBits) coded.
    compression: u8,
    /// The transparent index when [`Self::masking`] is 2 (low byte of a big-endian word).
    transparent: u8,
    /// Page width the picture was drawn for.
    page_width: u16,
    /// Page height the picture was drawn for.
    page_height: u16,
}

impl Header {
    /// Reads a `BMHD` chunk.
    fn parse(body: &[u8]) -> Result<Self, String> {
        if body.len() < 20 {
            return Err("IFF BMHD chunk is too short".into());
        }

        let word = |at: usize| u16::from_be_bytes([body[at], body[at + 1]]);
        Ok(Self {
            width: word(0),
            height: word(2),
            planes: body[8],
            masking: body[9],
            compression: body[10],
            transparent: body[13],
            page_width: word(16),
            page_height: word(18),
        })
    }
}

/// The chunks of one picture, borrowed from the file.
#[derive(Default)]
struct Chunks<'a> {
    /// `BMHD`, required.
    header: Option<Header>,
    /// `CMAP` bytes, three per color.
    colors: &'a [u8],
    /// Parsed `CRNG` ranges that cycle.
    cycles: Vec<Cycle>,
    /// `CAMG` display mode flags.
    mode: u32,
    /// `BODY` bytes, required.
    body: Option<&'a [u8]>,
}

/// Decodes an IFF picture held in memory.
///
/// # Errors
///
/// See [`load`].
pub fn decode(data: &[u8]) -> Result<Indexed, String> {
    let chunky = match data.get(8..12) {
        Some(b"ILBM") if data.starts_with(b"FORM") => false,
        Some(b"PBM ") if data.starts_with(b"FORM") => true,
        _ => return Err("Not an IFF ILBM or PBM picture".into()),
    };
    let chunks = chunks(data)?;
    let header = chunks.header.ok_or("IFF picture has no BMHD chunk")?;
    let body = chunks.body.ok_or("IFF picture has no BODY chunk")?;
    if chunks.mode & HOLD_AND_MODIFY != 0 {
        return Err("Amiga HAM pictures are not supported".into());
    }

    if !(1..=8).contains(&header.planes) {
        return Err(format!(
            "IFF picture with {} planes is not supported",
            header.planes
        ));
    }

    crate::imaging::validate_size(u32::from(header.width), u32::from(header.height))?;

    let indices = if chunky {
        chunky_rows(&header, body)?
    } else {
        planar_rows(&header, body)?
    };

    Ok(Indexed {
        width: u32::from(header.width),
        height: u32::from(header.height),
        indices,
        palettes: vec![palette(chunks.colors, &header, chunks.mode)],
        cycles: chunks.cycles,
        aspect: amiga_aspect(u32::from(header.page_width), u32::from(header.page_height)),
        transparent: (header.masking == 2).then_some(header.transparent),
    })
}

/// Walks the chunks after the `FORM` header, keeping the ones the decoder reads.
fn chunks(data: &[u8]) -> Result<Chunks<'_>, String> {
    let mut found = Chunks::default();
    let mut at = 12;
    while at + 8 <= data.len() {
        let id = &data[at..at + 4];
        let size = u32::from_be_bytes([data[at + 4], data[at + 5], data[at + 6], data[at + 7]]);
        let start = at + 8;
        let end = start.saturating_add(size as usize).min(data.len());
        let body = &data[start..end];
        match id {
            b"BMHD" => found.header = Some(Header::parse(body)?),
            b"CMAP" => found.colors = body,
            b"CRNG" => found.cycles.extend(cycle(body)),
            b"CAMG" if body.len() >= 4 => {
                found.mode = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
            }
            b"BODY" => found.body = Some(body),
            _ => {}
        }

        at = end + (size as usize & 1);
    }

    Ok(found)
}

/// Reads a `CRNG` chunk: a pad word, rate, flags, then the low and high index. Ranges that do
/// not cycle (inactive, zero rate, above Deluxe Paint's top speed of 16384, or empty) are
/// dropped. Deluxe Paint leaves garbage in the pad word, and a flags word with bits beyond the
/// two defined ones marks such a leftover too.
fn cycle(body: &[u8]) -> Option<Cycle> {
    let &[
        _,
        _,
        rate_high,
        rate_low,
        flags_high,
        flags_low,
        low,
        high,
        ..,
    ] = body
    else {
        return None;
    };
    let rate = u16::from_be_bytes([rate_high, rate_low]);
    let flags = u16::from_be_bytes([flags_high, flags_low]);
    if flags & !(CYCLE_ACTIVE | CYCLE_REVERSE) != 0 {
        return None;
    }

    let cycles = flags & CYCLE_ACTIVE != 0 && (1..=MAX_RATE).contains(&rate) && low < high;

    cycles.then_some(Cycle {
        low,
        high,
        rate,
        reverse: flags & CYCLE_REVERSE != 0,
    })
}

/// Expands `body` to `size` bytes, decompressing it when the header says so.
fn unpack(header: &Header, body: &[u8], size: usize) -> Result<Vec<u8>, String> {
    let raw = match header.compression {
        0 => body[..size.min(body.len())].to_vec(),
        1 => packbits(body, size),
        other => return Err(format!("IFF compression {other} is not supported")),
    };
    if raw.len() < size {
        return Err("IFF picture data is truncated".into());
    }

    Ok(raw)
}

/// Decodes an ILBM body: per row, one word-aligned line per plane (plane 0 first), plus a mask
/// line when masking is 1.
fn planar_rows(header: &Header, body: &[u8]) -> Result<Vec<u8>, String> {
    let (width, height) = (usize::from(header.width), usize::from(header.height));
    let line = width.div_ceil(16) * 2;
    let lines = usize::from(header.planes) + usize::from(header.masking == 1);
    let raw = unpack(header, body, line * lines * height)?;
    let mut indices = Vec::with_capacity(width * height);
    for row in raw.chunks_exact(line * lines) {
        indices.extend((0..width).map(|x| {
            (0..usize::from(header.planes)).fold(0u8, |index, plane| {
                let bit = (row[plane * line + x / 8] >> (7 - x % 8)) & 1;
                index | (bit << plane)
            })
        }));
    }

    Ok(indices)
}

/// Decodes a PBM body: one byte per pixel, rows padded to an even length.
fn chunky_rows(header: &Header, body: &[u8]) -> Result<Vec<u8>, String> {
    let (width, height) = (usize::from(header.width), usize::from(header.height));
    let line = width + (width & 1);
    let raw = unpack(header, body, line * height)?;

    Ok(raw
        .chunks_exact(line)
        .flat_map(|row| &row[..width])
        .copied()
        .collect())
}

/// The `CMAP` colors. Old Amiga software stored 4-bit values in the high nibble (0xF0 for full
/// intensity), which are widened to 8 bits; Extra-Half-Brite adds the 32 half-bright colors.
fn palette(cmap: &[u8], header: &Header, mode: u32) -> Palette {
    let nibbles = !cmap.is_empty() && cmap.iter().all(|&v| v & 0x0F == 0);
    let widen = |v: u8| if nibbles { v | (v >> 4) } else { v };
    let mut colors: Vec<[u8; 3]> = cmap
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| c.map(widen))
        .collect();
    if colors.is_empty() {
        let levels = (1usize << header.planes) - 1;
        colors = (0..=levels)
            .map(|i| [(i * 255 / levels) as u8; 3])
            .collect();
    }

    if mode & EXTRA_HALF_BRITE != 0 && header.planes == 6 {
        colors.truncate(32);
        colors.resize(32, [0; 3]);
        let darker: Vec<[u8; 3]> = colors.iter().map(|c| c.map(|v| v / 2)).collect();
        colors.extend(darker);
    }

    Palette {
        name: "File".into(),
        colors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One IFF chunk: id, big-endian size, body and pad byte.
    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend(u32::try_from(body.len()).unwrap().to_be_bytes());
        out.extend(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }

        out
    }

    /// A `FORM` of `kind` holding `chunks`.
    fn form(kind: &[u8; 4], chunks: &[Vec<u8>]) -> Vec<u8> {
        let inner: Vec<u8> = kind.iter().copied().chain(chunks.concat()).collect();
        chunk(b"FORM", &inner)
    }

    /// A `BMHD` for a 320 × 200 page.
    fn bmhd(width: u16, height: u16, planes: u8, masking: u8, compression: u8) -> Vec<u8> {
        let mut body = vec![0u8; 20];
        body[0..2].copy_from_slice(&width.to_be_bytes());
        body[2..4].copy_from_slice(&height.to_be_bytes());
        body[8..11].copy_from_slice(&[planes, masking, compression]);
        body[13] = 3;
        body[16..18].copy_from_slice(&320u16.to_be_bytes());
        body[18..20].copy_from_slice(&200u16.to_be_bytes());
        chunk(b"BMHD", &body)
    }

    #[test]
    fn decodes_compressed_ilbm_with_mask_plane_and_cycles() {
        // 3 × 1 pixels, 2 planes plus a mask: plane 0 = 101, plane 1 = 011, mask = 111.
        // ByteRun1: literal block of 6 bytes (three word-aligned lines).
        let body = [5, 0b1010_0000, 0, 0b0110_0000, 0, 0b1110_0000, 0];
        let crng = [0xAB, 0xCD, 0x20, 0x00, 0x00, 0x03, 1, 3];
        let file = form(
            b"ILBM",
            &[
                bmhd(3, 1, 2, 1, 1),
                chunk(b"CMAP", &[0, 0, 0, 0xF0, 0, 0, 0, 0xF0, 0, 0, 0, 0xF0]),
                chunk(b"CRNG", &crng),
                chunk(b"CRNG", &[0, 0, 0x20, 0, 0, 0, 1, 3]),
                chunk(b"CRNG", &[0, 0, 0x91, 0x95, 0, 1, 1, 3]),
                chunk(b"CRNG", &[0xA9, 0xA4, 0x00, 0xC0, 0xA9, 0xA5, 0, 15]),
                chunk(b"BODY", &body),
            ],
        );
        let image = decode(&file).unwrap();
        assert_eq!(image.indices, [1, 2, 3]);
        assert_eq!(image.palettes[0].colors[1], [255, 0, 0]);
        assert_eq!(image.aspect, Some(1.2));
        assert_eq!(
            image.cycles,
            [Cycle {
                low: 1,
                high: 3,
                rate: 0x2000,
                reverse: true
            }]
        );
    }

    #[test]
    fn decodes_pbm_rows_and_transparent_color() {
        let file = form(
            b"PBM ",
            &[
                bmhd(3, 2, 8, 2, 0),
                chunk(b"BODY", &[1, 2, 3, 0, 4, 5, 6, 0]),
            ],
        );
        let image = decode(&file).unwrap();
        assert_eq!(image.indices, [1, 2, 3, 4, 5, 6]);
        assert_eq!(image.transparent, Some(3));
        assert_eq!(image.palettes[0].colors.len(), 256);
    }

    #[test]
    fn refuses_ham_and_other_forms() {
        let ham = form(
            b"ILBM",
            &[
                bmhd(1, 1, 6, 0, 0),
                chunk(b"CAMG", &0x800u32.to_be_bytes()),
                chunk(b"BODY", &[0; 12]),
            ],
        );
        assert!(decode(&ham).unwrap_err().contains("HAM"));
        assert!(decode(&form(b"8SVX", &[])).is_err());
    }
}
