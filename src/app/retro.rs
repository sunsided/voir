//! The Palette page of the inspector panel for indexed images ([`Indexed`]): palette choice,
//! pixel aspect, an index view and palette cycling.
//!
//! A settings change renders the indices again and records the result as one edit, so saving
//! writes what is shown and undo restores the previous settings. The page remembers which
//! settings produced each revision; after any other edit, its controls lock until that edit is
//! undone, so a palette change never silently drops an edit.
//!
//! Palette cycling is a display effect: while it plays, frames are rendered into a texture that
//! the canvas draws over the tiles, and the document keeps its unanimated pixels.

use super::{
    ACCENT,
    inspector::{SUB, section, tab},
};
use eframe::egui::{self, Color32, RichText, Sense, Ui, vec2};
use std::{collections::HashMap, sync::Arc, time::Duration};
use voir::{
    document::Document,
    imaging::Pixels,
    retro::{Indexed, Settings},
};

/// Shortest pause between two animation frames.
const MIN_FRAME: Duration = Duration::from_millis(8);
/// Swatches per row in the palette preview.
const SWATCH_COLUMNS: usize = 16;

/// State of the Palette page for the open indexed image.
pub(super) struct Page {
    /// Whether the page is shown in the inspector.
    pub(super) open: bool,
    /// The decoded indices and palettes.
    source: Arc<Indexed>,
    /// The settings the controls show: those of the current revision when it has any.
    settings: Settings,
    /// The settings each revision was rendered with; revisions made by other edits are absent.
    rendered: HashMap<u64, Settings>,
    /// Palette cycling is running.
    playing: bool,
    /// Cycling speed multiplier, 1.0 being the file's own rate.
    speed: f32,
    /// One flag per [`Indexed::cycles`] entry.
    enabled: Vec<bool>,
    /// Animation time in seconds at speed 1, advanced while playing.
    clock: f64,
    /// Wall-clock time of the last advance, in egui's input time.
    last: Option<f64>,
    /// The frame on screen while cycling plays or is paused: its colors, the settings it was
    /// rendered with, and its texture.
    frame: Option<(Vec<[u8; 3]>, Settings, egui::TextureHandle)>,
}

impl Page {
    /// A page for `source`, as it was rendered with default settings for revision 0. With
    /// `auto_open`, it opens by itself when the image has anything to adjust beyond the index
    /// view.
    pub(super) fn new(source: Arc<Indexed>, auto_open: bool) -> Self {
        let open = auto_open
            && (source.palettes.len() > 1 || !source.cycles.is_empty() || source.aspect.is_some());
        Self {
            open,
            enabled: vec![true; source.cycles.len()],
            source,
            settings: Settings::default(),
            rendered: HashMap::from([(0, Settings::default())]),
            playing: false,
            speed: 1.0,
            clock: 0.0,
            last: None,
            frame: None,
        }
    }

    /// Records that `revision` holds the pixels the last returned render produced.
    pub(super) fn recorded(&mut self, revision: u64) {
        self.rendered.insert(revision, self.settings);
    }

    /// Lays out the page for `doc`. Returns newly rendered pixels to record as an edit when a
    /// setting changed; `editable` is false while another edit or a save is running.
    pub(super) fn ui(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        editable: bool,
    ) -> Option<Arc<Pixels>> {
        let current = self.rendered.get(&doc.revision).copied();
        if let Some(settings) = current {
            self.settings = settings;
        }

        let mut wanted = self.settings;
        ui.add_enabled_ui(current.is_some() && editable, |ui| {
            self.palette_controls(ui, &mut wanted);
            self.display_controls(ui, &mut wanted);
        });
        if current.is_none() {
            ui.label(
                RichText::new(
                    "The image was edited after decoding. Undo those edits to change these settings.",
                )
                .size(12.)
                .color(SUB),
            );
        }

        self.cycling_controls(ui);
        if wanted == self.settings || current.is_none() || !editable {
            return None;
        }

        self.settings = wanted;
        let colors = self.source.colors_at(&wanted, 0.0, &[]);

        Some(Arc::new(Pixels::new(self.source.render(&wanted, &colors))))
    }

    /// The palette choice and a swatch of every color.
    fn palette_controls(&self, ui: &mut Ui, wanted: &mut Settings) {
        section(ui, "PALETTE");
        if self.source.palettes.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                for (index, palette) in self.source.palettes.iter().enumerate() {
                    if tab(ui, &palette.name, wanted.palette == index).clicked() {
                        wanted.palette = index;
                    }
                }
            });
        }

        let colors = match &self.frame {
            Some((colors, _, _)) => colors.clone(),
            None => self.source.colors_at(wanted, 0.0, &[]),
        };
        self.swatches(ui, &colors);
    }

    /// Draws the colors the image uses, [`SWATCH_COLUMNS`] per row.
    fn swatches(&self, ui: &mut Ui, colors: &[[u8; 3]]) {
        let used = usize::from(self.source.indices.iter().copied().max().unwrap_or(0)) + 1;
        let count = used
            .max(self.source.palettes[0].colors.len())
            .min(colors.len());
        let side = (ui.available_width() / SWATCH_COLUMNS as f32).floor();
        let rows = count.div_ceil(SWATCH_COLUMNS);
        let (rect, _) = ui.allocate_exact_size(
            vec2(side * SWATCH_COLUMNS as f32, side * rows as f32),
            Sense::hover(),
        );
        for (index, &[r, g, b]) in colors.iter().take(count).enumerate() {
            let min = rect.min
                + vec2(
                    (index % SWATCH_COLUMNS) as f32,
                    (index / SWATCH_COLUMNS) as f32,
                ) * side;
            let swatch = egui::Rect::from_min_size(min, vec2(side, side)).shrink(1.);
            ui.painter()
                .rect_filled(swatch, 2, Color32::from_rgb(r, g, b));
        }
    }

    /// Pixel aspect and index view.
    fn display_controls(&self, ui: &mut Ui, wanted: &mut Settings) {
        section(ui, "DISPLAY");
        if let Some(aspect) = self.source.aspect {
            let rows = (self.source.height as f32 * aspect).round();
            ui.checkbox(
                &mut wanted.original_aspect,
                format!("Original pixel aspect ({} × {rows})", self.source.width),
            )
            .on_hover_text(format!(
                "Pixels on the original screen were {aspect:.2} times as tall as wide; rows are repeated to match"
            ));
        }

        ui.checkbox(
            &mut wanted.index_view,
            "Show palette indices as gray levels",
        );
    }

    /// Play and pause, speed and one toggle per range, for images with palette cycling.
    fn cycling_controls(&mut self, ui: &mut Ui) {
        if self.source.cycles.is_empty() {
            return;
        }

        section(ui, "COLOR CYCLING");
        ui.horizontal(|ui| {
            let label = if self.playing { "Pause" } else { "Play" };
            let button = egui::Button::new(RichText::new(label).strong().color(ACCENT))
                .fill(Color32::from_rgb(50, 62, 43))
                .min_size(vec2(72., 28.));
            let playable = self.enabled.contains(&true) && self.fits(ui.ctx());
            if ui
                .add_enabled(playable, button)
                .on_disabled_hover_text(
                    "Enable a range; images larger than a GPU texture cannot cycle",
                )
                .clicked()
            {
                self.playing = !self.playing;
                self.last = None;
            }

            ui.add(
                egui::Slider::new(&mut self.speed, 0.1..=4.0)
                    .logarithmic(true)
                    .suffix("×"),
            );
        });
        for (cycle, on) in self.source.cycles.iter().zip(&mut self.enabled) {
            let direction = if cycle.reverse { ", reversed" } else { "" };
            ui.checkbox(
                on,
                format!(
                    "Colors {}–{} · {:.1} steps/s{direction}",
                    cycle.low,
                    cycle.high,
                    cycle.steps_per_second()
                ),
            );
        }
    }

    /// The animation frame to draw over the canvas, while cycling plays or is paused on a
    /// revision this page rendered. Advances the animation and schedules the next frame.
    pub(super) fn overlay(
        &mut self,
        ctx: &egui::Context,
        revision: u64,
    ) -> Option<egui::TextureId> {
        let showing = self.rendered.get(&revision) == Some(&self.settings);
        if !showing || !self.enabled.contains(&true) || !self.fits(ctx) {
            self.frame = None;
            self.playing = false;
            self.clock = 0.0;
            self.last = None;
            return None;
        }

        if self.playing {
            self.advance(ctx);
        } else {
            self.last = None;
            self.frame.as_ref()?;
        }

        let colors = self
            .source
            .colors_at(&self.settings, self.clock, &self.enabled);
        let current = |(shown, settings, _): &(Vec<[u8; 3]>, Settings, _)| {
            *shown == colors && *settings == self.settings
        };
        if !self.frame.as_ref().is_some_and(current) {
            self.upload(ctx, colors);
        }

        self.frame.as_ref().map(|(_, _, texture)| texture.id())
    }

    /// Renders the image with `colors` into the frame texture.
    fn upload(&mut self, ctx: &egui::Context, colors: Vec<[u8; 3]>) {
        let image = self.source.render(&self.settings, &colors);
        let size = [image.width() as usize, image.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
        match &mut self.frame {
            Some((shown, settings, texture)) => {
                texture.set(color, egui::TextureOptions::NEAREST);
                *shown = colors;
                *settings = self.settings;
            }
            None => {
                let texture =
                    ctx.load_texture("palette-cycling", color, egui::TextureOptions::NEAREST);
                self.frame = Some((colors, self.settings, texture));
            }
        }
    }

    /// Whether the rendered image fits in one GPU texture, which the animation needs.
    fn fits(&self, ctx: &egui::Context) -> bool {
        let rows = self.source.height as f32 * self.source.aspect.unwrap_or(1.0).max(1.0);
        let side = ctx.input(|i| i.max_texture_side) as f32;

        self.source.width as f32 <= side && rows <= side
    }

    /// Moves the animation clock by the time since the last frame, times the speed, and asks
    /// for a repaint when the fastest enabled range takes its next step.
    fn advance(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        self.clock += (now - self.last.unwrap_or(now)) * f64::from(self.speed);
        self.last = Some(now);
        let fastest = self
            .source
            .cycles
            .iter()
            .zip(&self.enabled)
            .filter(|(_, on)| **on)
            .map(|(cycle, _)| cycle.steps_per_second())
            .fold(0.0, f64::max)
            * f64::from(self.speed);
        let wait = Duration::from_secs_f64(1.0 / fastest.max(0.1)).max(MIN_FRAME);
        ctx.request_repaint_after(wait);
    }
}
