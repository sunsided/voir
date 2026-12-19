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

/// Points per image pixel from which [`pixel_grid`] draws every tenth pixel boundary.
pub(super) const TENS_FROM: f32 = 4.0;

/// Points per image pixel from which [`pixel_grid`] also draws every pixel boundary.
pub(super) const ONES_FROM: f32 = 8.0;

/// Every tenth line while only those are drawn.
const TENS: Color32 = Color32::from_rgba_premultiplied(48, 48, 48, 72);

/// Every tenth line once every pixel has a line, so the tens still stand out.
const TENS_BOLD: Color32 = Color32::from_rgba_premultiplied(72, 72, 72, 120);

/// The line between single pixels.
const ONES: Color32 = Color32::from_rgba_premultiplied(26, 26, 26, 44);

/// The zoom actually shown for the requested `zoom`, in points per image pixel.
///
/// Magnified, an image pixel covers a whole number of physical pixels (`ppp` per point), so every
/// pixel is drawn as an equal square; reduced views keep any zoom.
pub(super) fn snap(zoom: f32, ppp: f32) -> f32 {
    let physical = zoom * ppp;
    if physical <= 1.0 {
        return zoom;
    }

    physical.round().max(1.0) / ppp
}

/// Where an image of `size` pixels centered at `center` lands at `zoom`, its corner moved onto
/// the physical pixel grid so pixel edges fall on screen pixel edges.
pub(super) fn image_rect(center: egui::Pos2, size: Vec2, zoom: f32, ppp: f32) -> Rect {
    let corner = center - size * zoom / 2.0;
    let corner = egui::pos2(
        (corner.x * ppp).round() / ppp,
        (corner.y * ppp).round() / ppp,
    );

    Rect::from_min_size(corner, size * zoom)
}

/// Which lines [`pixel_grid`] draws at `zoom` points per image pixel: none, every tenth, or every
/// tenth stronger plus every single one.
fn grid_lines(zoom: f32, index: i64) -> Option<Color32> {
    let tenth = index % 10 == 0;
    match (zoom >= ONES_FROM, zoom >= TENS_FROM, tenth) {
        (true, _, true) => Some(TENS_BOLD),
        (true, _, false) => Some(ONES),
        (false, true, true) => Some(TENS),
        _ => None,
    }
}

/// Fills `visible` with the restrained checkerboard drawn behind transparent pixels.
pub(super) fn checkerboard(painter: &egui::Painter, visible: Rect) {
    painter.rect_filled(visible, 0, Color32::from_gray(37));
    let cell = 16.0;
    for y in 0..(visible.height() / cell).ceil() as i32 {
        for x in 0..(visible.width() / cell).ceil() as i32 {
            if (x + y) % 2 == 0 {
                painter.rect_filled(
                    Rect::from_min_size(
                        visible.min + Vec2::new(x as f32 * cell, y as f32 * cell),
                        Vec2::splat(cell),
                    )
                    .intersect(visible),
                    0,
                    Color32::from_gray(43),
                );
            }
        }
    }
}

/// Draws one-physical-pixel lines on the pixel boundaries of `image` that lie within `clip`, at
/// `zoom` points per image pixel. Nothing is drawn below [`TENS_FROM`].
pub(super) fn pixel_grid(painter: &egui::Painter, image: Rect, clip: Rect, zoom: f32, ppp: f32) {
    let visible = image.intersect(clip);
    if zoom < TENS_FROM || !visible.is_positive() {
        return;
    }

    let width = 1.0 / ppp;
    let first = |from: f32, to: f32| ((to - from) / zoom).floor() as i64;
    let last = |from: f32, to: f32| ((to - from) / zoom).ceil() as i64;
    for i in first(image.min.x, visible.min.x)..=last(image.min.x, visible.max.x) {
        let x = image.min.x + i as f32 * zoom;
        if let Some(color) = grid_lines(zoom, i)
            && x > visible.min.x
            && x < visible.max.x
        {
            let line = Rect::from_x_y_ranges(x..=x + width, visible.y_range());
            painter.rect_filled(line, 0, color);
        }
    }
    for i in first(image.min.y, visible.min.y)..=last(image.min.y, visible.max.y) {
        let y = image.min.y + i as f32 * zoom;
        if let Some(color) = grid_lines(zoom, i)
            && y > visible.min.y
            && y < visible.max.y
        {
            let line = Rect::from_x_y_ranges(visible.x_range(), y..=y + width);
            painter.rect_filled(line, 0, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnified_zoom_snaps_to_whole_physical_pixels() {
        assert_eq!(snap(0.37, 1.0), 0.37);
        assert_eq!(snap(1.0, 1.0), 1.0);
        assert_eq!(snap(1.4, 1.0), 1.0);
        assert_eq!(snap(2.6, 1.0), 3.0);
        // At 2 physical pixels per point, half steps are whole physical pixels.
        assert_eq!(snap(1.3, 2.0), 1.5);
        assert_eq!(snap(0.4, 2.0), 0.4);
    }

    #[test]
    fn image_corner_lands_on_a_physical_pixel() {
        let rect = image_rect(egui::pos2(100.3, 50.7), Vec2::new(5.0, 3.0), 3.0, 1.25);
        assert_eq!(rect.size(), Vec2::new(15.0, 9.0));
        for v in [rect.min.x, rect.min.y] {
            assert!(((v * 1.25).round() - v * 1.25).abs() < 1e-4, "{v}");
        }
    }

    #[test]
    fn grid_shows_nothing_then_tens_then_tens_and_ones() {
        assert_eq!(grid_lines(2.0, 10), None);
        assert_eq!(grid_lines(TENS_FROM, 10), Some(TENS));
        assert_eq!(grid_lines(TENS_FROM, 3), None);
        assert_eq!(grid_lines(ONES_FROM, 20), Some(TENS_BOLD));
        assert_eq!(grid_lines(ONES_FROM, 3), Some(ONES));
    }
}
