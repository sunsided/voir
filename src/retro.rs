//! Indexed-color images from DOS, Amiga and C64 programs: PCX, IFF ILBM/PBM, Das Stundenglas
//! `.BLD` pictures and Koala Painter.
//!
//! Each decoder produces an [`Indexed`] image: palette indices plus one or more palettes, the
//! palette cycling ranges the file defines, and the pixel aspect of the screen it was drawn for.
//! Indices are kept, so a palette swap, an index view or a palette cycling frame is one cheap
//! [`Indexed::render`] instead of another decode.
//!
//! ```mermaid
//! flowchart LR
//!     file[File bytes] -- pcx / iff / stundenglas / koala --> Indexed
//!     Indexed -- colors_at --> colors[Cycled palette]
//!     colors -- render with Settings --> rgba[RGBA image]
//! ```

pub mod iff;
pub mod koala;
pub mod pcx;
pub mod stundenglas;

use crate::{
    imaging::{self, Loaded, Pixels},
    metadata::Metadata,
};
use image::RgbaImage;
use std::{path::Path, sync::Arc};

/// The 16 colors of an EGA card after power-on, as attribute-controller values (`rgbRGB`).
pub const EGA_DEFAULT: [u8; 16] = [0, 1, 2, 3, 4, 5, 20, 7, 56, 57, 58, 59, 60, 61, 62, 63];

/// A named set of colors for an [`Indexed`] image.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    /// Shown in the palette selector, e.g. "Day" or "Colodore".
    pub name: String,
    /// 8-bit RGB per index. Indices past the end draw black.
    pub colors: Vec<[u8; 3]>,
}

/// A palette cycling range, as Deluxe Paint stores it in an IFF `CRNG` chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cycle {
    /// First palette index of the range.
    pub low: u8,
    /// Last palette index of the range, greater than [`Self::low`].
    pub high: u8,
    /// Speed, where 16384 means 60 steps per second.
    pub rate: u16,
    /// Rotates toward lower indices instead of higher ones.
    pub reverse: bool,
}

impl Cycle {
    /// Steps per second at normal speed.
    pub fn steps_per_second(self) -> f64 {
        f64::from(self.rate) * 60.0 / 16384.0
    }

    /// Rotates `colors[low..=high]` by the number of steps taken after `seconds`.
    fn rotate(self, colors: &mut [[u8; 3]], seconds: f64) {
        let (low, high) = (usize::from(self.low), usize::from(self.high));
        if high >= colors.len() {
            return;
        }

        let range = &mut colors[low..=high];
        let steps = (seconds.max(0.0) * self.steps_per_second()) as usize % range.len();
        if self.reverse {
            range.rotate_left(steps);
        } else {
            range.rotate_right(steps);
        }
    }
}

/// An image of palette indices with everything needed to display it.
#[derive(Clone, Debug, PartialEq)]
pub struct Indexed {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// One palette index per pixel, row by row; `width * height` entries.
    pub indices: Vec<u8>,
    /// The palettes to choose from; never empty. The first is the default.
    pub palettes: Vec<Palette>,
    /// Palette cycling ranges, possibly none.
    pub cycles: Vec<Cycle>,
    /// How many times taller than wide a pixel was on the original screen, if known.
    pub aspect: Option<f32>,
    /// Index drawn fully transparent, if any.
    pub transparent: Option<u8>,
}

/// How an [`Indexed`] image is turned into RGBA.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Settings {
    /// Index into [`Indexed::palettes`].
    pub palette: usize,
    /// Stretch rows to the original screen's pixel aspect ([`Indexed::aspect`]).
    pub original_aspect: bool,
    /// Draw each index as a gray level instead of its color.
    pub index_view: bool,
}

impl Indexed {
    /// The palette `settings` selects, with every enabled cycle advanced by `seconds`.
    ///
    /// `enabled` has one flag per entry of [`Self::cycles`]; missing flags count as disabled.
    pub fn colors_at(&self, settings: &Settings, seconds: f64, enabled: &[bool]) -> Vec<[u8; 3]> {
        let mut colors = self.palette(settings).colors.clone();
        colors.resize(256, [0; 3]);
        for (cycle, _) in self.cycles.iter().zip(enabled).filter(|(_, on)| **on) {
            cycle.rotate(&mut colors, seconds);
        }

        colors
    }

    /// Renders the image with `colors` (see [`Self::colors_at`]) as `settings` describe.
    pub fn render(&self, settings: &Settings, colors: &[[u8; 3]]) -> RgbaImage {
        let highest = self.indices.iter().copied().max().unwrap_or(0).max(1);
        let color = |index: u8| -> [u8; 4] {
            if self.transparent == Some(index) {
                return [0; 4];
            }

            if settings.index_view {
                let level = (u16::from(index) * 255 / u16::from(highest)) as u8;
                return [level, level, level, 255];
            }

            let [r, g, b] = colors.get(usize::from(index)).copied().unwrap_or([0; 3]);
            [r, g, b, 255]
        };
        let rows = self.output_rows(settings);
        let width = self.width as usize;
        let mut pixels = Vec::with_capacity(rows.len() * width * 4);
        for &row in &rows {
            let start = row * width;
            pixels.extend(
                self.indices[start..start + width]
                    .iter()
                    .flat_map(|&i| color(i)),
            );
        }

        let height = u32::try_from(rows.len()).expect("the stretched height fits in u32");
        RgbaImage::from_raw(self.width, height, pixels).expect("one RGBA pixel per index")
    }

    /// The palette `settings` selects, falling back to the first.
    fn palette(&self, settings: &Settings) -> &Palette {
        self.palettes
            .get(settings.palette)
            .unwrap_or(&self.palettes[0])
    }

    /// For each output row, the source row it shows: every row once, or rows repeated
    /// (nearest neighbor) to reach the original pixel aspect.
    fn output_rows(&self, settings: &Settings) -> Vec<usize> {
        let height = self.height as usize;
        let aspect = match self.aspect {
            Some(aspect) if settings.original_aspect && aspect > 0.0 => aspect,
            _ => return (0..height).collect(),
        };
        let stretched = ((height as f32 * aspect).round() as usize).max(1);

        (0..stretched)
            .map(|y| (((y as f32 + 0.5) / aspect) as usize).min(height - 1))
            .collect()
    }

    /// Checks the invariants the renderer relies on.
    fn validate(&self) -> Result<(), String> {
        imaging::validate_size(self.width, self.height)?;
        let stretched = (self.height as f32 * self.aspect.unwrap_or(1.0).max(1.0)).round() as u32;
        imaging::validate_size(self.width, stretched)?;
        if self.indices.len() != self.width as usize * self.height as usize {
            return Err("Image data is shorter than its dimensions".into());
        }

        if self.palettes.is_empty() {
            return Err("The image has no palette".into());
        }

        Ok(())
    }

    /// Wraps the image into a [`Loaded`] result, rendered with default settings.
    fn into_loaded(self, format: &str, mime: &str) -> Result<Loaded, String> {
        self.validate()?;
        let settings = Settings::default();
        let image = self.render(&settings, &self.colors_at(&settings, 0.0, &[]));
        let used = usize::from(self.indices.iter().copied().max().unwrap_or(0)) + 1;
        let colors = used.min(self.palettes[0].colors.len().max(1));
        let metadata = Metadata::new(
            format,
            mime,
            self.width,
            self.height,
            format!("Indexed · {colors} colors"),
        );

        Ok(Loaded {
            pixels: Arc::new(Pixels::new(image)),
            metadata,
            indexed: Some(Arc::new(self)),
        })
    }
}

/// Pixel aspect (height over width) of the PC screen mode a `width` × `height` page filled on a
/// 4:3 monitor: CGA, EGA and VGA modes.
pub fn screen_aspect(width: u32, height: u32) -> Option<f32> {
    match (width, height) {
        (320, 200) | (640, 400) => Some(1.2),
        (640, 200) => Some(2.4),
        (640, 350) => Some(480.0 / 350.0),
        _ => None,
    }
}

/// Pixel aspect of an Amiga PAL page (256 or 512 lines) on a 4:3 monitor, falling back to the
/// PC modes of [`screen_aspect`], which Deluxe Paint on DOS and NTSC Amigas share.
pub fn amiga_aspect(width: u32, height: u32) -> Option<f32> {
    match (width, height) {
        (320, 256) | (640, 512) => Some(0.9375),
        (640, 256) => Some(1.875),
        _ => screen_aspect(width, height),
    }
}

/// The 8-bit RGB color of an EGA attribute value (`rgbRGB`: capitals add two thirds of a
/// channel, lowercase bits one third).
pub fn ega_rgb(value: u8) -> [u8; 3] {
    let level = |high: u8, low: u8| ((value >> high) & 1) * 170 + ((value >> low) & 1) * 85;
    [level(2, 5), level(1, 4), level(0, 3)]
}

/// Expands PackBits (Apple, Amiga ByteRun1) data until `limit` bytes are produced or the input
/// ends. A control byte 0–127 copies that many plus one literal bytes; 129–255 repeats the next
/// byte 257 minus that many times; 128 is a no-op.
pub fn packbits(data: &[u8], limit: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(limit);
    let mut i = 0;
    while i < data.len() && out.len() < limit {
        let control = data[i];
        i += 1;
        match control {
            0..=127 => {
                let end = (i + usize::from(control) + 1).min(data.len());
                out.extend_from_slice(&data[i..end]);
                i = end;
            }
            128 => {}
            _ => {
                if let Some(&value) = data.get(i) {
                    out.resize(out.len() + 257 - usize::from(control), value);
                }

                i += 1;
            }
        }
    }

    out.truncate(limit);
    out
}

/// Reads a file of at most 64 MiB, which is far beyond any image these formats produce.
fn read(path: &Path, format: &str) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read {format} file: {e}"))?;
    if bytes.len() > 64 << 20 {
        return Err(format!("{format} file is larger than 64 MiB"));
    }

    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2 × 2 image over a 4-color palette with one cycle over indices 1–3.
    fn sample() -> Indexed {
        Indexed {
            width: 2,
            height: 2,
            indices: vec![0, 1, 2, 3],
            palettes: vec![Palette {
                name: "Test".into(),
                colors: vec![[0, 0, 0], [10, 0, 0], [20, 0, 0], [30, 0, 0]],
            }],
            cycles: vec![Cycle {
                low: 1,
                high: 3,
                rate: 16384,
                reverse: false,
            }],
            aspect: Some(1.5),
            transparent: Some(0),
        }
    }

    #[test]
    fn cycles_rotate_their_range_at_their_rate() {
        let image = sample();
        let settings = Settings::default();
        let red = |seconds: f64, reverse: bool| {
            let mut image = image.clone();
            image.cycles[0].reverse = reverse;
            image.colors_at(&settings, seconds, &[true])[..4]
                .iter()
                .map(|c| c[0])
                .collect::<Vec<_>>()
        };
        assert_eq!(red(0.0, false), [0, 10, 20, 30]);
        assert_eq!(red(1.0 / 60.0, false), [0, 30, 10, 20]);
        assert_eq!(red(1.0 / 60.0, true), [0, 20, 30, 10]);
        assert_eq!(red(3.0 / 60.0, false), [0, 10, 20, 30]);
        assert_eq!(image.colors_at(&settings, 1.0, &[false])[1], [10, 0, 0]);
    }

    #[test]
    fn rendering_applies_transparency_index_view_and_aspect() {
        let image = sample();
        let colors = image.colors_at(&Settings::default(), 0.0, &[]);
        let plain = image.render(&Settings::default(), &colors);
        assert_eq!(plain.dimensions(), (2, 2));
        assert_eq!(plain.get_pixel(0, 0).0, [0, 0, 0, 0]);
        assert_eq!(plain.get_pixel(1, 1).0, [30, 0, 0, 255]);

        let gray = Settings {
            index_view: true,
            ..Settings::default()
        };
        assert_eq!(
            image.render(&gray, &colors).get_pixel(1, 0).0,
            [85, 85, 85, 255]
        );

        let tall = Settings {
            original_aspect: true,
            ..Settings::default()
        };
        let stretched = image.render(&tall, &colors);
        assert_eq!(stretched.dimensions(), (2, 3));
        assert_eq!(stretched.get_pixel(1, 2).0, [30, 0, 0, 255]);
    }

    #[test]
    fn packbits_handles_literals_runs_and_no_ops() {
        assert_eq!(
            packbits(&[2, 1, 2, 3, 0xFE, 9, 0x80, 0, 7], 99),
            [1, 2, 3, 9, 9, 9, 7]
        );
        assert_eq!(packbits(&[0xFD, 5], 2), [5, 5]);
    }

    #[test]
    fn ega_colors_mix_two_intensity_bits_per_channel() {
        assert_eq!(ega_rgb(0), [0, 0, 0]);
        assert_eq!(ega_rgb(20), [170, 85, 0]);
        assert_eq!(ega_rgb(63), [255, 255, 255]);
        assert_eq!(ega_rgb(0b0011_1001), [85, 85, 255]);
    }
}
