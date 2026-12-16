//! Perspective view inside the sphere. The two fisheyes stay in one GPU texture.
use super::navigation;
use eframe::egui::{self, Color32, Mesh, Rect, Response, Ui, epaint::Vertex, vec2};
use std::f32::consts::{FRAC_PI_2, TAU};
use voir::insta::DualFisheye;

pub(super) struct Camera {
    yaw: f32,
    pitch: f32,
    // Half the vertical span on the plane one unit in front of the camera.
    span: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.,
            pitch: 0.,
            span: 0.7,
        }
    }
}

impl Camera {
    pub(super) fn degrees(&self) -> f32 {
        2. * self.span.atan().to_degrees()
    }

    pub(super) fn show(
        &mut self,
        ui: &Ui,
        response: &Response,
        texture: egui::TextureId,
        lenses: DualFisheye,
    ) {
        let area = response.rect;
        if !area.is_positive() {
            return;
        }
        if response.hovered() || response.dragged() {
            let (zoom, mut movement) = ui.input(|i| navigation::motion(i, area));
            self.span = (self.span / zoom).clamp(0.09, 1.35);
            if response.dragged_by(egui::PointerButton::Primary)
                || response.dragged_by(egui::PointerButton::Middle)
            {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                movement += response.drag_delta();
            } else {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            let scale = self.span * 2. / area.height();
            self.yaw = (self.yaw - movement.x * scale).rem_euclid(TAU);
            self.pitch = (self.pitch - movement.y * scale).clamp(-FRAC_PI_2, FRAC_PI_2);
            if response.double_clicked() {
                *self = Self::default();
            }
        }
        let painter = ui.painter_at(area);
        for mesh in self.meshes(area, texture, lenses) {
            if !mesh.indices.is_empty() {
                painter.add(mesh);
            }
        }
    }

    fn meshes(&self, area: Rect, texture: egui::TextureId, lenses: DualFisheye) -> [Mesh; 2] {
        // Trace a grid of perspective rays and let the GPU interpolate between them.
        // Keeping separate meshes prevents triangles across the lens boundary.
        let mut front = Mesh::with_texture(texture);
        let mut back = Mesh::with_texture(texture);
        let rows = 80;
        let cols = (rows as f32 * area.aspect_ratio()).ceil().clamp(32., 320.) as u32;
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let focal = area.height() * 0.5 / self.span;
        for row in 0..=rows {
            for col in 0..=cols {
                let pos =
                    area.lerp_inside(vec2(col as f32 / cols as f32, row as f32 / rows as f32));
                let local = (pos - area.center()) / focal;
                let y = cp * local.y + sp;
                let z = cp - sp * local.y;
                let xy = vec2(cy * local.x + sy * z, y);
                let depth = cy * z - sy * local.x;
                let radius = xy.length();
                let direction = xy / radius.max(1e-7);
                let angle = radius.atan2(depth) / FRAC_PI_2;
                // Feather the shared horizon over roughly four degrees.
                let weight = ((1.025 - angle) / 0.05).clamp(0., 1.);
                let front_uv = lenses.centers[0] + direction * lenses.radii[0] * angle;
                let back_uv = lenses.centers[1]
                    + vec2(-direction.x, direction.y) * lenses.radii[1] * (2. - angle);
                front.vertices.push(Vertex {
                    pos,
                    uv: front_uv,
                    color: Color32::from_white_alpha((weight * 255.).round() as u8),
                });
                back.vertices.push(Vertex {
                    pos,
                    uv: back_uv,
                    color: Color32::WHITE,
                });
                if row > 0 && col > 0 {
                    let i = row * (cols + 1) + col;
                    let top = i - cols - 1;
                    let indices = [top - 1, top, i - 1, i - 1, top, i];
                    // Only submit the lens(es) visible in this cell.
                    let alpha =
                        [top - 1, top, i - 1, i].map(|j| front.vertices[j as usize].color.a());
                    if alpha != [0; 4] {
                        front.indices.extend(indices);
                    }
                    if alpha != [255; 4] {
                        back.indices.extend(indices);
                    }
                }
            }
        }
        [back, front]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_turns_between_lens_centers_and_blends_opposite_edges() {
        let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(600., 600.));
        for (w, h) in [(6080, 3040), (3040, 6080)] {
            let lenses = DualFisheye::read(&[], w, h).unwrap();
            let view = |yaw| {
                Camera {
                    yaw,
                    ..Default::default()
                }
                .meshes(area, egui::TextureId::Managed(0), lenses)
            };
            let center = |m: &Mesh| m.vertices[m.vertices.len() / 2];
            let [back, front] = view(0.);
            assert!(back.indices.is_empty());
            assert_eq!(center(&front).uv, lenses.centers[0]);
            let [back, front] = view(std::f32::consts::PI);
            assert!(front.indices.is_empty());
            assert!(center(&back).uv.distance(lenses.centers[1]) < 1e-5);

            let [back, front] = view(FRAC_PI_2);
            assert!(back.is_valid() && front.is_valid());
            assert!((127..=128).contains(&center(&front).color.a()));
            let right = lenses.centers[0] + vec2(lenses.radii[0].x, 0.);
            let left = lenses.centers[1] - vec2(lenses.radii[1].x, 0.);
            assert!(center(&front).uv.distance(right) < 1e-5);
            assert!(center(&back).uv.distance(left) < 1e-5);
        }
    }
}
