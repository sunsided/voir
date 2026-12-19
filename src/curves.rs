//! Tone curves: a master curve plus one curve per channel, applied in a selectable color space.
//!
//! A [`Curves`] set is edited by the user and compiled into a [`Mapping`], which is what touches
//! pixels. sRGB and linear RGB work per channel, so they compile to one 256-entry table per
//! channel; Oklab, HSL and HSV mix channels and are computed per pixel. Alpha is never changed.
//!
//! ```mermaid
//! flowchart LR
//!     Curves -- compile --> Mapping
//!     Mapping -- apply_pixel --> preview[Preview tiles]
//!     Mapping -- apply --> edit[Edit::Curves]
//! ```

use image::RgbaImage;
use palette::{FromColor, Hsl, Hsv, LinSrgb, Oklab, Srgb};
use rayon::prelude::*;

/// Smallest horizontal distance between two points of a curve, in input units (0 to 1).
const MIN_GAP: f32 = 0.01;
/// Oklab's `a` and `b` are mapped from `-AB_RANGE / 2 ..= AB_RANGE / 2` onto a curve's 0 to 1.
/// The sRGB gamut stays well inside: `a` spans about -0.23 to 0.28, `b` about -0.31 to 0.20.
const AB_RANGE: f32 = 0.8;
/// Samples per channel table of a space that mixes channels; values between samples are
/// interpolated linearly.
const SAMPLES: usize = 1024;
/// Histograms read at most this many pixels, spread evenly over the image.
const HISTOGRAM_SAMPLES: usize = 1 << 20;

/// The color space a curve set operates in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Space {
    /// Gamma-encoded sRGB values, as stored in the file.
    #[default]
    Srgb,
    /// Linear-light RGB, where a value is proportional to emitted light.
    Linear,
    /// Oklab: perceptual lightness `L` with the color axes `a` (green to red) and `b`
    /// (blue to yellow), so a curve on `L` changes brightness without shifting hues.
    Oklab,
    /// Hue, saturation and lightness of the gamma-encoded sRGB values.
    Hsl,
    /// Hue, saturation and value of the gamma-encoded sRGB values.
    Hsv,
}

impl Space {
    /// Every space, in menu order.
    pub const ALL: [Self; 5] = [Self::Srgb, Self::Linear, Self::Oklab, Self::Hsl, Self::Hsv];

    /// The name shown in the interface.
    pub fn label(self) -> &'static str {
        match self {
            Self::Srgb => "sRGB",
            Self::Linear => "Linear RGB",
            Self::Oklab => "Oklab",
            Self::Hsl => "HSL",
            Self::Hsv => "HSV",
        }
    }

    /// The names of the three channels, in curve order.
    pub fn channels(self) -> [&'static str; 3] {
        match self {
            Self::Srgb | Self::Linear => ["Red", "Green", "Blue"],
            Self::Oklab => ["Lightness", "Green–red", "Blue–yellow"],
            Self::Hsl => ["Hue", "Saturation", "Lightness"],
            Self::Hsv => ["Hue", "Saturation", "Value"],
        }
    }

    /// What the master curve acts on in this space.
    pub fn master_label(self) -> &'static str {
        match self {
            Self::Srgb | Self::Linear => "RGB",
            Self::Oklab | Self::Hsl | Self::Hsv => "Master",
        }
    }

    /// The channel the master curve acts on, or `None` where it acts on all three (RGB spaces).
    pub fn master_channel(self) -> Option<usize> {
        match self {
            Self::Srgb | Self::Linear => None,
            Self::Oklab => Some(0),
            Self::Hsl | Self::Hsv => Some(2),
        }
    }

    /// The channel values of an 8-bit sRGB pixel in this space, each on a curve's 0 to 1 scale.
    ///
    /// Hues run from 0 (red) once around to 1; Oklab `a` and `b` are centered on 0.5.
    pub fn units(self, [r, g, b]: [u8; 3]) -> [f32; 3] {
        match self {
            Self::Srgb => [r, g, b].map(|v| f32::from(v) / 255.0),
            Self::Linear => [r, g, b].map(decode_srgb),
            Self::Oklab => {
                let lab = oklab([r, g, b]);
                [lab.l, to_unit(lab.a), to_unit(lab.b)]
            }
            Self::Hsl => {
                let hsl = Hsl::from_color(srgb([r, g, b]));
                [
                    hue_unit(hsl.hue.into_positive_degrees()),
                    hsl.saturation,
                    hsl.lightness,
                ]
            }
            Self::Hsv => {
                let hsv = Hsv::from_color(srgb([r, g, b]));
                [
                    hue_unit(hsv.hue.into_positive_degrees()),
                    hsv.saturation,
                    hsv.value,
                ]
            }
        }
    }

    /// The 8-bit sRGB pixel for channel values on the 0 to 1 scale, clamped to the gamut; the
    /// inverse of [`Self::units`].
    pub fn rgb(self, [x, y, z]: [f32; 3]) -> [u8; 3] {
        match self {
            Self::Srgb => [x, y, z].map(to_u8),
            Self::Linear => [x, y, z].map(encode_srgb),
            Self::Oklab => {
                let rgb = LinSrgb::from_color(Oklab::new(x, from_unit(y), from_unit(z)));
                [rgb.red, rgb.green, rgb.blue].map(encode_srgb)
            }
            Self::Hsl => {
                let rgb = Srgb::from_color(Hsl::new_srgb(x * 360.0, y, z));
                [rgb.red, rgb.green, rgb.blue].map(to_u8)
            }
            Self::Hsv => {
                let rgb = Srgb::from_color(Hsv::new_srgb(x * 360.0, y, z));
                [rgb.red, rgb.green, rgb.blue].map(to_u8)
            }
        }
    }
}

/// Oklab chroma and hue of an 8-bit sRGB pixel, on a 0 to 1 scale each.
///
/// Chroma 1 is half of [`AB_RANGE`], beyond anything in the sRGB gamut; hue runs from 0 (the
/// `+a` axis, pinkish red) once around to 1. Gray pixels, whose hue would only be rounding
/// noise, have chroma and hue 0.
pub fn oklch_units(rgb: [u8; 3]) -> [f32; 2] {
    /// Below this Oklab chroma a pixel counts as gray; its hue would only be rounding noise.
    const GRAY: f32 = 0.002;
    let lab = oklab(rgb);
    let chroma = lab.a.hypot(lab.b);
    if chroma < GRAY {
        return [0.0, 0.0];
    }

    [
        (chroma / (AB_RANGE / 2.0)).min(1.0),
        hue_unit(lab.b.atan2(lab.a).to_degrees()),
    ]
}

/// The 8-bit sRGB color of Oklab hue `hue` (0 to 1) at a fixed, clearly colored lightness and
/// chroma, for showing a hue channel in color.
pub fn oklch_swatch(hue: f32) -> [u8; 3] {
    const LIGHTNESS: f32 = 0.75;
    const CHROMA: f32 = 0.12;
    let angle = hue * std::f32::consts::TAU;

    Space::Oklab.rgb([
        LIGHTNESS,
        to_unit(CHROMA * angle.cos()),
        to_unit(CHROMA * angle.sin()),
    ])
}

/// Oklab coordinates of an 8-bit sRGB pixel.
fn oklab([r, g, b]: [u8; 3]) -> Oklab {
    Oklab::from_color(LinSrgb::new(decode_srgb(r), decode_srgb(g), decode_srgb(b)))
}

/// An 8-bit sRGB pixel as floating-point sRGB.
fn srgb([r, g, b]: [u8; 3]) -> Srgb {
    Srgb::new(r, g, b).into_format()
}

/// A hue in degrees on the 0 to 1 scale.
fn hue_unit(degrees: f32) -> f32 {
    (degrees / 360.0).rem_euclid(1.0)
}

/// A monotone tone curve through control points on the unit square.
///
/// Points are sorted by `x`, at least [`MIN_GAP`] apart, and the first and last points sit at
/// `x = 0` and `x = 1`. Between points the curve is a monotone cubic (Fritsch–Carlson), so it
/// never overshoots the points it passes through.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    /// The control points as `[x, y]`, both in 0 to 1. Never fewer than two.
    points: Vec<[f32; 2]>,
}

impl Default for Curve {
    fn default() -> Self {
        Self {
            points: vec![[0.0, 0.0], [1.0, 1.0]],
        }
    }
}

impl Curve {
    /// The control points as `[x, y]`, sorted by `x`.
    pub fn points(&self) -> &[[f32; 2]] {
        &self.points
    }

    /// Whether the curve maps every input to itself.
    pub fn is_identity(&self) -> bool {
        self.points.iter().all(|[x, y]| (x - y).abs() < 1e-6)
    }

    /// Adds a point, unless it lies within [`MIN_GAP`] of an existing one.
    ///
    /// Returns the index of the new point.
    pub fn insert(&mut self, [x, y]: [f32; 2]) -> Option<usize> {
        let x = x.clamp(0.0, 1.0);
        let index = self.points.partition_point(|p| p[0] < x);
        let too_close = |i: usize| {
            self.points
                .get(i)
                .is_some_and(|p| (p[0] - x).abs() < MIN_GAP)
        };
        if too_close(index) || index.checked_sub(1).is_some_and(too_close) {
            return None;
        }

        self.points.insert(index, [x, y.clamp(0.0, 1.0)]);
        Some(index)
    }

    /// Moves point `index` to `[x, y]`, keeping it between its neighbors.
    ///
    /// The end points only move vertically.
    pub fn move_point(&mut self, index: usize, [x, y]: [f32; 2]) {
        let last = self.points.len() - 1;
        let x = match index {
            0 => 0.0,
            i if i == last => 1.0,
            i => x.clamp(
                self.points[i - 1][0] + MIN_GAP,
                self.points[i + 1][0] - MIN_GAP,
            ),
        };
        self.points[index] = [x, y.clamp(0.0, 1.0)];
    }

    /// Removes point `index`. The end points stay.
    pub fn remove(&mut self, index: usize) {
        if index > 0 && index < self.points.len() - 1 {
            self.points.remove(index);
        }
    }

    /// The curve's value at `x`, clamped to 0 to 1.
    pub fn eval(&self, x: f32) -> f32 {
        let points = &self.points;
        let x = x.clamp(0.0, 1.0);
        let i = points
            .partition_point(|p| p[0] <= x)
            .saturating_sub(1)
            .min(points.len() - 2);
        let ([x0, y0], [x1, y1]) = (points[i], points[i + 1]);
        let h = x1 - x0;
        let t = (x - x0) / h;
        let (t2, t3) = (t * t, t * t * t);
        let y = (2.0 * t3 - 3.0 * t2 + 1.0) * y0
            + (t3 - 2.0 * t2 + t) * h * self.slope(i)
            + (-2.0 * t3 + 3.0 * t2) * y1
            + (t3 - t2) * h * self.slope(i + 1);

        y.clamp(0.0, 1.0)
    }

    /// Fritsch–Carlson tangent at point `k`: zero at local extrema, a weighted harmonic mean of
    /// the neighboring secants elsewhere, which keeps every segment monotone.
    fn slope(&self, k: usize) -> f32 {
        let p = &self.points;
        let secant = |i: usize| (p[i + 1][1] - p[i][1]) / (p[i + 1][0] - p[i][0]);
        if k == 0 {
            return secant(0);
        }

        if k == p.len() - 1 {
            return secant(k - 1);
        }

        let (before, after) = (secant(k - 1), secant(k));
        if before * after <= 0.0 {
            return 0.0;
        }

        let (h0, h1) = (p[k][0] - p[k - 1][0], p[k + 1][0] - p[k][0]);
        let (w0, w1) = (2.0 * h1 + h0, h1 + 2.0 * h0);

        (w0 + w1) / (w0 / before + w1 / after)
    }
}

/// A complete curve set: the color space, a master curve and one curve per channel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curves {
    /// The space the curves operate in.
    pub space: Space,
    /// In RGB spaces applied to every channel after its own curve; elsewhere applied to the
    /// channel [`Space::master_channel`] names (lightness or value).
    pub master: Curve,
    /// One curve per channel of [`Self::space`], in [`Space::channels`] order.
    pub channels: [Curve; 3],
}

impl Curves {
    /// Whether applying the set would leave every pixel unchanged.
    pub fn is_identity(&self) -> bool {
        self.master.is_identity() && self.channels.iter().all(Curve::is_identity)
    }

    /// Compiles the set into a [`Mapping`]; an identity set compiles to [`Mapping::Identity`].
    pub fn compile(&self) -> Mapping {
        if self.is_identity() {
            Mapping::Identity
        } else {
            self.build()
        }
    }

    /// Compiles the set without the identity shortcut.
    fn build(&self) -> Mapping {
        let through = |channel: &Curve, x: f32| self.master.eval(channel.eval(x));
        match self.space {
            Space::Srgb => Mapping::PerChannel(Box::new(self.channels.each_ref().map(|channel| {
                std::array::from_fn(|k| to_u8(through(channel, f32::from(k as u8) / 255.0)))
            }))),
            Space::Linear => {
                Mapping::PerChannel(Box::new(self.channels.each_ref().map(|channel| {
                    std::array::from_fn(|k| encode_srgb(through(channel, decode_srgb(k as u8))))
                })))
            }
            space @ (Space::Oklab | Space::Hsl | Space::Hsv) => {
                let master = space.master_channel();
                let tables = std::array::from_fn(|index| {
                    let channel = &self.channels[index];
                    (0..SAMPLES)
                        .map(|i| {
                            let x = i as f32 / (SAMPLES - 1) as f32;
                            if master == Some(index) {
                                through(channel, x)
                            } else {
                                channel.eval(x)
                            }
                        })
                        .collect()
                });
                Mapping::Sampled(space, Box::new(tables))
            }
        }
    }
}

/// A compiled curve set, ready to apply to pixels.
#[derive(Debug, PartialEq)]
pub enum Mapping {
    /// Leaves pixels unchanged.
    Identity,
    /// One output value per input value and RGB channel (boxed: 768 bytes).
    PerChannel(Box<[[u8; 256]; 3]>),
    /// Sampled curves for the three channels of a space that mixes channels (Oklab, HSL or
    /// HSV), each over the curve's 0 to 1 input.
    Sampled(Space, Box<[Box<[f32]>; 3]>),
}

impl Mapping {
    /// Maps one unmultiplied RGBA pixel. Alpha passes through.
    pub fn apply_pixel(&self, [r, g, b, a]: [u8; 4]) -> [u8; 4] {
        match self {
            Self::Identity => [r, g, b, a],
            Self::PerChannel(tables) => [
                tables[0][usize::from(r)],
                tables[1][usize::from(g)],
                tables[2][usize::from(b)],
                a,
            ],
            Self::Sampled(space, tables) => {
                let units = space.units([r, g, b]);
                let mapped = std::array::from_fn(|i| lookup(&tables[i], units[i]));
                let [r, g, b] = space.rgb(mapped);

                [r, g, b, a]
            }
        }
    }

    /// Maps every pixel of `source` into a new image, in parallel.
    pub fn apply(&self, source: &RgbaImage) -> RgbaImage {
        let mut out = source.clone();
        if *self == Self::Identity {
            return out;
        }

        out.par_chunks_mut(4 * 4096).for_each(|chunk| {
            for pixel in chunk.as_chunks_mut::<4>().0 {
                *pixel = self.apply_pixel(*pixel);
            }
        });

        out
    }
}

/// Per-channel histogram of `image` in `space`, with 256 bins over each channel's curve input
/// (0 to 1). Fully transparent pixels are skipped; large images are sampled evenly.
pub fn histogram(image: &RgbaImage, space: Space) -> [[u32; 256]; 3] {
    let pixels = image.as_raw().as_chunks::<4>().0;
    let step = pixels.len().div_ceil(HISTOGRAM_SAMPLES).max(1);
    let bin = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as usize;
    let mut bins = [[0u32; 256]; 3];
    for &[r, g, b, a] in pixels.iter().step_by(step) {
        if a == 0 {
            continue;
        }

        for (channel, value) in bins.iter_mut().zip(space.units([r, g, b])) {
            channel[bin(value)] += 1;
        }
    }

    bins
}

/// Linear-light value of an 8-bit sRGB component.
fn decode_srgb(value: u8) -> f32 {
    let v = f32::from(value) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// 8-bit sRGB component of a linear-light value, clamped to the gamut.
fn encode_srgb(linear: f32) -> u8 {
    let v = linear.clamp(0.0, 1.0);
    let encoded = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };

    to_u8(encoded)
}

/// Rounds a 0 to 1 value to 8 bits.
pub fn to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Maps an Oklab `a` or `b` value onto a curve's 0 to 1 input.
fn to_unit(ab: f32) -> f32 {
    ab / AB_RANGE + 0.5
}

/// Maps a curve's 0 to 1 output back to an Oklab `a` or `b` value.
fn from_unit(unit: f32) -> f32 {
    (unit - 0.5) * AB_RANGE
}

/// Reads a sampled curve at `x` (0 to 1), interpolating linearly between samples.
fn lookup(table: &[f32], x: f32) -> f32 {
    let position = x.clamp(0.0, 1.0) * (table.len() - 1) as f32;
    let i = (position as usize).min(table.len() - 2);
    let t = position - i as f32;

    table[i] + (table[i + 1] - table[i]) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A curve through the given points, end points included.
    fn curve(points: &[[f32; 2]]) -> Curve {
        Curve {
            points: points.to_vec(),
        }
    }

    /// Every combination of 0, 17, 34, … 255 per channel, with varying alpha.
    fn color_cube() -> RgbaImage {
        let steps: Vec<u8> = (0..=255).step_by(17).collect();
        let pixels: Vec<u8> = steps
            .iter()
            .flat_map(|&r| steps.iter().map(move |&g| (r, g)))
            .flat_map(|(r, g)| steps.iter().map(move |&b| [r, g, b, r ^ b]))
            .flatten()
            .collect();
        let count = u32::try_from(pixels.len() / 4).unwrap();
        RgbaImage::from_raw(count, 1, pixels).unwrap()
    }

    #[test]
    fn identity_curves_leave_pixels_unchanged() {
        let image = color_cube();
        for space in Space::ALL {
            let curves = Curves {
                space,
                ..Curves::default()
            };
            assert_eq!(curves.compile(), Mapping::Identity);
            assert_eq!(curves.compile().apply(&image), image);
        }

        for space in [Space::Srgb, Space::Linear] {
            let built = Curves {
                space,
                ..Curves::default()
            }
            .build();
            assert_eq!(built.apply(&image), image, "{space:?}");
        }
    }

    #[test]
    fn mixing_spaces_round_trip_within_one_step() {
        let image = color_cube();
        for space in [Space::Oklab, Space::Hsl, Space::Hsv] {
            let built = Curves {
                space,
                ..Curves::default()
            }
            .build();
            let out = built.apply(&image);
            for (a, b) in image.as_raw().iter().zip(out.as_raw()) {
                assert!(a.abs_diff(*b) <= 1, "{space:?}: {a} became {b}");
            }
        }
    }

    #[test]
    fn a_hue_curve_rotates_hues_and_keeps_grays() {
        let mut curves = Curves {
            space: Space::Hsl,
            ..Curves::default()
        };
        // Shift every hue by a third of the circle: red becomes green.
        curves.channels[0] = curve(&[[0.0, 1.0 / 3.0], [2.0 / 3.0, 1.0], [1.0, 1.0]]);
        let mapping = curves.compile();
        assert_eq!(mapping.apply_pixel([255, 0, 0, 255]), [0, 255, 0, 255]);
        assert_eq!(mapping.apply_pixel([90, 90, 90, 7]), [90, 90, 90, 7]);
    }

    #[test]
    fn units_name_each_space_channel() {
        let red = [255, 0, 0];
        assert_eq!(Space::Hsl.units(red), [0.0, 1.0, 0.5]);
        assert_eq!(Space::Hsv.units(red), [0.0, 1.0, 1.0]);
        let [l, a, b] = Space::Oklab.units(red);
        assert!(
            l > 0.6 && a > 0.5 && b > 0.5,
            "red is light, reddish and yellowish"
        );
        for level in [0, 1, 77, 128, 254, 255] {
            let [chroma, hue] = oklch_units([level; 3]);
            assert!(
                chroma < 0.01 && hue == 0.0,
                "gray {level} has no chroma and hue 0"
            );
        }
    }

    #[test]
    fn a_falling_curve_inverts_and_keeps_alpha() {
        let curves = Curves {
            master: curve(&[[0.0, 1.0], [1.0, 0.0]]),
            ..Curves::default()
        };
        let mapping = curves.compile();
        assert_eq!(mapping.apply_pixel([0, 128, 255, 7]), [255, 127, 0, 7]);
    }

    #[test]
    fn a_channel_curve_changes_only_its_channel() {
        let mut curves = Curves::default();
        curves.channels[1] = curve(&[[0.0, 0.0], [0.5, 1.0], [1.0, 1.0]]);
        let [r, g, b, a] = curves.compile().apply_pixel([10, 64, 200, 255]);
        assert_eq!([r, b, a], [10, 200, 255]);
        assert!(
            g > 128,
            "a curve above the diagonal brightens green, got {g}"
        );
    }

    #[test]
    fn oklab_lightness_curve_keeps_gray_gray() {
        let mut curves = Curves {
            space: Space::Oklab,
            ..Curves::default()
        };
        curves.master = curve(&[[0.0, 0.0], [0.5, 0.8], [1.0, 1.0]]);
        let [r, g, b, a] = curves.compile().apply_pixel([100, 100, 100, 9]);
        assert!(r > 100 && r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1 && a == 9);
    }

    #[test]
    fn curves_are_monotone_between_points() {
        let c = curve(&[[0.0, 0.0], [0.5, 0.9], [0.6, 0.95], [1.0, 1.0]]);
        let values: Vec<f32> = (0..=1000).map(|i| c.eval(i as f32 / 1000.0)).collect();
        assert!(values.windows(2).all(|w| w[1] >= w[0] - 1e-6));
        assert!((c.eval(0.5) - 0.9).abs() < 1e-6);
        assert!((Curve::default().eval(0.3) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn editing_keeps_points_ordered_and_ends_fixed() {
        let mut c = Curve::default();
        let i = c.insert([0.5, 0.7]).unwrap();
        assert_eq!(c.insert([0.505, 0.1]), None);
        c.move_point(i, [2.0, 2.0]);
        assert_eq!(c.points()[1], [1.0 - MIN_GAP, 1.0]);
        c.move_point(0, [0.4, 0.2]);
        assert_eq!(c.points()[0], [0.0, 0.2]);
        c.remove(0);
        c.remove(1);
        assert_eq!(c.points().len(), 2);
    }

    #[test]
    fn histogram_bins_each_space_and_skips_transparent_pixels() {
        let image =
            RgbaImage::from_raw(3, 1, vec![255, 0, 0, 255, 0, 0, 255, 255, 9, 9, 9, 0]).unwrap();
        let srgb = histogram(&image, Space::Srgb);
        assert_eq!((srgb[0][255], srgb[0][0], srgb[2][255]), (1, 1, 1));
        assert_eq!(srgb[1][0], 2);
        let lab = histogram(&image, Space::Oklab);
        assert_eq!(lab[0].iter().sum::<u32>(), 2);
    }
}
