use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Painter, PointerButton, Pos2, Rect, Response,
    Stroke, Ui, Vec2, pos2, vec2,
};

const WIDTH: f32 = 26.0;
const BACKGROUND: Color32 = Color32::from_rgb(27, 31, 37);
const INK: Color32 = Color32::from_rgb(177, 186, 198);
const GUIDE: Color32 = Color32::from_rgb(75, 213, 255);
const X: usize = 0;
const Y: usize = 1;

pub(super) fn canvas(frame: Rect) -> Rect {
    Rect::from_min_max(frame.min + Vec2::splat(WIDTH), frame.max)
}

#[derive(Default)]
pub(super) struct Rulers {
    guides: Vec<Guide>,
    drag: Option<Drag>,
}

struct Guide {
    // The coordinate held constant by the line: X for vertical, Y for horizontal.
    axis: usize,
    pixel: f32,
}

#[derive(Clone, Copy)]
struct Drag {
    axis: usize,
    existing: Option<usize>,
}

impl Rulers {
    pub(super) fn cancel_drag(&mut self) {
        self.drag = None;
    }

    fn hit(&self, p: Pos2, area: Rect, origin: Pos2, zoom: f32) -> Option<Drag> {
        let axis = match (p.x < area.left(), p.y < area.top()) {
            (true, false) => X,
            (false, true) => Y,
            (true, true) => return None,
            (false, false) => {
                let (i, guide) =
                    self.guides.iter().enumerate().rev().find(|(_, g)| {
                        (p[g.axis] - (origin[g.axis] + g.pixel * zoom)).abs() <= 4.0
                    })?;
                return Some(Drag {
                    axis: guide.axis,
                    existing: Some(i),
                });
            }
        };
        Some(Drag {
            axis,
            existing: None,
        })
    }

    // One canvas response owns both guide drags and point-to-point measurements.
    // Choose once at the press origin so crossing a guide cannot steal a measurement.
    pub(super) fn show(
        &mut self,
        ui: &Ui,
        response: &Response,
        image: Rect,
        zoom: f32,
        interactive: bool,
    ) -> bool {
        let frame = response.rect;
        let area = canvas(frame);
        let painter = ui.painter_at(area);
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let primary = PointerButton::Primary;
        let dragging = response.dragged_by(primary);
        let released = response.drag_stopped_by(primary);
        if !interactive || !(dragging || released) {
            self.drag = None;
        } else if response.drag_started_by(primary) {
            self.drag = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|p| self.hit(p, area, image.min, zoom));
        }
        let hover = pointer
            .filter(|_| interactive && response.hovered() && !dragging)
            .and_then(|p| self.hit(p, area, image.min, zoom));
        let active = self.drag.or(hover);
        if let Some(target) = active {
            ui.ctx().set_cursor_icon(if target.axis == X {
                CursorIcon::ResizeHorizontal
            } else {
                CursorIcon::ResizeVertical
            });
        }

        let bars = ui.painter_at(frame);
        bars.rect_filled(
            Rect::from_min_size(frame.min, Vec2::splat(WIDTH)),
            0,
            BACKGROUND,
        );
        bars.text(
            frame.min + Vec2::splat(WIDTH / 2.),
            Align2::CENTER_CENTER,
            "px",
            FontId::monospace(11.),
            super::ACCENT,
        );
        scale(&bars, area, image.min, zoom, X);
        scale(&bars, area, image.min, zoom, Y);

        for (i, g) in self.guides.iter().enumerate() {
            if self.drag.and_then(|d| d.existing) != Some(i) {
                g.paint(
                    &painter,
                    image.min,
                    zoom,
                    hover.is_some_and(|h| h.existing == Some(i)),
                );
            }
        }
        if let Some(drag) = self.drag {
            let axis = drag.axis;
            let position = pointer.filter(|p| area.contains(*p));
            if released {
                self.drag = None;
                if let Some(i) = drag.existing {
                    self.guides.remove(i);
                }
            }
            if let Some(p) = position {
                let pixel = ((p[axis] - image.min[axis]) / zoom).round();
                let guide = Guide { axis, pixel };
                guide.paint(&painter, image.min, zoom, true);
                if released {
                    self.guides.push(guide);
                } else {
                    let name = if axis == X { "X" } else { "Y" };
                    label(&painter, p, format!("{name}  {pixel:.0} px"), GUIDE);
                }
            }
        }
        active.is_some() || pointer.is_some_and(|p| !area.contains(p) && !dragging)
    }
}

impl Guide {
    fn paint(&self, painter: &Painter, origin: Pos2, zoom: f32, highlight: bool) {
        let area = painter.clip_rect();
        let mut line = [area.min, area.max];
        for point in &mut line {
            point[self.axis] = origin[self.axis] + self.pixel * zoom;
        }
        painter.line_segment(line, Stroke::new(2.0_f32, Color32::from_black_alpha(100)));
        painter.line_segment(
            line,
            Stroke::new(1.0_f32, if highlight { Color32::WHITE } else { GUIDE }),
        );
    }
}

// Use whole-pixel subdivisions and keep labels readable at every zoom.
fn tick_spacing(zoom: f32) -> (i32, i32) {
    let mut decade = 1;
    loop {
        for step in [decade, 2 * decade, 5 * decade] {
            if step as f32 * zoom >= 60.0 {
                let divisions = step.min(10);
                return (step / divisions, divisions);
            }
        }
        decade *= 10;
    }
}

fn scale(bars: &Painter, area: Rect, origin: Pos2, zoom: f32, axis: usize) {
    let strip = if axis == X {
        Rect::from_min_max(area.min - vec2(0., WIDTH), area.right_top())
    } else {
        Rect::from_min_max(area.min - vec2(WIDTH, 0.), area.left_bottom())
    };
    let painter = bars.with_clip_rect(strip);
    painter.rect_filled(strip, 0, BACKGROUND);
    let (step, divisions) = tick_spacing(zoom);
    let spacing = step as f32 * zoom;
    let first = ((area.min[axis] - origin[axis]) / spacing).ceil() as i32;
    let last = ((area.max[axis] - origin[axis]) / spacing).floor() as i32;
    for n in first..=last {
        let major = n % divisions == 0;
        let length = if major {
            10.
        } else if n % 5 == 0 {
            7.
        } else {
            4.
        };
        let pos = origin[axis] + n as f32 * spacing;
        let mut tip = area.min;
        tip[axis] = pos;
        let mut end = tip;
        end[1 - axis] -= length;
        painter.line_segment(
            [tip, end],
            Stroke::new(1.0_f32, if major { INK } else { super::MUTED }),
        );
        if major {
            let pixel = i64::from(n) * i64::from(step);
            let text = painter.layout_no_wrap(pixel.to_string(), FontId::monospace(11.), INK);
            let (at, angle) = if axis == X {
                (pos2(pos + 3., strip.top() + 1.), 0.)
            } else {
                (
                    pos2(strip.left() + 1., pos - 3.),
                    -std::f32::consts::FRAC_PI_2,
                )
            };
            painter.add(egui::epaint::TextShape::new(at, text, INK).with_angle(angle));
        }
    }
}

pub(super) fn label(painter: &Painter, p: Pos2, text: String, color: Color32) {
    let text = painter.layout_no_wrap(text, FontId::monospace(13.), color);
    let size = text.size() + vec2(12., 8.);
    let bounds = painter.clip_rect().shrink(4.);
    let at = (p + vec2(10., -size.y - 10.))
        .min(bounds.max - size)
        .max(bounds.min);
    let rect = Rect::from_min_size(at, size);
    painter.rect_filled(rect, 4., Color32::from_black_alpha(215));
    painter.galley(rect.min + vec2(6., 4.), text, color);
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;
    use crate::{app::Voir, shortcuts::Action};
    use egui::{Event, Modifiers};
    use voir::{document::Document, imaging::Pixels};

    #[test]
    fn guides_and_measurements_share_the_canvas_in_image_coordinates() {
        let ctx = egui::Context::default();
        let mut app = Voir::new(
            &eframe::CreationContext::_new_kittest(ctx.clone()),
            None,
            crate::config::Store::open(None).0,
            crate::config::Loaded::Missing,
        );
        let pixels = Pixels::new(image::RgbaImage::new(200, 200));
        app.doc = Some(Document::new(
            "test.png".into(),
            pixels.into(),
            Default::default(),
        ));
        app.action(Action::Ruler, &ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let frame = |app: &mut Voir, events| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                app.inspector(ui);
                assert_eq!(ui.available_width(), screen.width());
                app.canvas(ui);
            });
        };
        let drag = |app: &mut Voir, start, end| {
            let button = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(app, vec![Event::PointerMoved(start), button(start, true)]);
            frame(app, vec![Event::PointerMoved(end)]);
            frame(app, vec![button(end, false)]);
        };
        frame(&mut app, vec![]);
        let center = canvas(screen).center();
        drag(&mut app, pos2(center.x, 10.), center);
        drag(&mut app, pos2(10., center.y), center);
        assert!(app.start.is_none());
        assert_eq!(app.rulers.guides.len(), 2);
        assert_eq!(app.rulers.guides[0].axis, Y);
        assert_eq!(app.rulers.guides[1].axis, X);
        assert_eq!(app.rulers.guides[1].pixel, 100.);

        drag(
            &mut app,
            center - Vec2::splat(30.),
            center + Vec2::splat(30.),
        );
        assert_eq!(app.start, Some(pos2(70., 70.)));
        assert_eq!(app.end, Some(pos2(130., 130.)));

        app.fit = false;
        app.zoom = 2.;
        app.pan = vec2(35., 10.);
        let shifted = center + app.pan;
        drag(&mut app, shifted, shifted + vec2(60., 0.));
        assert_eq!(app.rulers.guides[1].pixel, 130.);
        drag(&mut app, shifted, pos2(shifted.x, 10.));
        assert_eq!(app.rulers.guides.len(), 1);
        assert_eq!(app.rulers.guides[0].axis, X);
        assert_eq!(app.end, Some(pos2(130., 130.)));
        assert!(!app.doc.unwrap().dirty());
    }
}
