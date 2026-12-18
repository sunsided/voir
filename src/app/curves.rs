//! The Curves dialog: edits a [`Curves`] set over the image's histogram, previews it on the
//! canvas, and hands back a compiled [`Mapping`] to apply as one edit.
//!
//! The preview maps a downscaled copy of the image on the UI thread whenever the curves change.
//! It is drawn instead of the tiles, so dragging never invalidates the tile cache.

use super::{ACCENT, MUTED};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use image::RgbaImage;
use std::sync::Arc;
use voir::{
    curves::{self, Curve, Curves, Mapping, Space},
    document::Document,
};

/// Longest side of the preview copy, in pixels.
const PREVIEW_SIDE: u32 = 1600;
/// Side of the curve editor, in points.
const EDITOR_SIDE: f32 = 280.0;
/// How close, in points, the pointer must be to grab a point.
const GRAB_RADIUS: f32 = 10.0;
/// Colors of the three channel histograms when all are shown at once.
const CHANNEL_COLORS: [Color32; 3] = [
    Color32::from_rgb(255, 111, 130),
    Color32::from_rgb(204, 245, 112),
    Color32::from_rgb(146, 205, 255),
];

/// Identifies the pixels a cached histogram or preview copy was made from.
type Source = (u64, u64);
/// Per-channel histogram bins, as [`curves::histogram`] returns them.
type Bins = [[u32; 256]; 3];

/// What the dialog asks the app to do.
pub(super) enum Outcome {
    /// Apply this mapping as an edit.
    Apply(Arc<Mapping>),
    /// The dialog was closed.
    Close,
}

/// State of the open Curves dialog.
pub(super) struct Dialog {
    /// The curves being edited.
    curves: Curves,
    /// The curve on screen: 0 is the master curve, 1 to 3 the space's channels.
    channel: usize,
    /// Index of the point being dragged, if any.
    drag: Option<usize>,
    /// Histogram of the image in a color space, cached per document revision and space.
    histogram: Option<((Source, Space), Bins)>,
    /// Downscaled copy of the image the preview is computed from.
    base: Option<(Source, Arc<RgbaImage>)>,
    /// The mapped preview, `None` while the curves are an identity.
    preview: Option<egui::TextureHandle>,
    /// The curves or the image changed since the preview was made.
    stale: bool,
}

impl Dialog {
    /// A dialog with identity curves in sRGB.
    pub(super) fn new() -> Self {
        Self {
            curves: Curves::default(),
            channel: 0,
            drag: None,
            histogram: None,
            base: None,
            preview: None,
            stale: true,
        }
    }

    /// The preview to draw over the image, while the curves change anything.
    pub(super) fn preview(&self) -> Option<egui::TextureId> {
        self.preview.as_ref().map(egui::TextureHandle::id)
    }

    /// Shows the dialog for `doc`, opened under `id`. `editable` enables Apply.
    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        doc: &Document,
        id: u64,
        editable: bool,
    ) -> Option<Outcome> {
        let source = (id, doc.revision);
        let mut open = true;
        let mut outcome = None;
        egui::Window::new("Curves")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                self.controls(ui);
                let histogram = self.histogram(doc, source);
                self.stale |= self.editor(ui, &histogram);
                outcome = self.buttons(ui, editable);
            });
        if !open {
            return Some(Outcome::Close);
        }

        self.refresh_preview(ctx, doc, source);
        outcome
    }

    /// The color space selector and the channel tabs.
    fn controls(&mut self, ui: &mut Ui) {
        egui::ComboBox::from_label("Color space")
            .selected_text(self.curves.space.label())
            .show_ui(ui, |ui| {
                for space in Space::ALL {
                    self.stale |= ui
                        .selectable_value(&mut self.curves.space, space, space.label())
                        .changed();
                }
            });
        ui.horizontal_wrapped(|ui| {
            let space = self.curves.space;
            let names = std::iter::once(space.master_label()).chain(space.channels());
            for (index, name) in names.enumerate() {
                if ui.selectable_label(self.channel == index, name).clicked() {
                    self.channel = index;
                    self.drag = None;
                }
            }
        });
        ui.label(
            RichText::new("Drag to add or move points · double-click a point to remove it")
                .small()
                .color(MUTED),
        );
    }

    /// Reset and Apply. Returns [`Outcome::Apply`] when Apply was clicked.
    fn buttons(&mut self, ui: &mut Ui, editable: bool) -> Option<Outcome> {
        let mut outcome = None;
        ui.horizontal(|ui| {
            if ui.button("Reset curve").clicked() {
                *self.curve_mut() = Curve::default();
                self.stale = true;
            }

            if ui.button("Reset all").clicked() {
                self.curves = Curves {
                    space: self.curves.space,
                    ..Curves::default()
                };
                self.stale = true;
            }

            let apply = egui::Button::new(RichText::new("Apply curves").color(ACCENT));
            if ui
                .add_enabled(editable && !self.curves.is_identity(), apply)
                .clicked()
            {
                outcome = Some(Outcome::Apply(Arc::new(self.curves.compile())));
                self.curves = Curves {
                    space: self.curves.space,
                    ..Curves::default()
                };
                self.stale = true;
            }
        });

        outcome
    }

    /// The curve on screen.
    fn curve(&self) -> &Curve {
        match self.channel {
            0 => &self.curves.master,
            i => &self.curves.channels[i - 1],
        }
    }

    /// The curve on screen, for editing.
    fn curve_mut(&mut self) -> &mut Curve {
        match self.channel {
            0 => &mut self.curves.master,
            i => &mut self.curves.channels[i - 1],
        }
    }

    /// The histogram of `doc` in the current space, computed once per revision and space.
    fn histogram(&mut self, doc: &Document, source: Source) -> Bins {
        let key = (source, self.curves.space);
        match &self.histogram {
            Some((cached, bins)) if *cached == key => *bins,
            _ => {
                let bins = curves::histogram(&doc.pixels.image, self.curves.space);
                self.histogram = Some((key, bins));
                bins
            }
        }
    }

    /// Draws the curve over the histogram and handles point editing. Returns whether the
    /// curve changed.
    fn editor(&mut self, ui: &mut Ui, histogram: &Bins) -> bool {
        let (rect, response) =
            ui.allocate_exact_size(vec2(EDITOR_SIDE, EDITOR_SIDE), Sense::click_and_drag());
        let changed = self.edit_points(&response, rect);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0_f32, Color32::from_rgb(15, 17, 20));
        for n in 1..4 {
            let offset = n as f32 * rect.width() / 4.0;
            let stroke = Stroke::new(1.0_f32, Color32::from_rgb(40, 44, 51));
            painter.vline(rect.left() + offset, rect.y_range(), stroke);
            painter.hline(rect.x_range(), rect.top() + offset, stroke);
        }

        self.paint_histogram(&painter, rect, histogram);
        painter.line_segment(
            [rect.left_bottom(), rect.right_top()],
            Stroke::new(1.0_f32, Color32::from_rgb(60, 66, 76)),
        );
        self.paint_curve(&painter, rect);

        changed
    }

    /// Adds, moves and removes points from pointer input on the editor.
    fn edit_points(&mut self, response: &egui::Response, rect: Rect) -> bool {
        let Some(pointer) = response.interact_pointer_pos() else {
            return false;
        };
        let value = from_screen(rect, pointer);
        let nearest = self.nearest_point(rect, pointer);
        if response.double_clicked() {
            if let Some(index) = nearest {
                self.curve_mut().remove(index);
                self.drag = None;
                return true;
            }

            return false;
        }

        if response.drag_started() {
            self.drag = nearest.or_else(|| self.curve_mut().insert(value));
            return self.drag.is_some() && nearest.is_none();
        }

        if response.clicked() && nearest.is_none() {
            return self.curve_mut().insert(value).is_some();
        }

        if response.dragged()
            && let Some(index) = self.drag
        {
            self.curve_mut().move_point(index, value);
            return true;
        }

        if response.drag_stopped() {
            self.drag = None;
        }

        false
    }

    /// Index of the point within [`GRAB_RADIUS`] of `pointer`, if any.
    fn nearest_point(&self, rect: Rect, pointer: Pos2) -> Option<usize> {
        self.curve()
            .points()
            .iter()
            .map(|&point| to_screen(rect, point).distance(pointer))
            .enumerate()
            .filter(|&(_, distance)| distance <= GRAB_RADIUS)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index)
    }

    /// Draws the histogram behind the curve: the selected channel, or all three for the master
    /// curve in RGB spaces.
    fn paint_histogram(&self, painter: &egui::Painter, rect: Rect, histogram: &Bins) {
        let channels: Vec<usize> = match (self.channel, self.curves.space) {
            (0, Space::Oklab) => vec![0],
            (0, _) => vec![0, 1, 2],
            (i, _) => vec![i - 1],
        };
        for &channel in &channels {
            let color = if channels.len() == 1 {
                Color32::from_gray(90)
            } else {
                CHANNEL_COLORS[channel].gamma_multiply(0.5)
            };
            let maximum = histogram[channel].iter().copied().max().unwrap_or(1).max(1) as f32;
            let points = histogram[channel]
                .iter()
                .enumerate()
                .map(|(i, &count)| {
                    pos2(
                        rect.left() + i as f32 / 255.0 * rect.width(),
                        rect.bottom() - (count as f32 / maximum).sqrt() * rect.height(),
                    )
                })
                .collect();
            painter.add(egui::Shape::line(points, Stroke::new(1.0_f32, color)));
        }
    }

    /// Draws the curve and its points.
    fn paint_curve(&self, painter: &egui::Painter, rect: Rect) {
        let curve = self.curve();
        let line = (0..=128)
            .map(|i| {
                let x = i as f32 / 128.0;
                to_screen(rect, [x, curve.eval(x)])
            })
            .collect();
        painter.add(egui::Shape::line(line, Stroke::new(2.0_f32, ACCENT)));
        for (index, &point) in curve.points().iter().enumerate() {
            let center = to_screen(rect, point);
            if self.drag == Some(index) {
                painter.circle_filled(center, 5.0_f32, ACCENT);
            } else {
                painter.circle_stroke(center, 4.5_f32, Stroke::new(1.5_f32, ACCENT));
            }
        }
    }

    /// Recomputes the preview texture when the curves or the image changed.
    fn refresh_preview(&mut self, ctx: &egui::Context, doc: &Document, source: Source) {
        if self
            .base
            .as_ref()
            .is_none_or(|(cached, _)| *cached != source)
        {
            self.base = Some((source, Arc::new(downscale(&doc.pixels.image))));
            self.stale = true;
        }

        if !self.stale {
            return;
        }

        self.stale = false;
        if self.curves.is_identity() {
            self.preview = None;
            return;
        }

        let Some((_, base)) = &self.base else {
            return;
        };
        let mapped = self.curves.compile().apply(base);
        let size = [mapped.width() as usize, mapped.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, mapped.as_raw());
        match &mut self.preview {
            Some(texture) => texture.set(color, egui::TextureOptions::LINEAR),
            None => {
                self.preview =
                    Some(ctx.load_texture("curves-preview", color, egui::TextureOptions::LINEAR));
            }
        }
    }
}

/// A copy of `image` no larger than [`PREVIEW_SIDE`] on its longest side.
fn downscale(image: &RgbaImage) -> RgbaImage {
    let (width, height) = image.dimensions();
    let longest = width.max(height);
    if longest <= PREVIEW_SIDE {
        return image.clone();
    }

    let scale = |side: u32| {
        u32::try_from(u64::from(side) * u64::from(PREVIEW_SIDE) / u64::from(longest))
            .expect("a scaled-down side fits in u32")
            .max(1)
    };

    image::imageops::thumbnail(image, scale(width), scale(height))
}

/// Screen position of a curve point inside the editor.
fn to_screen(rect: Rect, [x, y]: [f32; 2]) -> Pos2 {
    pos2(
        rect.left() + x * rect.width(),
        rect.bottom() - y * rect.height(),
    )
}

/// Curve coordinates of a screen position inside the editor, clamped to the unit square.
fn from_screen(rect: Rect, position: Pos2) -> [f32; 2] {
    [
        ((position.x - rect.left()) / rect.width()).clamp(0.0, 1.0),
        ((rect.bottom() - position.y) / rect.height()).clamp(0.0, 1.0),
    ]
}
