//! A display pyramid with bounded tile storage. Only complete levels are presented.
use crate::{
    curves::{self, Space},
    imaging::Pixels,
    worker::Latest,
};
use eframe::egui::{self, ColorImage, Pos2, Rect};
use rayon::prelude::*;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver},
    },
};
const SIDE: u32 = 512;
const CACHE_BYTES: usize = 128 * 1024 * 1024;
const MAX_TILES: usize = CACHE_BYTES / ((SIDE as usize + 2).pow(2) * 4);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub level: u32,
    pub x: u32,
    pub y: u32,
}
/// Which part of the image the view shows. Display only: the pixels themselves never change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channel {
    /// All channels, the normal view.
    #[default]
    Composite,
    /// Only the red channel.
    Red,
    /// Only the green channel.
    Green,
    /// Only the blue channel.
    Blue,
    /// Only the alpha channel; opaque images show white.
    Alpha,
    /// Rec. 709 luma of the gamma-encoded RGB values.
    Luminance,
    /// Oklab perceptual lightness `L`.
    OklabLightness,
    /// Oklab `a`, from green (dark) to red (light); neutral colors are mid gray.
    OklabA,
    /// Oklab `b`, from blue (dark) to yellow (light); neutral colors are mid gray.
    OklabB,
    /// Oklab chroma, the distance from gray (OkLCh `C`).
    OklabChroma,
    /// Oklab hue angle (OkLCh `h`); gray pixels show hue 0.
    OklabHue,
    /// HSL hue, which HSV shares; gray pixels show hue 0.
    Hue,
    /// HSL saturation.
    HslSaturation,
    /// HSL lightness: the mean of the largest and smallest RGB component.
    HslLightness,
    /// HSV saturation.
    HsvSaturation,
    /// HSV value: the largest RGB component.
    HsvValue,
}

impl Channel {
    /// The name shown in the status bar.
    pub fn label(self) -> &'static str {
        match self {
            Self::Composite => "Composite",
            Self::Red => "Red channel",
            Self::Green => "Green channel",
            Self::Blue => "Blue channel",
            Self::Alpha => "Alpha channel",
            Self::Luminance => "Luminance",
            Self::OklabLightness => "Oklab lightness",
            Self::OklabA => "Oklab a (green–red)",
            Self::OklabB => "Oklab b (blue–yellow)",
            Self::OklabChroma => "Oklab chroma",
            Self::OklabHue => "Oklab hue",
            Self::Hue => "HSL/HSV hue",
            Self::HslSaturation => "HSL saturation",
            Self::HslLightness => "HSL lightness",
            Self::HsvSaturation => "HSV saturation",
            Self::HsvValue => "HSV value",
        }
    }

    /// This channel's value for one unmultiplied RGBA pixel; `None` for [`Self::Composite`].
    pub fn value(self, [r, g, b, a]: [u8; 4]) -> Option<u8> {
        Some(match self {
            Self::Composite => return None,
            Self::Red => r,
            Self::Green => g,
            Self::Blue => b,
            Self::Alpha => a,
            Self::Luminance => luma(r, g, b),
            Self::OklabLightness => curves::to_u8(Space::Oklab.units([r, g, b])[0]),
            Self::OklabA => curves::to_u8(Space::Oklab.units([r, g, b])[1]),
            Self::OklabB => curves::to_u8(Space::Oklab.units([r, g, b])[2]),
            Self::OklabChroma => curves::to_u8(curves::oklch_units([r, g, b])[0]),
            Self::OklabHue => curves::to_u8(curves::oklch_units([r, g, b])[1]),
            Self::Hue => curves::to_u8(Space::Hsl.units([r, g, b])[0]),
            Self::HslSaturation => curves::to_u8(Space::Hsl.units([r, g, b])[1]),
            Self::HslLightness => curves::to_u8(Space::Hsl.units([r, g, b])[2]),
            Self::HsvSaturation => curves::to_u8(Space::Hsv.units([r, g, b])[1]),
            Self::HsvValue => curves::to_u8(Space::Hsv.units([r, g, b])[2]),
        })
    }

    /// Distribution of this channel's values over `image`, or `None` for [`Self::Composite`].
    ///
    /// Images above [`HISTOGRAM_SAMPLES`] pixels are sampled evenly, so the counts are relative.
    pub fn histogram(self, image: &image::RgbaImage) -> Option<Box<[u32; 256]>> {
        if self == Self::Composite {
            return None;
        }

        let pixels = image.as_raw().as_chunks::<4>().0;
        let step = pixels.len().div_ceil(HISTOGRAM_SAMPLES).max(1);
        let mut bins = Box::new([0u32; 256]);
        for &pixel in pixels.iter().step_by(step) {
            if let Some(value) = self.value(pixel) {
                bins[usize::from(value)] += 1;
            }
        }

        Some(bins)
    }
}

/// Most pixels [`Channel::histogram`] reads; larger images are sampled.
const HISTOGRAM_SAMPLES: usize = 1 << 20;

/// How tiles are colored: the composite image, or one channel as gray or in its own color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Display {
    /// The channel to show.
    pub channel: Channel,
    /// Show red, green and blue in their own color, and hues as colors, instead of gray. The
    /// other channels stay gray.
    pub tint: bool,
}

impl Display {
    /// Colors one unmultiplied RGBA pixel for display.
    ///
    /// Single channels are shown opaque, so the values hidden under transparent pixels show too.
    pub fn color(self, [r, g, b, a]: [u8; 4]) -> egui::Color32 {
        let Some(value) = self.channel.value([r, g, b, a]) else {
            return egui::Color32::from_rgba_unmultiplied(r, g, b, a);
        };
        match (self.tint, self.channel) {
            (true, Channel::Red) => egui::Color32::from_rgb(value, 0, 0),
            (true, Channel::Green) => egui::Color32::from_rgb(0, value, 0),
            (true, Channel::Blue) => egui::Color32::from_rgb(0, 0, value),
            (true, Channel::Hue | Channel::OklabHue) if is_gray([r, g, b], self.channel) => {
                egui::Color32::from_rgb(r, g, b)
            }
            (true, Channel::Hue) => {
                let [r, g, b] = Space::Hsv.rgb([f32::from(value) / 255.0, 1.0, 1.0]);
                egui::Color32::from_rgb(r, g, b)
            }
            (true, Channel::OklabHue) => {
                let [r, g, b] = curves::oklch_swatch(f32::from(value) / 255.0);
                egui::Color32::from_rgb(r, g, b)
            }
            _ => egui::Color32::from_gray(value),
        }
    }
}

/// Whether `rgb` has no hue in the space of the hue `channel`, so a tinted hue view shows the
/// pixel as it is instead of the color of hue 0.
fn is_gray(rgb: [u8; 3], channel: Channel) -> bool {
    match channel {
        Channel::OklabHue => curves::oklch_units(rgb)[0] == 0.0,
        _ => rgb[0] == rgb[1] && rgb[1] == rgb[2],
    }
}

/// Rec. 709 luma of gamma-encoded RGB, rounded.
fn luma(r: u8, g: u8, b: u8) -> u8 {
    let weighted = 2126 * u32::from(r) + 7152 * u32::from(g) + 722 * u32::from(b);
    u8::try_from((weighted + 5000) / 10_000).expect("weights sum to 10000, so luma fits in u8")
}

/// The image a renderer draws, and how.
pub struct Source {
    /// The pixels to draw.
    pub pixels: Arc<Pixels>,
    /// Document id and revision; tiles of any other pair are stale.
    pub document: (u64, u64),
    /// How to color the pixels.
    pub display: Display,
}

pub struct Tile {
    pub key: Key,
    pub color: ColorImage,
    pub source: Rect,
    pub uv: Rect,
}

pub fn visible_keys(
    size: [u32; 2],
    image: Rect,
    viewport: Rect,
    pixels_per_point: f32,
) -> Vec<Key> {
    let zoom = image.width() / size[0] as f32;
    let mut level = (1.0 / (zoom * pixels_per_point).max(0.00001))
        .log2()
        .floor()
        .clamp(0.0, 20.0) as u32;
    let clipped = image.intersect(viewport);
    if !clipped.is_positive() {
        return vec![];
    }
    loop {
        let span = (SIDE << level) as f32;
        let x0 = ((clipped.left() - image.left()) / zoom / span)
            .floor()
            .max(0.0) as u32;
        let y0 = ((clipped.top() - image.top()) / zoom / span)
            .floor()
            .max(0.0) as u32;
        let x1 = ((clipped.right() - image.left()) / zoom / span)
            .ceil()
            .min((size[0] as f32 / span).ceil()) as u32;
        let y1 = ((clipped.bottom() - image.top()) / zoom / span)
            .ceil()
            .min((size[1] as f32 / span).ceil()) as u32;
        // Bound visible tile memory even on very large/high-DPI desktops.
        if (x1 - x0) as u64 * (y1 - y0) as u64 <= 100 {
            return (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| Key { level, x, y }))
                .collect();
        }
        level += 1;
    }
}

pub fn build(pixels: &Pixels, key: Key) -> Tile {
    build_region(pixels, key, SIDE, Display::default())
}

fn build_region(pixels: &Pixels, key: Key, side: u32, display: Display) -> Tile {
    let img = &pixels.image;
    let scale = 1u32 << key.level;
    let (mw, mh) = (img.width().div_ceil(scale), img.height().div_ceil(scale));
    let (x, y) = (key.x * side, key.y * side);
    let (ex, ey) = ((x + side).min(mw), (y + side).min(mh));
    // One mip-pixel gutter on each side avoids seams with linear texture sampling.
    let (gx, gy) = (x.saturating_sub(1), y.saturating_sub(1));
    let (ge_x, ge_y) = ((ex + 1).min(mw), (ey + 1).min(mh));
    let (width, height) = (ge_x - gx, ge_y - gy);
    let mut color = ColorImage::filled(
        [width as usize, height as usize],
        egui::Color32::TRANSPARENT,
    );
    // Each sample covers the same source block in adjacent gutters. Average
    // premultiplied colors so hidden RGB cannot bleed into translucent edges.
    color
        .pixels
        .par_chunks_mut(width as usize)
        .enumerate()
        .for_each(|(row, out)| {
            let y = (gy + row as u32) * scale;
            for (col, dst) in out.iter_mut().enumerate() {
                let x = (gx + col as u32) * scale;
                *dst = if scale == 1 {
                    display.color(img.get_pixel(x, y).0)
                } else if display.channel == Channel::Composite {
                    sample_block(img, x, y, scale)
                } else {
                    display.color(mean_block(img, x, y, scale))
                };
            }
        });
    let uv = Rect::from_min_max(
        Pos2::new(
            (x - gx) as f32 / width as f32,
            (y - gy) as f32 / height as f32,
        ),
        Pos2::new(
            (ex - gx) as f32 / width as f32,
            (ey - gy) as f32 / height as f32,
        ),
    );
    let source = Rect::from_min_max(
        Pos2::new((x * scale) as f32, (y * scale) as f32),
        Pos2::new(
            (ex * scale).min(img.width()) as f32,
            (ey * scale).min(img.height()) as f32,
        ),
    );
    Tile {
        key,
        source,
        uv,
        color,
    }
}

fn sample_block(img: &image::RgbaImage, x: u32, y: u32, scale: u32) -> egui::Color32 {
    let right = (x + scale).min(img.width());
    let bottom = (y + scale).min(img.height());
    let mut sums = [0u64; 4];
    for row in y..bottom {
        let start = ((row * img.width() + x) * 4) as usize;
        let end = start + (right - x) as usize * 4;
        for &[r, g, b, a] in img.as_raw()[start..end].as_chunks::<4>().0 {
            let a = u64::from(a);
            sums[0] += u64::from(r) * a;
            sums[1] += u64::from(g) * a;
            sums[2] += u64::from(b) * a;
            sums[3] += a;
        }
    }
    let count = u64::from((right - x) * (bottom - y));
    let channel = |sum: u64| ((sum + count * 255 / 2) / (count * 255)) as u8;
    egui::Color32::from_rgba_premultiplied(
        channel(sums[0]),
        channel(sums[1]),
        channel(sums[2]),
        ((sums[3] + count / 2) / count) as u8,
    )
}

/// Unweighted mean of each channel over a `scale`-sized block, for single-channel views.
///
/// Unlike [`sample_block`], alpha does not weight the color channels, so values hidden under
/// transparent pixels look the same zoomed out as at 100 %.
fn mean_block(img: &image::RgbaImage, x: u32, y: u32, scale: u32) -> [u8; 4] {
    let right = (x + scale).min(img.width());
    let bottom = (y + scale).min(img.height());
    let mut sums = [0u64; 4];
    for row in y..bottom {
        let start = ((row * img.width() + x) * 4) as usize;
        let end = start + (right - x) as usize * 4;
        for pixel in img.as_raw()[start..end].as_chunks::<4>().0 {
            for (sum, &value) in sums.iter_mut().zip(pixel) {
                *sum += u64::from(value);
            }
        }
    }

    let count = u64::from((right - x) * (bottom - y));
    sums.map(|sum| u8::try_from((sum + count / 2) / count).expect("a mean of u8 values fits in u8"))
}

// Start with a single whole-image overview. Each finer level covers only
// the visible area. Reserve space for the final level even on huge displays.
fn pyramid(size: [u32; 2], image: Rect, clip: Rect, density: f32) -> Vec<Key> {
    let fine = visible_keys(size, image, clip, density);
    let last = fine.first().map_or(0, |k| k.level);
    let first = size[0]
        .max(size[1])
        .div_ceil(SIDE)
        .next_power_of_two()
        .ilog2();
    let mut keys = vec![Key {
        level: first,
        x: 0,
        y: 0,
    }];
    if !fine.is_empty() && first > last {
        for level in ((last + 1)..first).rev() {
            let start = keys.len();
            let parents = fine.iter().map(|k| Key {
                level,
                x: k.x >> (level - last),
                y: k.y >> (level - last),
            });
            for key in parents {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
            if keys.len() + fine.len() > MAX_TILES {
                keys.truncate(start);
                break;
            }
        }
        keys.extend(fine);
    }
    keys
}

fn complete_level(keys: &[Key], cached: impl Fn(&Key) -> bool) -> Option<&[Key]> {
    keys.chunk_by(|a, b| a.level == b.level)
        .rev()
        .find(|level| level.iter().all(&cached))
}

#[derive(Clone, Copy, PartialEq)]
struct Token {
    document: (u64, u64),
    side: u32,
    /// Tiles built for another display mode are stale, like tiles of another revision.
    display: Display,
}

/// How tiles are sampled: nearest-neighbor when magnified, so every image pixel stays a sharp
/// square, and linear when reduced, so downscaled views stay smooth.
const PIXELS: egui::TextureOptions = egui::TextureOptions {
    magnification: egui::TextureFilter::Nearest,
    minification: egui::TextureFilter::Linear,
    wrap_mode: egui::TextureWrapMode::ClampToEdge,
    mipmap_mode: None,
};

struct Batch {
    generation: u64,
    token: Token,
    pixels: Arc<Pixels>,
    keys: Vec<Key>,
}
struct Cached {
    texture: egui::TextureHandle,
    source: Rect,
    uv: Rect,
    bytes: usize,
    touched: u64,
}
pub struct Renderer {
    queue: Arc<Latest<Batch>>,
    receiver: Receiver<(Token, Tile)>,
    generation: Arc<AtomicU64>,
    token: Option<Token>,
    cache: HashMap<Key, Cached>,
    last_needed: Vec<Key>,
    frame: u64,
}
impl Renderer {
    pub fn new(ctx: egui::Context) -> Self {
        let queue = Arc::new(Latest::<Batch>::new());
        let generation = Arc::new(AtomicU64::new(0));
        let (sender, receiver) = mpsc::sync_channel(4);
        let (q, g) = (queue.clone(), generation.clone());
        std::thread::Builder::new()
            .name("voir-tiles".into())
            .spawn(move || {
                while let Some(batch) = q.take() {
                    for key in batch.keys {
                        if g.load(Ordering::Relaxed) != batch.generation {
                            break;
                        }
                        let tile =
                            build_region(&batch.pixels, key, batch.token.side, batch.token.display);
                        if sender.send((batch.token, tile)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                }
            })
            .expect("start tile worker");
        Self {
            queue,
            receiver,
            generation,
            token: None,
            cache: HashMap::new(),
            last_needed: vec![],
            frame: 0,
        }
    }
    pub fn clear(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.cache.clear();
        self.token = None;
        self.last_needed.clear();
        while self.receiver.try_recv().is_ok() {}
    }
    /// The coarsest level is also the navigator image.
    pub fn overview(&self) -> Option<egui::TextureId> {
        self.cache
            .get(self.last_needed.first()?)
            .map(|tile| tile.texture.id())
    }

    pub fn paint(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        rect: Rect,
        clip: Rect,
        source: Source,
    ) {
        let Source {
            pixels,
            document,
            display,
        } = source;
        let needed = pyramid(
            [pixels.image.width(), pixels.image.height()],
            rect,
            clip,
            ctx.pixels_per_point(),
        );
        let width = pixels.image.width();
        self.prepare(
            ctx,
            pixels,
            Token {
                document,
                side: SIDE,
                display,
            },
            &needed,
        );
        let zoom = rect.width() / width as f32;
        // A partial layer would show rectangular patches of sharper detail.
        // Paint just one complete layer, also avoiding repeated alpha blending.
        if let Some(level) = complete_level(&needed, |key| self.cache.contains_key(key)) {
            for key in level {
                let tile = self.cache.get_mut(key).unwrap();
                tile.touched = self.frame;
                let dest = Rect::from_min_max(
                    rect.min + tile.source.min.to_vec2() * zoom,
                    rect.min + tile.source.max.to_vec2() * zoom,
                );
                if dest.intersects(clip) {
                    painter.image(tile.texture.id(), dest, tile.uv, egui::Color32::WHITE);
                }
            }
        }
    }

    /// Spherical projection samples both lenses at once. Keep a small preview and
    /// the finest whole texture that fits the device and the existing cache.
    pub fn panorama(&mut self, ctx: &egui::Context, source: Source) -> Option<egui::TextureId> {
        let Source {
            pixels,
            document,
            display,
        } = source;
        let (w, h) = pixels.image.dimensions();
        let side = w.max(h);
        let limit = ctx.input(|i| i.max_texture_side as u32).max(1);
        let mut level = 0;
        while side.div_ceil(1 << level) > limit
            || u64::from(w.div_ceil(1 << level)) * u64::from(h.div_ceil(1 << level)) * 4
                > CACHE_BYTES as u64 * 3 / 4
        {
            level += 1;
        }
        let needed = [
            Key {
                level: level + 2,
                x: 0,
                y: 0,
            },
            Key { level, x: 0, y: 0 },
        ];
        self.prepare(
            ctx,
            pixels,
            Token {
                document,
                side,
                display,
            },
            &needed,
        );
        needed
            .iter()
            .rev()
            .find_map(|k| self.cache.get(k).map(|t| t.texture.id()))
    }

    fn prepare(&mut self, ctx: &egui::Context, pixels: Arc<Pixels>, token: Token, needed: &[Key]) {
        if self.token != Some(token) {
            self.clear();
            self.token = Some(token);
        }
        self.frame += 1;
        // Bounded upload work per frame; all pixel conversion happened on the worker.
        for upload in 0..4 {
            let Ok((result_token, tile)) = self.receiver.try_recv() else {
                break;
            };
            if upload == 3 {
                ctx.request_repaint();
            }
            if result_token != token {
                continue;
            }
            let bytes = tile.color.pixels.len() * 4;
            let texture = ctx.load_texture(
                format!("tile-{}-{}-{}", tile.key.level, tile.key.x, tile.key.y),
                tile.color,
                PIXELS,
            );
            self.cache.insert(
                tile.key,
                Cached {
                    texture,
                    source: tile.source,
                    uv: tile.uv,
                    bytes,
                    touched: self.frame,
                },
            );
        }
        if self.last_needed != needed {
            let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
            let keys = needed
                .iter()
                .filter(|k| !self.cache.contains_key(k))
                .copied()
                .collect();
            self.queue.put(Batch {
                generation,
                token,
                pixels,
                keys,
            });
            self.last_needed = needed.to_vec();
        }
        let mut bytes: usize = self.cache.values().map(|t| t.bytes).sum();
        while bytes > CACHE_BYTES {
            let oldest = self
                .cache
                .iter()
                .filter(|(k, _)| !needed.contains(k))
                .min_by_key(|(_, t)| t.touched)
                .map(|(k, _)| *k);
            if let Some(key) = oldest {
                bytes -= self.cache.remove(&key).unwrap().bytes;
            } else {
                break;
            }
        }
    }
}
impl Drop for Renderer {
    fn drop(&mut self) {
        self.queue.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Vec2;
    #[test]
    fn single_channels_are_opaque_gray_or_tinted() {
        let pixel = [200, 100, 50, 0];
        let gray = |channel| {
            Display {
                channel,
                tint: false,
            }
            .color(pixel)
        };
        assert_eq!(gray(Channel::Red), egui::Color32::from_gray(200));
        assert_eq!(gray(Channel::Blue), egui::Color32::from_gray(50));
        assert_eq!(gray(Channel::Alpha), egui::Color32::from_gray(0));
        assert_eq!(gray(Channel::Luminance), egui::Color32::from_gray(118));
        let tinted = |channel| {
            Display {
                channel,
                tint: true,
            }
            .color(pixel)
        };
        assert_eq!(tinted(Channel::Green), egui::Color32::from_rgb(0, 100, 0));
        assert_eq!(tinted(Channel::Luminance), egui::Color32::from_gray(118));
        assert_eq!(
            gray(Channel::Composite),
            egui::Color32::from_rgba_unmultiplied(200, 100, 50, 0)
        );
    }
    #[test]
    fn color_space_channels_read_their_space() {
        let red = [255, 0, 0, 255];
        let gray = [128, 128, 128, 255];
        let value = |channel: Channel, pixel| channel.value(pixel).unwrap();
        assert_eq!(value(Channel::Hue, red), 0);
        assert_eq!(value(Channel::HslSaturation, red), 255);
        assert_eq!(value(Channel::HslLightness, red), 128);
        assert_eq!(value(Channel::HsvValue, red), 255);
        assert!(
            value(Channel::OklabA, red) > 160,
            "red lies on the red side of a"
        );
        assert!(
            value(Channel::OklabA, gray).abs_diff(128) <= 1,
            "gray is neutral"
        );
        assert_eq!(value(Channel::OklabChroma, gray), 0);
        assert_eq!(value(Channel::HsvSaturation, gray), 0);

        let tinted = Display {
            channel: Channel::Hue,
            tint: true,
        };
        assert_eq!(tinted.color(red), egui::Color32::from_rgb(255, 0, 0));
        assert_eq!(tinted.color(gray), egui::Color32::from_gray(128));
    }

    #[test]
    fn channel_histograms_count_the_viewed_values() {
        let image = image::RgbaImage::from_fn(4, 1, |x, _| {
            image::Rgba([if x < 3 { 200 } else { 10 }, 0, 0, 255])
        });
        assert!(Channel::Composite.histogram(&image).is_none());

        let red = Channel::Red.histogram(&image).unwrap();
        assert_eq!((red[200], red[10], red.iter().sum::<u32>()), (3, 1, 4));
        let alpha = Channel::Alpha.histogram(&image).unwrap();
        assert_eq!(alpha[255], 4);
    }

    #[test]
    fn channel_tiles_cover_downsampled_levels() {
        // Fully transparent, so an alpha-weighted average would turn the color black.
        let image = image::RgbaImage::from_pixel(4, 4, image::Rgba([10, 20, 30, 0]));
        let pixels = Pixels::new(image);
        let display = Display {
            channel: Channel::Green,
            tint: false,
        };
        for level in [0, 1] {
            let tile = build_region(&pixels, Key { level, x: 0, y: 0 }, 8, display);
            assert!(
                tile.color
                    .pixels
                    .iter()
                    .all(|&p| p == egui::Color32::from_gray(20))
            );
        }
    }
    #[test]
    fn jpeg_fit_is_presented_one_complete_level_at_a_time() {
        let image = Rect::from_min_size(Pos2::ZERO, Vec2::new(4096., 1864.) * (1136. / 4096.));
        let keys = pyramid([4096, 1864], image, image, 1.);
        assert_eq!(keys.len(), 11);
        for (uploaded, expected, count) in [(1, 3, 1), (2, 3, 1), (3, 2, 2), (10, 2, 2), (11, 1, 8)]
        {
            let layer = complete_level(&keys, |k| keys[..uploaded].contains(k)).unwrap();
            assert_eq!(layer.len(), count);
            assert!(layer.iter().all(|k| k.level == expected));
        }
    }

    #[test]
    fn mip_averaging_ignores_hidden_color_and_handles_partial_blocks() {
        let mut img = image::RgbaImage::from_pixel(3, 1, image::Rgba([255, 0, 0, 255]));
        img.put_pixel(1, 0, image::Rgba([0, 255, 255, 0]));
        assert_eq!(sample_block(&img, 0, 0, 2).to_array(), [128, 0, 0, 128]);
        assert_eq!(sample_block(&img, 2, 0, 2).to_array(), [255, 0, 0, 255]);
    }

    #[test]
    fn full_resolution_tiles_cover_edges_and_preserve_pixels() {
        let pixels = Pixels::new(image::RgbaImage::from_fn(1030, 520, |x, y| {
            image::Rgba([(x % 256) as u8, (y % 256) as u8, 7, 255])
        }));
        let tile = build(
            &pixels,
            Key {
                level: 0,
                x: 2,
                y: 1,
            },
        );
        assert_eq!(
            tile.source,
            Rect::from_min_max(Pos2::new(1024.0, 512.0), Pos2::new(1030.0, 520.0))
        );
        assert_eq!(tile.color.size, [7, 9]);
        assert_eq!(tile.color[(1, 1)], egui::Color32::from_rgb(0, 0, 7));
        let image = Rect::from_min_size(Pos2::ZERO, Vec2::new(1030.0, 520.0));
        assert_eq!(visible_keys([1030, 520], image, image, 1.0).len(), 6);
    }
    #[test]
    fn only_visible_tiles_and_appropriate_mip_are_requested() {
        let image = Rect::from_min_size(Pos2::ZERO, Vec2::new(10000.0, 10000.0));
        let viewport = Rect::from_min_size(Pos2::new(512.0, 512.0), Vec2::splat(500.0));
        assert_eq!(
            visible_keys([10000, 10000], image, viewport, 1.0),
            vec![Key {
                level: 0,
                x: 1,
                y: 1
            }]
        );
        let small = Rect::from_min_size(Pos2::ZERO, Vec2::splat(1000.0));
        assert!(
            visible_keys([10000, 10000], small, small, 1.0)
                .iter()
                .all(|k| k.level == 3)
        );
    }
}
