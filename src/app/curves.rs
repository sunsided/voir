//! The Curves page of the inspector panel: edits a [`Curves`] set over the image's histogram,
//! previews it on the canvas, and hands back a compiled [`Mapping`] to apply as one edit.
//!
//! The preview maps a downscaled copy of the image on the UI thread whenever the curves change.
//! It is drawn over the tiles, so dragging never invalidates the tile cache.

use super::{
    ACCENT,
    inspector::{LINE, SUB, section, tab},
};
use eframe::egui::{
    self, Align, Color32, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2,
};
use image::RgbaImage;
use std::sync::Arc;
use voir::{
    curves::{self, Curve, Curves, Mapping, Space},
    document::Document,
};

/// Longest side of the preview copy, in pixels.
const PREVIEW_SIDE: u32 = 1600;
/// Largest side of the square curve editor, in points; it shrinks with the panel.
const EDITOR_SIDE: f32 = 360.0;
/// How close, in points, the pointer must be to grab a point.
const GRAB_RADIUS: f32 = 10.0;
/// How far, in points, a point must be dragged out of the graph to be removed.
const REMOVE_DISTANCE: f32 = 24.0;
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

/// State of the open Curves page.
pub(super) struct Dialog {
    /// The curves being edited.
    curves: Curves,
    /// The curve on screen: 0 is the master curve, 1 to 3 the space's channels.
    channel: usize,
    /// Index of the point being dragged, if any.
    drag: Option<usize>,
    /// Index of the point last clicked or dragged, whose levels the readout shows.
    selected: Option<usize>,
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
            selected: None,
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

    /// Lays out the page for `doc`, opened under `id`, in the inspector panel. `editable`
    /// enables Apply, which returns the compiled curves to record as an edit.
    pub(super) fn ui(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        id: u64,
        editable: bool,
    ) -> Option<Arc<Mapping>> {
        let source = (id, doc.revision);
        self.controls(ui);
        let histogram = self.histogram(doc, source);
        self.stale |= self.editor(ui, &histogram);
        self.readout(ui);
        let applied = self.buttons(ui, editable, &histogram);
        self.refresh_preview(ui.ctx(), doc, source);

        applied
    }

    /// The color space and channel tabs.
    fn controls(&mut self, ui: &mut Ui) {
        section(ui, "COLOR SPACE");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            for space in Space::ALL {
                if tab(ui, space.label(), self.curves.space == space).clicked()
                    && self.curves.space != space
                {
                    self.curves.space = space;
                    self.stale = true;
                }
            }
        });
        section(ui, "CHANNEL");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            let space = self.curves.space;
            let names = std::iter::once(space.master_label()).chain(space.channels());
            for (index, name) in names.enumerate() {
                if tab(ui, name, self.channel == index).clicked() {
                    self.channel = index;
                    self.drag = None;
                    self.selected = None;
                }
            }
        });
        ui.add_space(6.);
    }

    /// The input and output level of the selected point, on a 0 to 255 scale.
    fn readout(&self, ui: &mut Ui) {
        let text = match self.selected.and_then(|i| self.curve().points().get(i)) {
            Some([x, y]) => format!("Input {:.0}    Output {:.0}", x * 255.0, y * 255.0),
            None => " ".to_owned(),
        };
        ui.label(RichText::new(text).monospace().size(12.).color(SUB));
    }

    /// Auto, Reset and Apply. Returns the compiled curves when Apply was clicked.
    fn buttons(&mut self, ui: &mut Ui, editable: bool, histogram: &Bins) -> Option<Arc<Mapping>> {
        let mut applied = None;
        ui.add_space(6.);
        ui.horizontal(|ui| {
            let quiet = |text| {
                egui::Button::new(RichText::new(text).size(12.).color(SUB))
                    .frame_when_inactive(false)
            };
            if ui
                .add(quiet("Auto"))
                .on_hover_text("Stretch the tonal range, clipping the darkest and brightest 0.1 %")
                .clicked()
            {
                self.curves = Curves::auto(self.curves.space, histogram);
                self.channel = 0;
                self.drag = None;
                self.selected = None;
                self.stale = true;
            }

            if ui.add(quiet("Reset curve")).clicked() {
                *self.curve_mut() = Curve::default();
                self.selected = None;
                self.stale = true;
            }

            if ui.add(quiet("Reset all")).clicked() {
                self.reset();
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let apply = egui::Button::new(RichText::new("Apply").strong().color(ACCENT))
                    .fill(Color32::from_rgb(50, 62, 43))
                    .min_size(vec2(84., 30.));
                if ui
                    .add_enabled(editable && !self.curves.is_identity(), apply)
                    .on_hover_text("Apply the curves to the image as one undo step")
                    .clicked()
                {
                    applied = Some(Arc::new(self.curves.compile()));
                    self.reset();
                }
            });
        });
        ui.label(
            RichText::new(
                "Click or drag to add and move points. Drag an end point sideways to set the \
                 black or white level. Drag a point out of the graph, or double-click it, to \
                 remove it.",
            )
            .size(12.)
            .color(SUB),
        );

        applied
    }

    /// Returns every curve to identity, keeping the color space.
    fn reset(&mut self) {
        self.curves = Curves {
            space: self.curves.space,
            ..Curves::default()
        };
        self.drag = None;
        self.selected = None;
        self.stale = true;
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
        let side = ui.available_width().min(EDITOR_SIDE);
        let (outer, response) = ui.allocate_exact_size(vec2(side, side), Sense::click_and_drag());
        ui.painter()
            .rect_filled(outer, 6, Color32::from_rgb(15, 17, 20));
        let rect = outer.shrink(8.);
        let changed = self.edit_points(&response, rect);
        let painter = ui.painter_at(outer);
        for n in 1..4 {
            let offset = n as f32 * rect.width() / 4.0;
            let stroke = Stroke::new(1.0_f32, LINE);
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
    ///
    /// A click or drag on empty space adds a point; dragging moves the point under the pointer;
    /// a double-click, or dragging an inner point [`REMOVE_DISTANCE`] out of the graph, removes it.
    fn edit_points(&mut self, response: &egui::Response, rect: Rect) -> bool {
        if response.drag_stopped() {
            self.drag = None;
        }

        let Some(pointer) = response.interact_pointer_pos() else {
            return false;
        };
        let value = from_screen(rect, pointer);
        let nearest = self.nearest_point(rect, pointer);
        if response.double_clicked() {
            return nearest.is_some_and(|index| self.remove(index));
        }

        if response.drag_started() {
            // egui reports a drag only once the pointer has moved, so grab what lay under the
            // press, not under the pointer now.
            let origin = response
                .ctx
                .input(|i| i.pointer.press_origin())
                .unwrap_or(pointer);
            let nearest = self.nearest_point(rect, origin);
            let value = from_screen(rect, origin);
            self.drag = nearest.or_else(|| self.curve_mut().insert(value));
            self.selected = self.drag;
            return self.drag.is_some() && nearest.is_none();
        }

        if response.clicked() {
            self.selected = nearest.or_else(|| self.curve_mut().insert(value));
            return nearest.is_none() && self.selected.is_some();
        }

        match self.drag.filter(|_| response.dragged()) {
            Some(index)
                if !rect.expand(REMOVE_DISTANCE).contains(pointer) && self.remove(index) =>
            {
                self.drag = None;
                true
            }
            Some(index) => {
                self.curve_mut().move_point(index, value);
                true
            }
            None => false,
        }
    }

    /// Removes inner point `index` and clears the selection; end points stay. Returns whether a
    /// point was removed.
    fn remove(&mut self, index: usize) -> bool {
        let count = self.curve().points().len();
        if index == 0 || index + 1 == count {
            return false;
        }

        self.curve_mut().remove(index);
        self.selected = None;

        true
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
        let channels: Vec<usize> = match (self.channel, self.curves.space.master_channel()) {
            (0, Some(master)) => vec![master],
            (0, None) => vec![0, 1, 2],
            (i, _) => vec![i - 1],
        };
        for &channel in &channels {
            let color = if channels.len() == 1 {
                Color32::from_gray(120)
            } else {
                CHANNEL_COLORS[channel]
            };
            let heights = smoothed(&histogram[channel]);
            let maximum = heights.iter().copied().fold(1.0, f32::max);
            let points: Vec<Pos2> = heights
                .iter()
                .enumerate()
                .map(|(i, &height)| {
                    pos2(
                        rect.left() + i as f32 / 255.0 * rect.width(),
                        rect.bottom() - (height / maximum).sqrt() * rect.height(),
                    )
                })
                .collect();
            let fill = Stroke::new(rect.width() / 255.0 + 0.5, color.gamma_multiply(0.12));
            for point in &points {
                painter.vline(point.x, point.y..=rect.bottom(), fill);
            }

            let line = Stroke::new(1.0_f32, color.gamma_multiply(0.6));
            painter.add(egui::Shape::line(points, line));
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
            if self.selected == Some(index) {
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

/// Histogram bins smoothed with a [1, 2, 1] kernel, so 8-bit quantization of smooth gradients
/// does not draw as a comb of alternating bin heights.
fn smoothed(bins: &[u32; 256]) -> [f32; 256] {
    std::array::from_fn(|i| {
        let at = |j: usize| bins[j.min(255)] as f32;
        (at(i.saturating_sub(1)) + 2.0 * at(i) + at(i + 1)) / 4.0
    })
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
