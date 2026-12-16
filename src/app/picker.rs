use super::{ACCENT, MUTED};
use eframe::egui::{
    self, Color32, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, vec2,
};
use image::RgbaImage;
use palette::{FromColor, Hsl, Oklab, Srgb, color_difference::EuclideanDistance};
use std::sync::LazyLock;

type Rgba = [u8; 4];

#[derive(Default, PartialEq, Clone, Copy)]
enum Format {
    #[default]
    Hex,
    Rgb,
    Hsl,
}

impl Format {
    fn text(self, [r, g, b, a]: Rgba) -> String {
        match self {
            Self::Hex => format!("#{r:02X}{g:02X}{b:02X}{a:02X}"),
            Self::Rgb => format!("rgb({r}, {g}, {b})"),
            Self::Hsl => {
                let hsl = Hsl::from_color(Srgb::new(r, g, b).into_format::<f32>());
                format!(
                    "hsl({:.0}, {:.0}%, {:.0}%)",
                    hsl.hue.into_positive_degrees(),
                    hsl.saturation * 100.,
                    hsl.lightness * 100.
                )
            }
        }
    }
}

fn name([r, g, b, a]: Rgba) -> &'static str {
    if a == 0 {
        return "transparent";
    }
    // Compare in perceptual space. Opacity is displayed separately.
    static COLORS: LazyLock<Vec<(&str, Oklab)>> = LazyLock::new(|| {
        palette::named::entries()
            .map(|(name, rgb)| (name, Oklab::from_color(rgb.into_format::<f32>())))
            .collect()
    });
    let target = Oklab::from_color(Srgb::new(r, g, b).into_format::<f32>());
    // Keep visibly tinted colors out of the gray family, even when a gray
    // happens to match their lightness better than a named shade.
    let chromatic = |lab: Oklab| lab.a.hypot(lab.b) > 0.04;
    let tinted = chromatic(target);
    COLORS
        .iter()
        .filter(|(_, lab)| !tinted || chromatic(*lab))
        .map(|(name, lab)| (*name, target.distance_squared(*lab)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
        .0
}

fn color([r, g, b, a]: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

#[derive(Default)]
pub(super) struct Picker {
    pub(super) saved: Vec<Rgba>,
    format: Format,
    sample: Option<(u32, u32, Rgba)>,
    anchor: Option<(Rect, Pos2)>,
}

impl Picker {
    pub(super) fn new(storage: Option<&dyn eframe::Storage>) -> Self {
        Self {
            saved: storage
                .and_then(|s| eframe::get_value(s, "saved_colors"))
                .unwrap_or_default(),
            ..Default::default()
        }
    }

    pub(super) fn reset_sample(&mut self) {
        self.sample = None;
        self.anchor = None;
    }

    pub(super) fn canvas(
        &mut self,
        ui: &Ui,
        response: &Response,
        image: &RgbaImage,
        rect: Rect,
        active: bool,
    ) -> bool {
        let (pointer, shift) = ui.input(|i| (i.pointer.hover_pos(), i.modifiers.shift));
        if !shift || self.anchor.is_some_and(|(previous, _)| previous != rect) {
            self.anchor = None;
        }
        let Some(pointer) = pointer.filter(|p| {
            active && response.hovered() && (rect.contains(*p) || self.anchor.is_some())
        }) else {
            self.anchor = None;
            return false;
        };
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        let zoom = rect.width() / image.width() as f32;
        // Anchor at the source pixel under the pointer when Shift goes down.
        // Moving one grid cell now advances exactly one full-resolution pixel.
        let pixel = if shift {
            let (_, origin) = *self.anchor.get_or_insert((rect, pointer));
            ((origin - rect.min) / zoom).floor() + ((pointer - origin) / CELL).round()
        } else {
            (pointer - rect.min) / zoom
        };
        let x = (pixel.x as u32).min(image.width() - 1);
        let y = (pixel.y as u32).min(image.height() - 1);
        let rgba = image.get_pixel(x, y).0;
        if self.sample != Some((x, y, rgba)) {
            self.sample = Some((x, y, rgba));
            ui.ctx().request_repaint();
        }
        if shift {
            let target = rect.min + (vec2(x as f32, y as f32) + Vec2::splat(0.5)) * zoom;
            loupe(ui.painter(), image, pointer, target, x, y);
        }
        if response.clicked() {
            self.saved.retain(|c| *c != rgba);
            self.saved.insert(0, rgba);
            ui.ctx().copy_text(self.format.text(rgba));
            ui.ctx().request_repaint();
            return true;
        }
        false
    }

    pub(super) fn controls(&mut self, ui: &mut Ui) {
        ui.heading("Color picker");
        ui.label("Click to save and copy. Hold Shift to pick a single pixel.");
        ui.horizontal(|ui| {
            for (format, label) in [
                (Format::Hex, "HEX"),
                (Format::Rgb, "RGB"),
                (Format::Hsl, "HSL"),
            ] {
                ui.selectable_value(&mut self.format, format, label);
            }
        });
        if let Some((x, y, rgba)) = self.sample {
            egui::color_picker::show_color(ui, color(rgba), vec2(ui.available_width(), 48.));
            ui.horizontal_wrapped(|ui| {
                ui.monospace(self.format.text(rgba));
                ui.label(egui::RichText::new(format!("≈ {}", name(rgba))).color(ACCENT))
                    .on_hover_text("Nearest CSS color");
            });
            ui.weak(format!("x {x}   y {y}   alpha {}", rgba[3]));
        }
        if !self.saved.is_empty() {
            ui.add_space(6.);
            ui.strong("Saved colors");
            self.saved.retain(|&rgba| {
                ui.horizontal(|ui| {
                    let swatch = egui::color_picker::show_color(ui, color(rgba), vec2(40., 40.))
                        .interact(Sense::click());
                    let value = self.format.text(rgba);
                    let label = egui::Button::new(format!("{}\n{value}", name(rgba)))
                        .frame_when_inactive(false);
                    let button = ui.add_sized([ui.available_width() - 42., 40.], label);
                    if (button | swatch)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Copy color")
                        .clicked()
                    {
                        ui.ctx().copy_text(value);
                    }
                    !ui.small_button("×").on_hover_text("Remove color").clicked()
                })
                .inner
            });
        }
        ui.separator();
    }
}

const CELL: f32 = 12.;
fn loupe(painter: &egui::Painter, image: &RgbaImage, pointer: Pos2, target: Pos2, x: u32, y: u32) {
    const RADIUS: i32 = 5;
    let side = (2 * RADIUS + 1) as f32 * CELL;
    let area = painter.clip_rect().shrink(8.);
    let size = vec2(side, side + 24.);
    let mut origin = pointer + Vec2::splat(20.);
    if origin.x + size.x > area.right() {
        origin.x = pointer.x - size.x - 20.;
    }
    origin = origin.min(area.max - size).max(area.min);
    let frame = Rect::from_min_size(origin, size);
    painter.circle_stroke(target, 5., Stroke::new(3_f32, Color32::BLACK));
    painter.circle_stroke(target, 5., Stroke::new(1_f32, Color32::WHITE));
    painter.rect_filled(frame.expand(5.), 6, Color32::from_rgb(19, 22, 26));
    let center = Rect::from_center_size(origin + Vec2::splat(side / 2.), Vec2::splat(CELL));
    for dy in -RADIUS..=RADIUS {
        for dx in -RADIUS..=RADIUS {
            let Some(pixel) =
                image.get_pixel_checked(x.wrapping_add_signed(dx), y.wrapping_add_signed(dy))
            else {
                continue;
            };
            let cell = center
                .translate(vec2(dx as f32, dy as f32) * CELL)
                .shrink(0.5);
            if pixel[3] < 255 {
                painter.rect_filled(
                    cell,
                    0,
                    Color32::from_gray(if (dx + dy) % 2 == 0 { 95 } else { 135 }),
                );
            }
            painter.rect_filled(cell, 0, color(pixel.0));
        }
    }
    painter.rect_stroke(
        center.expand(1.),
        0,
        Stroke::new(3_f32, Color32::BLACK),
        StrokeKind::Middle,
    );
    painter.rect_stroke(
        center,
        0,
        Stroke::new(1.5_f32, Color32::WHITE),
        StrokeKind::Middle,
    );
    painter.text(
        frame.center_bottom() - vec2(0., 11.),
        egui::Align2::CENTER_CENTER,
        format!("{x}, {y}"),
        egui::FontId::monospace(12.),
        MUTED,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, pos2};

    #[test]
    fn css_names_are_approximate_and_formatting_preserves_the_sample() {
        let red = [255, 0, 0, 128];
        assert_eq!(name([252, 1, 1, 255]), "red");
        assert_ne!(name([119, 97, 144, 255]), "dimgray");
        assert_eq!(name([0, 40, 120, 0]), "transparent");
        assert_eq!(Format::Hex.text(red), "#FF000080");
        assert_eq!(Format::Rgb.text(red), "rgb(255, 0, 0)");
        assert_eq!(Format::Hsl.text(red), "hsl(0, 100%, 50%)");
    }

    #[test]
    fn shift_selects_adjacent_source_pixels_even_at_ten_percent_zoom() {
        let ctx = egui::Context::default();
        let image = RgbaImage::from_fn(200, 100, |x, y| image::Rgba([x as u8, y as u8, 7, 128]));
        let rect = Rect::from_min_size(pos2(100., 100.), vec2(20., 10.));
        let mut picker = Picker::default();
        let frame = |picker: &mut Picker, modifiers, events| {
            let input = egui::RawInput {
                modifiers,
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                let response = ui.allocate_rect(ui.max_rect(), Sense::click_and_drag());
                picker.canvas(ui, &response, &image, rect, true);
            });
        };
        let start = rect.center();
        frame(&mut picker, Modifiers::NONE, vec![]);
        frame(
            &mut picker,
            Modifiers::SHIFT,
            vec![Event::PointerMoved(start)],
        );
        assert_eq!(picker.sample.unwrap().0, 100);
        assert!(picker.saved.is_empty());
        let click = |picker: &mut Picker, pos| {
            for pressed in [true, false] {
                frame(
                    picker,
                    Modifiers::SHIFT,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            pressed,
                            button: PointerButton::Primary,
                            modifiers: Modifiers::SHIFT,
                        },
                    ],
                );
            }
        };
        click(&mut picker, start);
        click(&mut picker, start + vec2(CELL, 0.));
        click(&mut picker, start);
        picker.reset_sample();
        assert_eq!(picker.saved, [[100, 50, 7, 128], [101, 50, 7, 128]]);
        frame(
            &mut picker,
            Modifiers::NONE,
            vec![Event::PointerMoved(start + vec2(2., 0.))],
        );
        assert_eq!(picker.sample.unwrap().0, 120);
    }
}
