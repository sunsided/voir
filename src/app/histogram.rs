//! The histogram overlay: a translucent card in the canvas's bottom-left corner.
//!
//! It shows red, green and blue for the composite view, and the viewed channel's values when a
//! single channel is in view, so the chart always describes what is on screen.
use super::inspector::{LINE, SUB};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Ui, vec2};
use voir::{document::Document, tiles::Channel};

/// Size of the chart card, frame included.
const SIZE: egui::Vec2 = vec2(280., 112.);
/// Distance between the card and the canvas edges.
const INSET: f32 = 16.;
/// Series colors for red, green and blue.
const RGB: [Color32; 3] = [
    Color32::from_rgb(255, 111, 130),
    Color32::from_rgb(140, 214, 120),
    Color32::from_rgb(110, 170, 255),
];

/// The last single-channel histogram computed, so it is not recounted every frame.
#[derive(Default)]
pub(super) struct Cache {
    /// Document id and revision plus channel the bins were counted for.
    key: Option<(u64, u64, Channel)>,
    /// Counts per value, 0 to 255.
    bins: Option<Box<[u32; 256]>>,
}

impl Cache {
    /// Bins of `channel` over the document, counting them again only when something changed.
    fn bins(&mut self, id: u64, doc: &Document, channel: Channel) -> Option<&[u32; 256]> {
        let key = (id, doc.revision, channel);
        if self.key != Some(key) {
            self.bins = channel.histogram(&doc.pixels.image);
            self.key = Some(key);
        }

        self.bins.as_deref()
    }
}

/// Paints the overlay into the bottom-left corner of `area`.
///
/// Nothing is drawn when the canvas is too small to keep the card clear of the image controls.
pub(super) fn overlay(
    ui: &Ui,
    area: Rect,
    cache: &mut Cache,
    id: u64,
    doc: &Document,
    channel: Channel,
) {
    if area.width() < SIZE.x * 2. || area.height() < SIZE.y * 2. {
        return;
    }

    let card = Rect::from_min_size(
        Pos2::new(area.left() + INSET, area.bottom() - INSET - SIZE.y),
        SIZE,
    );
    let painter = ui.painter_at(area);
    painter.rect_filled(card, 6, Color32::from_black_alpha(200));
    let legend = Rect::from_min_max(Pos2::new(card.left(), card.bottom() - 20.), card.max);
    let chart = Rect::from_min_max(card.min, Pos2::new(card.right(), legend.top())).shrink(8.);
    for n in 1..4 {
        painter.vline(
            chart.left() + n as f32 * chart.width() / 4.,
            chart.y_range(),
            Stroke::new(1.0_f32, LINE),
        );
    }

    match cache.bins(id, doc, channel) {
        Some(bins) => {
            let color = series_color(channel);
            plot(&painter, chart, (*bins).map(u64::from).as_slice(), color);
            label(&painter, legend, &[(channel.label(), color)]);
        }
        None => {
            let bins = &doc.pixels.histogram;
            let maximum = bins.iter().flatten().copied().max().unwrap_or(1);
            for (channel, color) in bins.iter().zip(RGB) {
                plot_scaled(&painter, chart, channel, maximum, color);
            }
            label(
                &painter,
                legend,
                &[("Red", RGB[0]), ("Green", RGB[1]), ("Blue", RGB[2])],
            );
        }
    }
}

/// The line color for a single channel's series.
fn series_color(channel: Channel) -> Color32 {
    match channel {
        Channel::Red => RGB[0],
        Channel::Green => RGB[1],
        Channel::Blue => RGB[2],
        _ => Color32::from_gray(225),
    }
}

/// Draws one series scaled to its own peak.
fn plot(painter: &egui::Painter, chart: Rect, bins: &[u64], color: Color32) {
    let maximum = bins.iter().copied().max().unwrap_or(1);
    plot_scaled(painter, chart, bins, maximum, color);
}

/// Draws one series as a line, with `maximum` at the top of the chart.
fn plot_scaled(painter: &egui::Painter, chart: Rect, bins: &[u64], maximum: u64, color: Color32) {
    let maximum = maximum.max(1) as f32;
    let last = (bins.len() - 1) as f32;
    let points = bins
        .iter()
        .enumerate()
        .map(|(i, &count)| {
            Pos2::new(
                chart.left() + i as f32 / last * chart.width(),
                chart.bottom() - count as f32 / maximum * chart.height(),
            )
        })
        .collect();
    painter.add(egui::Shape::line(points, Stroke::new(1.25_f32, color)));
}

/// Writes the value range and the series names along the card's bottom edge.
fn label(painter: &egui::Painter, legend: Rect, series: &[(&str, Color32)]) {
    let small = egui::FontId::proportional(11.);
    let mono = egui::FontId::monospace(11.);
    let y = legend.center().y;
    painter.text(
        Pos2::new(legend.left() + 8., y),
        egui::Align2::LEFT_CENTER,
        "0",
        mono.clone(),
        SUB,
    );
    painter.text(
        Pos2::new(legend.right() - 8., y),
        egui::Align2::RIGHT_CENTER,
        "255",
        mono,
        SUB,
    );
    let mut x = legend.left() + 30.;
    for (name, color) in series {
        let rect = painter.text(
            Pos2::new(x, y),
            egui::Align2::LEFT_CENTER,
            *name,
            small.clone(),
            *color,
        );
        x = rect.right() + 8.;
    }
}
