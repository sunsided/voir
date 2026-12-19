//! Playback of animated GIF, WebP and PNG images.
//!
//! Like palette cycling, playback is a display effect: frames go into a texture that the canvas
//! draws over the tiles, and the document keeps the still image that edits and saves work on.

use eframe::egui;
use std::{sync::Arc, time::Duration};
use voir::imaging::Animation;

/// How long a frame stays when its file asks for less than [`MIN_DELAY`]: browsers do the same,
/// and many GIFs rely on it.
const DEFAULT_DELAY: f64 = 0.1;
/// The shortest frame delay, in seconds, that is honored as written.
const MIN_DELAY: f64 = 0.02;

/// Plays the frames of one animated image.
pub(super) struct Player {
    animation: Arc<Animation>,
    /// The frame shown now.
    index: usize,
    /// When, in egui input time, the frame shown now is replaced.
    due: Option<f64>,
    /// The frame texture and the index of the frame it holds.
    texture: Option<(usize, egui::TextureHandle)>,
}

impl Player {
    pub(super) fn new(animation: Arc<Animation>) -> Self {
        Self {
            animation,
            index: 0,
            due: None,
            texture: None,
        }
    }

    /// Whether any frame has a transparent pixel.
    pub(super) fn has_alpha(&self) -> bool {
        self.animation.has_alpha
    }

    /// The frame to draw over the canvas now, or `None` when it does not fit in a texture.
    /// Advances to the frame due now and schedules the repaint for the next one.
    pub(super) fn overlay(&mut self, ctx: &egui::Context) -> Option<egui::TextureId> {
        let frames = &self.animation.frames;
        let (width, height) = frames[0].buffer().dimensions();
        let side = ctx.input(|i| i.max_texture_side);
        if width as usize > side || height as usize > side {
            return None;
        }

        let wait = self.step(ctx.input(|i| i.time));
        ctx.request_repaint_after(Duration::from_secs_f64(wait));

        if self
            .texture
            .as_ref()
            .is_none_or(|(shown, _)| *shown != self.index)
        {
            let buffer = self.animation.frames[self.index].buffer();
            let size = [buffer.width() as usize, buffer.height() as usize];
            let color = egui::ColorImage::from_rgba_unmultiplied(size, buffer.as_raw());
            match &mut self.texture {
                Some((shown, texture)) => {
                    texture.set(color, egui::TextureOptions::NEAREST);
                    *shown = self.index;
                }
                None => {
                    let texture =
                        ctx.load_texture("animation", color, egui::TextureOptions::NEAREST);
                    self.texture = Some((self.index, texture));
                }
            }
        }

        self.texture.as_ref().map(|(_, texture)| texture.id())
    }

    /// Moves to the frame due at `now`, in seconds, and returns how long until the next one.
    fn step(&mut self, now: f64) -> f64 {
        let frames = &self.animation.frames;
        let due = self.due.get_or_insert(now + delay(&frames[self.index]));
        while now >= *due {
            self.index = (self.index + 1) % frames.len();
            *due += delay(&frames[self.index]);
            // After a pause, such as an edit or a hidden window, go on from here, not catch up.
            if now - *due > 1.0 {
                *due = now + delay(&frames[self.index]);
            }
        }
        *due - now
    }
}

/// How long `frame` stays, in seconds.
fn delay(frame: &image::Frame) -> f64 {
    let (numerator, denominator) = frame.delay().numer_denom_ms();
    let seconds = f64::from(numerator) / f64::from(denominator.max(1)) / 1000.0;
    if seconds < MIN_DELAY {
        DEFAULT_DELAY
    } else {
        seconds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-pixel frame shown for `ms` milliseconds.
    fn frame(ms: u32) -> image::Frame {
        image::Frame::from_parts(
            image::RgbaImage::new(1, 1),
            0,
            0,
            image::Delay::from_numer_denom_ms(ms, 1),
        )
    }

    #[test]
    fn frames_advance_on_time_wrap_around_and_resume_after_a_pause() {
        let mut player = Player::new(Arc::new(Animation {
            frames: vec![frame(100), frame(100), frame(100)],
            has_alpha: false,
        }));
        let mut at = |now| {
            let wait = player.step(now);
            (player.index, (wait * 1000.0).round())
        };
        assert_eq!(at(0.0), (0, 100.0));
        assert_eq!(at(0.05), (0, 50.0));
        assert_eq!(at(0.15), (1, 50.0));
        assert_eq!(at(0.31), (0, 90.0));
        // Ten seconds hidden: one step on, then a full frame from now.
        assert_eq!(at(10.3), (1, 100.0));
    }

    #[test]
    fn delays_too_short_to_honor_show_for_a_tenth_of_a_second() {
        assert!((delay(&frame(0)) - DEFAULT_DELAY).abs() < 1e-9);
        assert!((delay(&frame(10)) - DEFAULT_DELAY).abs() < 1e-9);
        assert!((delay(&frame(20)) - 0.02).abs() < 1e-9);
        assert!((delay(&frame(500)) - 0.5).abs() < 1e-9);
    }
}
