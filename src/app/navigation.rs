use super::ACCENT;
use eframe::egui::{self, Color32, Rect, Sense, Stroke, Ui, Vec2, emath::RectTransform, vec2};

/// Space kept free around an image fitted to the canvas, unless the view is seamless.
pub(super) const FIT_MARGIN: Vec2 = vec2(64., 80.);

/// The zoom that fits an image of `size` into `area` with `margin` left free around it.
pub(super) fn fit(area: Rect, size: Vec2, margin: Vec2) -> f32 {
    ((area.width() - margin.x) / size.x)
        .min((area.height() - margin.y) / size.y)
        .max(0.001)
}

// Read modifiers from each wheel event. egui's smoothed zoom_delta also
// includes Ctrl+wheel, even in frames after Ctrl has been released.
pub(super) fn motion(input: &egui::InputState, area: Rect) -> (f32, Vec2) {
    let mut zoom = 1.;
    let mut pan = Vec2::ZERO;
    for event in &input.events {
        match event {
            egui::Event::MouseWheel {
                delta,
                unit,
                modifiers,
                ..
            } => {
                let step = match unit {
                    egui::MouseWheelUnit::Point => 1.,
                    egui::MouseWheelUnit::Line => 40.,
                    egui::MouseWheelUnit::Page if modifiers.shift => area.width(),
                    egui::MouseWheelUnit::Page => area.height(),
                };
                if modifiers.shift {
                    pan.x += (delta.x + delta.y) * step;
                } else if modifiers.ctrl || modifiers.command {
                    pan.y += (delta.x + delta.y) * step;
                } else {
                    pan.x += delta.x * step;
                    zoom *= (delta.y * step * 0.004).exp();
                }
            }
            egui::Event::Zoom(factor) => zoom *= factor,
            _ => {}
        }
    }
    (
        input.multi_touch().map_or(zoom, |touch| touch.zoom_delta),
        pan,
    )
}

pub(super) fn minimap(
    ui: &mut Ui,
    area: Rect,
    image: Rect,
    texture: egui::TextureId,
) -> Option<Vec2> {
    // The tolerance keeps an image fitted edge to edge from counting as overflowing by rounding.
    if area.expand(1.).contains_rect(image) || area.size().min_elem() < 100. {
        return None;
    }
    let limit = (area.size() * 0.25).min(vec2(180., 120.));
    let size = image.size() * (limit / image.size()).min_elem();
    let map = Rect::from_min_size(area.max - Vec2::splat(16.) - size, size);
    let response = ui
        .interact(map, ui.id().with("minimap"), Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter_at(area);
    painter.rect_filled(map.expand(5.), 5, Color32::from_black_alpha(200));
    painter.image(
        texture,
        map,
        Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(1.)),
        Color32::WHITE,
    );
    let visible = image.intersect(area);
    if visible.is_positive() {
        let view = RectTransform::from_to(image, map).transform_rect(visible);
        let (top, lower) = map.split_top_bottom_at_y(view.top());
        let (middle, bottom) = lower.split_top_bottom_at_y(view.bottom());
        let (left, _) = middle.split_left_right_at_x(view.left());
        let (_, right) = middle.split_left_right_at_x(view.right());
        for rect in [top, bottom, left, right] {
            painter.rect_filled(rect, 0, Color32::from_black_alpha(120));
        }
        painter.rect_stroke(
            view,
            0,
            Stroke::new(1.5_f32, ACCENT),
            egui::StrokeKind::Outside,
        );
    }
    if response.clicked() || response.dragged_by(egui::PointerButton::Primary) {
        let target = RectTransform::from_to(map, image)
            .transform_pos_clamped(response.interact_pointer_pos()?);
        return Some(image.center() - target);
    }
    None
}
