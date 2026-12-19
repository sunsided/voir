use super::{ACCENT, Tool, Voir};
use eframe::egui::{self, Align, Color32, Frame, Layout, Rect, RichText, Sense, Stroke, Ui, vec2};
use serde_json::Value as Json;
use voir::{
    document::Document,
    imaging::Edit,
    metadata::{Metadata, Tag},
};

const BG: Color32 = Color32::from_rgb(23, 26, 31);
const SURFACE: Color32 = Color32::from_rgb(33, 37, 44);
/// Hairlines and grid lines.
pub(super) const LINE: Color32 = Color32::from_rgb(51, 56, 64);
/// Secondary text: labels, section titles, inactive tabs.
pub(super) const SUB: Color32 = Color32::from_rgb(162, 172, 186);
const TEXT: Color32 = Color32::from_rgb(234, 237, 241);
const CODE: Color32 = Color32::from_rgb(146, 205, 255);
const AI: Color32 = Color32::from_rgb(214, 170, 255);
/// Children shown per tree node. ComfyUI workflows hold thousands of links.
const TREE_LIMIT: usize = 200;

#[derive(Default, Clone, Copy, PartialEq, Hash)]
pub(super) enum Page {
    #[default]
    Overview,
    Exif,
    Raw,
}

#[derive(Default)]
pub(super) struct Details {
    pub(super) page: Page,
    query: String,
    map: Option<egui::TextureHandle>,
}

fn search_id() -> egui::Id {
    egui::Id::new("tag-search")
}

pub(super) fn search_lost_focus(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.had_focus_last_frame(search_id()))
}

impl Voir {
    pub(super) fn inspector(&mut self, ui: &mut Ui) {
        let tool_panel = matches!(self.tool, Tool::Crop | Tool::Picker);
        let curves = self.curves.is_some();
        let palette = self.retro.as_ref().is_some_and(|page| page.open)
            && !curves
            && !self.metadata
            && !self.histogram
            && !tool_panel;
        if !self.histogram && !self.metadata && !tool_panel && !curves && !palette {
            return;
        }
        let editable = self.editable();
        let mut applied = None;
        let mut rendered = None;
        let max_width = (ui.available_width() * 0.58).clamp(300., 640.);
        egui::Panel::right("image-inspector")
            .default_size(378.)
            .size_range(300.0..=max_width)
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(18, 14)),
            )
            .show_inside(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(8., 6.);
                ui.visuals_mut().override_text_color = Some(TEXT);
                ui.visuals_mut().widgets.hovered.weak_bg_fill = SURFACE;
                ui.visuals_mut().widgets.hovered.bg_stroke = Stroke::NONE;
                ui.visuals_mut().widgets.active.bg_stroke = Stroke::NONE;
                ui.horizontal(|ui| {
                    let title = if curves {
                        "Curves"
                    } else if palette {
                        "Palette"
                    } else if self.metadata {
                        "Image details"
                    } else if self.histogram {
                        "Histogram"
                    } else {
                        "Tools"
                    };
                    ui.label(RichText::new(title).size(19.).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("×").size(19.))
                                    .frame_when_inactive(false),
                            )
                            .on_hover_text("Close inspector")
                            .clicked()
                        {
                            if curves {
                                self.curves = None;
                                return;
                            }
                            if let Some(page) = self.retro.as_mut().filter(|_| palette) {
                                page.open = false;
                                self.palette_closed = true;
                                return;
                            }
                            self.histogram = false;
                            self.metadata = false;
                            if tool_panel {
                                self.tool = Tool::View;
                            }
                        }
                    });
                });
                if self.doc.is_none() {
                    ui.label(if self.loading {
                        "Opening image…"
                    } else {
                        "Open an image to inspect it."
                    });
                    return;
                }
                if self.metadata && !curves && !palette {
                    self.details.tabs(ui, self.doc.as_ref().unwrap());
                }
                egui::ScrollArea::vertical()
                    .id_salt(("details", self.details.page, self.id))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.add_space(6.);
                        self.tool_controls(ui);
                        if let (Some(page), Some(doc)) = (&mut self.curves, &self.doc) {
                            applied = page.ui(ui, doc, self.id, editable);
                            return;
                        }
                        if let (Some(page), Some(doc)) =
                            (self.retro.as_mut().filter(|_| palette), &self.doc)
                        {
                            rendered = page.ui(ui, doc, editable);
                            return;
                        }
                        let doc = self.doc.as_ref().unwrap();
                        if self.histogram {
                            histogram(ui, doc);
                        }
                        if self.metadata {
                            self.details.show(ui, doc);
                        }
                    });
            });
        if let Some(mapping) = applied {
            self.edit(Edit::Curves(mapping));
        }
        if let Some(pixels) = rendered {
            if let (Some(page), Some(doc)) = (&mut self.retro, &mut self.doc) {
                doc.render(pixels);
                page.recorded(doc.revision);
            }
            self.refresh_texture(ui.ctx());
        }
    }
    fn tool_controls(&mut self, ui: &mut Ui) {
        if self.tool == Tool::Crop {
            ui.heading("Crop");
            ui.label("Drag a rectangle over the image.");
            if let (Some(a), Some(b)) = (self.start, self.end) {
                let r = Rect::from_two_pos(a, b);
                let (x, y, w, h) = (
                    r.min.x.floor() as u32,
                    r.min.y.floor() as u32,
                    (r.max.x.floor() - r.min.x.floor()) as u32,
                    (r.max.y.floor() - r.min.y.floor()) as u32,
                );
                ui.monospace(format!("{w} × {h} at {x}, {y}"));
                if ui
                    .add_enabled(
                        w > 0 && h > 0 && self.editable(),
                        egui::Button::new("Apply crop"),
                    )
                    .clicked()
                {
                    self.edit(Edit::Crop(x, y, w, h));
                    self.tool = Tool::View;
                }
            }
            ui.separator();
        }
        if self.tool == Tool::Picker {
            self.picker.controls(ui);
        }
    }
}

fn rule(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter()
        .hline(r.x_range(), r.center().y, Stroke::new(1.0_f32, LINE));
}

/// A text tab, in the accent color and underlined while `active`.
pub(super) fn tab(ui: &mut Ui, label: impl Into<String>, active: bool) -> egui::Response {
    let color = if active { ACCENT } else { SUB };
    let button =
        egui::Button::new(RichText::new(label).size(13.).color(color)).frame_when_inactive(false);
    let response = ui.add(button);
    if active {
        ui.painter().hline(
            response.rect.x_range(),
            response.rect.bottom(),
            Stroke::new(2.0_f32, ACCENT),
        );
    }

    response
}

/// An uppercase section title followed by a hairline.
pub(super) fn section(ui: &mut Ui, title: &str) {
    ui.add_space(11.);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .size(11.)
                .strong()
                .color(SUB)
                .extra_letter_spacing(1.25),
        );
        rule(ui);
    });
    ui.add_space(3.);
}

fn copy(ui: &Ui, value: String) {
    ui.ctx().copy_text(value);
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new("details-copy"), std::time::Instant::now()));
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs(2));
}

/// Long payloads such as generator workflows lay out slowly and bury other tags. Copying still yields the full value.
fn preview(text: &str) -> std::borrow::Cow<'_, str> {
    const LIMIT: usize = 400;
    match text.char_indices().nth(LIMIT) {
        Some((end, _)) => format!(
            "{}…  ({} more characters, click to copy all)",
            &text[..end],
            text[end..].chars().count()
        )
        .into(),
        None => text.into(),
    }
}

fn badge(ui: &mut Ui, text: &str, fill: Color32, color: Color32) -> egui::Response {
    Frame::new()
        .fill(fill)
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size(11.)
                    .monospace()
                    .strong()
                    .color(color),
            );
        })
        .response
}

/// The value is built only when clicked: subtrees serialize on demand.
fn copy_button(ui: &mut Ui, value: impl FnOnce() -> String) {
    let button =
        egui::Button::new(RichText::new("📋").size(12.).color(SUB)).frame_when_inactive(false);
    if ui.add(button).on_hover_text("Copy value").clicked() {
        copy(ui, value());
    }
}

/// Lists the entries of a JSON object or array as tree nodes. Closed nodes cost no layout.
fn children(ui: &mut Ui, id: egui::Id, value: &Json) {
    let entries: Box<dyn Iterator<Item = (String, &Json)>> = match value {
        Json::Object(map) => Box::new(map.iter().map(|(k, v)| (k.clone(), v))),
        Json::Array(items) => Box::new(items.iter().enumerate().map(|(i, v)| (i.to_string(), v))),
        _ => return,
    };
    let count = value.as_object().map_or_else(
        || value.as_array().map_or(0, Vec::len),
        serde_json::Map::len,
    );
    for (key, child) in entries.take(TREE_LIMIT) {
        node(ui, id.with(&key), &key, child);
    }
    if count > TREE_LIMIT {
        ui.label(
            RichText::new(format!(
                "… {} more, copy the parent for all",
                count - TREE_LIMIT
            ))
            .size(12.)
            .color(SUB),
        );
    }
}

fn node(ui: &mut Ui, id: egui::Id, key: &str, value: &Json) {
    let key_text = RichText::new(key).size(13.).color(TEXT);
    let summary = match value {
        // ComfyUI prompt nodes carry `class_type`, workflow nodes `type`.
        Json::Object(map) => map
            .get("class_type")
            .or_else(|| map.get("type"))
            .and_then(Json::as_str)
            .map_or_else(|| format!("{{{}}}", map.len()), str::to_owned),
        Json::Array(items) => format!("[{}]", items.len()),
        leaf => {
            let text = match leaf {
                Json::String(s) => s.clone(),
                other => other.to_string(),
            };
            ui.horizontal_top(|ui| {
                ui.add_space(ui.spacing().icon_width + ui.spacing().icon_spacing);
                ui.label(key_text);
                copy_button(ui, || text.clone());
                ui.add(
                    egui::Label::new(
                        RichText::new(preview(&text))
                            .monospace()
                            .size(12.)
                            .color(CODE),
                    )
                    .wrap(),
                );
            });
            return;
        }
    };
    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
        .show_header(ui, |ui| {
            ui.label(key_text);
            copy_button(ui, || {
                serde_json::to_string_pretty(value).expect("JSON value serializes to a string")
            });
            ui.label(RichText::new(summary).monospace().size(11.).color(SUB));
        })
        .body(|ui| children(ui, id, value));
}

fn row(ui: &mut Ui, name: &str, value: &str, code: bool) {
    ui.horizontal_top(|ui| {
        let w = (ui.available_width() * 0.38).min(142.);
        ui.allocate_ui_with_layout(vec2(w, 19.), Layout::top_down(Align::Min), |ui| {
            ui.set_min_size(vec2(w, 19.));
            ui.add(egui::Label::new(RichText::new(name).color(SUB).size(13.)).truncate())
                .on_hover_text(name);
        });
        let shown = preview(value);
        let text = if code {
            RichText::new(shown).monospace().size(12.).color(CODE)
        } else {
            RichText::new(shown).size(14.).color(TEXT)
        };
        let response = ui
            .add(
                egui::Label::new(text)
                    .wrap()
                    .sense(Sense::click())
                    .selectable(false),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Copy value");
        if response.clicked() {
            copy(ui, value.to_owned());
        }
    });
}

impl Details {
    fn tabs(&mut self, ui: &mut Ui, doc: &Document) {
        let metadata = &doc.metadata;
        let path = doc.path.to_string_lossy();
        let name = doc.path.file_name().unwrap_or_default().to_string_lossy();
        ui.horizontal(|ui| {
            badge(ui, &metadata.format, Color32::from_rgb(50, 62, 43), ACCENT);
            if let Some(generator) = metadata.generator() {
                badge(ui, "AI", Color32::from_rgb(66, 48, 82), AI).on_hover_text(format!(
                    "Generated with {generator}, according to its metadata"
                ));
            }
            if ui
                .add(
                    egui::Label::new(RichText::new(&*name).color(SUB).size(13.))
                        .truncate()
                        .selectable(false)
                        .sense(Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("{path}\nClick to copy path"))
                .clicked()
            {
                copy(ui, path.into_owned());
            }
        });
        ui.add_space(7.);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.spacing_mut().button_padding.x = if ui.available_width() < 290. { 6. } else { 12. };
            for (page, label) in [
                (Page::Overview, "Overview".into()),
                (Page::Exif, format!("Tags  {}", metadata.tags.len())),
                (Page::Raw, "Developer".into()),
            ] {
                if tab(ui, label, self.page == page).clicked() {
                    self.page = page;
                }
            }
        });
        if self.page != Page::Overview {
            ui.add_space(4.);
            ui.horizontal(|ui| {
                let width = ui.available_width() - 32. - ui.spacing().item_spacing.x;
                ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .id(search_id())
                        .desired_width(width)
                        .margin(egui::Margin::symmetric(10, 8))
                        .hint_text("Filter tags by name, value or 0x ID"),
                );
                if ui
                    .add_enabled(
                        !self.query.is_empty(),
                        egui::Button::new("×")
                            .min_size(vec2(32., 32.))
                            .frame_when_inactive(false),
                    )
                    .on_hover_text("Clear filter")
                    .clicked()
                {
                    self.query.clear();
                }
            });
        }
        ui.horizontal(|ui| {
            let count = metadata.tags.len();
            let text = if self.page == Page::Overview { if doc.revision == 0 { "Current image" } else { "Edited image" }.to_owned() } else {
                let query = self.query.trim().to_lowercase();
                let n = metadata.tags.iter().filter(|t| t.matches(&query)).count();
                format!("{n} / {count} source tags")
            };
            let copied = ui.ctx().data(|d| d.get_temp::<std::time::Instant>(egui::Id::new("details-copy"))).is_some_and(|t| t.elapsed().as_secs()<2);
            ui.label(RichText::new(if copied { "Copied".to_owned() } else { text }).size(12.).color(if copied {ACCENT} else {SUB}));
            ui.with_layout(Layout::right_to_left(Align::Center),|ui| {
                if ui.add(egui::Button::new(RichText::new("Copy JSON").size(12.).color(CODE)).frame_when_inactive(false))
                    .on_hover_text("Copy all source tags and current pixel information, including any location tags").clicked() {
                    copy(ui,metadata_json(doc));
                }
            });
        });
        rule(ui);
    }

    fn show(&mut self, ui: &mut Ui, doc: &Document) {
        let meta = &doc.metadata;
        if self.page == Page::Overview {
            overview(ui, doc, &mut self.map);
            return;
        }
        let raw = self.page == Page::Raw;
        if raw && self.query.trim().is_empty() {
            let (w, h) = doc.pixels.image.dimensions();
            section(ui, "SOURCE");
            row(ui, "MIME type", &meta.mime, true);
            row(
                ui,
                "Dimensions",
                &format!("{} × {}", meta.width, meta.height),
                true,
            );
            row(ui, "Pixel format", &meta.color, true);
            if let Some(order) = meta.byte_order {
                row(ui, "EXIF byte order", order, true);
            }
            section(ui, "PIXEL BUFFER");
            row(ui, "Dimensions", &format!("{w} × {h}"), true);
            row(ui, "Layout", "RGBA8 · straight alpha", true);
            row(ui, "Row stride", &format!("{} bytes", w * 4), true);
            row(
                ui,
                "Buffer size",
                &format!("{} bytes", doc.pixels.image.as_raw().len()),
                true,
            );
        }
        if let Some(message) = &meta.warning {
            ui.colored_label(Color32::LIGHT_YELLOW, message);
        }
        if meta.tags.is_empty() {
            if meta.warning.is_none() {
                section(ui, "EXIF");
                ui.label(RichText::new("No EXIF tags found in this file.").color(SUB));
            }
            return;
        }
        let query = self.query.trim().to_lowercase();
        let mut group = None;
        for tag in meta.tags.iter().filter(|tag| tag.matches(&query)) {
            let key = (&tag.group, tag.ifd);
            if group != Some(key) {
                section(ui, &tag.section());
                group = Some(key);
            }
            let value = if raw && !tag.is_png_text() {
                tag.raw.to_string()
            } else {
                tag.display.clone()
            };
            let show_raw = egui::Id::new(("tag-raw", &tag.group, tag.ifd, &tag.id, &tag.name));
            let tree =
                !raw && tag.is_structured() && !ui.data(|d| d.get_temp(show_raw).unwrap_or(false));
            ui.horizontal(|ui| {
                let label = RichText::new(&tag.name).size(13.).strong().color(TEXT);
                let buttons = if tag.is_structured() && !raw {
                    84.
                } else {
                    32.
                };
                let width = ui.available_width() - buttons - if raw { 132. } else { 0. };
                ui.allocate_ui_with_layout(vec2(width, 16.), Layout::top_down(Align::Min), |ui| {
                    ui.set_min_width(width);
                    ui.add(egui::Label::new(label).wrap())
                        .on_hover_text(tag.description.as_deref().unwrap_or(&tag.name));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    copy_button(ui, || value.clone());
                    if tag.is_structured() && !raw {
                        let toggle = egui::Button::new(
                            RichText::new(if tree { "Raw" } else { "Tree" })
                                .size(12.)
                                .color(CODE),
                        )
                        .frame_when_inactive(false);
                        if ui
                            .add(toggle)
                            .on_hover_text(format!(
                                "Show this {} as {}",
                                tag.data_type,
                                if tree { "text" } else { "a tree" }
                            ))
                            .clicked()
                        {
                            ui.data_mut(|d| d.insert_temp(show_raw, tree));
                        }
                    }
                    if raw {
                        ui.label(
                            RichText::new(format!("{}   {}", tag.id, tag.data_type))
                                .monospace()
                                .size(11.)
                                .color(SUB),
                        );
                    }
                });
            });
            if tree {
                let id = egui::Id::new(("tag-tree", &tag.group, tag.ifd, &tag.id, &tag.name));
                children(ui, id, &tag.raw);
                rule(ui);
                continue;
            }
            let label = if raw {
                RichText::new(preview(&value))
                    .monospace()
                    .color(CODE)
                    .size(12.)
            } else {
                RichText::new(preview(&value)).color(SUB).size(14.)
            };
            let response = ui
                .add(
                    egui::Label::new(label)
                        .wrap()
                        .selectable(false)
                        .sense(Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Click to copy value");
            if response.clicked() {
                copy(ui, value);
            }
            rule(ui);
        }
        if group.is_none() {
            ui.label(RichText::new("No matching tags.").color(SUB));
        }
    }
}

fn metadata_json(doc: &Document) -> String {
    let image = &doc.pixels.image;
    let data = serde_json::json!({
        "source": &doc.metadata,
        "current": {
            "width": image.width(), "height": image.height(), "color": "RGBA8",
            "stride_bytes": image.width()*4, "buffer_bytes": image.as_raw().len()
        }
    });
    serde_json::to_string_pretty(&data).expect("JSON value serializes to a string")
}

fn location_map(
    ui: &mut Ui,
    map: &mut Option<egui::TextureHandle>,
    location: voir::metadata::Location,
) {
    section(ui, "LOCATION");
    let texture = map.get_or_insert_with(|| {
        let png = include_bytes!("../../assets/natural-earth.png");
        let world = image::load_from_memory(png)
            .expect("bundled Natural Earth map")
            .into_rgb8();
        let color =
            egui::ColorImage::from_rgb([world.width() as usize, world.height() as usize], &world);
        ui.ctx()
            .load_texture("natural-earth", color, egui::TextureOptions::LINEAR_REPEAT)
    });
    let (lat, lon) = (location.latitude, location.longitude);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 148.), Sense::hover());
    // Equirectangular map. Wrap across the date line, keeping both poles in bounds.
    let point = egui::pos2((lon as f32 + 180.) / 360., (90. - lat as f32) / 180.);
    let span = rect.size() / texture.size_vec2();
    let half = span.y * 0.5;
    let center = egui::pos2(point.x, point.y.clamp(half, 1. - half));
    let uv = Rect::from_center_size(center, span);
    let pin = egui::emath::RectTransform::from_to(uv, rect) * point;
    let painter = ui.painter_at(rect);
    painter.image(texture.id(), rect, uv, Color32::WHITE);
    painter.circle_filled(pin, 13., ACCENT.gamma_multiply(0.25));
    painter.circle_filled(pin, 7., BG);
    painter.circle_filled(pin, 5., ACCENT);
    ui.horizontal_wrapped(|ui| {
        ui.monospace(format!("{lat:.5}, {lon:.5}"));
        ui.hyperlink_to(
            "OpenStreetMap ↗",
            format!("https://www.openstreetmap.org/?mlat={lat}&mlon={lon}#map=14/{lat}/{lon}"),
        )
        .on_hover_text("Open these coordinates in your browser");
    });
}

fn overview(ui: &mut Ui, doc: &Document, map: &mut Option<egui::TextureHandle>) {
    let (w, h) = doc.pixels.image.dimensions();
    let (mut a, mut b) = (w, h);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let ratio = format!("{}:{}", w / a, h / a);
    Frame::new()
        .fill(SURFACE)
        .corner_radius(9)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (icon, _) = ui.allocate_exact_size(vec2(57., 52.), Sense::hover());
                let size = vec2(w as f32, h as f32);
                let r = Rect::from_center_size(icon.center(), size * (51. / size.max_elem()))
                    .expand(1.);
                let painter = ui.painter();
                painter.rect_filled(r, 2, Color32::from_rgb(46, 57, 43));
                for t in [1. / 3., 2. / 3.] {
                    painter.vline(
                        r.left() + t * r.width(),
                        r.y_range(),
                        Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.35)),
                    );
                    painter.hline(
                        r.x_range(),
                        r.top() + t * r.height(),
                        Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.35)),
                    );
                }
                painter.rect_stroke(r, 2, Stroke::new(1.5_f32, ACCENT), egui::StrokeKind::Inside);
                ui.add_space(4.);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!("{w} × {h}"))
                            .size(22.)
                            .strong()
                            .color(TEXT),
                    );
                    let mp = w as f64 * h as f64 / 1e6;
                    let scale = if mp < 0.01 {
                        format!("{} pixels", w * h)
                    } else {
                        format!("{mp:.2} MP")
                    };
                    ui.label(
                        RichText::new(format!("{scale}    /    {ratio}"))
                            .color(SUB)
                            .size(13.),
                    );
                });
            });
        });
    let meta = &doc.metadata;
    if let Some(location) = meta.location {
        location_map(ui, map, location);
    }
    let groups = &[
        (
            "CAPTURE",
            &[
                ("Camera", "Model"),
                ("Make", "Make"),
                ("Lens", "LensModel"),
                ("Captured", "DateTimeOriginal"),
                ("Focal length", "FocalLength"),
                ("Aperture", "FNumber"),
                ("Shutter", "ExposureTime"),
                ("ISO", "PhotographicSensitivity"),
                ("Flash", "Flash"),
            ][..],
        ),
        (
            "CREDITS",
            &[
                ("Description", "ImageDescription"),
                ("Artist", "Artist"),
                ("Copyright", "Copyright"),
                ("Software", "Software"),
            ][..],
        ),
    ];
    for (heading, fields) in groups {
        if fields.iter().any(|(_, key)| meta.primary(key).is_some()) {
            section(ui, heading);
            for (label, key) in *fields {
                if let Some(value) = meta.primary(key) {
                    row(ui, label, value, false);
                }
            }
        }
    }
    if let Some(generator) = meta.generator() {
        section(ui, "AI GENERATED");
        row(ui, "Generator", generator, false);
    }
    if meta.tags.iter().any(Tag::is_png_text) {
        section(ui, "PNG TEXT");
        for tag in meta.tags.iter().filter(|t| t.is_png_text()) {
            row(ui, &tag.name, &tag.display, false);
        }
    }
    source_details(ui, meta);
}

fn source_details(ui: &mut Ui, meta: &Metadata) {
    section(ui, "SOURCE FILE");
    row(ui, "Format", &meta.format, false);
    row(
        ui,
        "Dimensions",
        &format!("{} × {} px", meta.width, meta.height),
        false,
    );
    row(ui, "Color", &meta.color, false);
    for (label, key) in [
        ("Modified", "DateTime"),
        ("X resolution", "XResolution"),
        ("EXIF version", "ExifVersion"),
    ] {
        if let Some(value) = meta.primary(key) {
            row(ui, label, value, false);
        }
    }
    if meta.primary("XResolution") != meta.primary("YResolution")
        && let Some(value) = meta.primary("YResolution")
    {
        row(ui, "Y resolution", value, false);
    }
    if let Some(orientation) = meta.primary("Orientation") {
        row(ui, "Orientation", orientation, false);
    }
    if let Some(message) = &meta.warning {
        ui.colored_label(Color32::LIGHT_YELLOW, message);
    } else if meta.tags.is_empty() {
        row(ui, "EXIF", "No tags found", false);
    }
}

fn histogram(ui: &mut Ui, doc: &Document) {
    let colors = [Color32::from_rgb(255, 111, 130), ACCENT, CODE];
    let bins = &doc.pixels.histogram;
    let maximum = bins.iter().flatten().copied().max().unwrap_or(1).max(1) as f32;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 106.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 6, Color32::from_rgb(15, 17, 20));
    let chart = r.shrink(8.);
    for n in 1..4 {
        p.vline(
            chart.left() + n as f32 * chart.width() / 4.,
            chart.y_range(),
            Stroke::new(1.0_f32, LINE),
        );
    }
    for (channel, color) in bins.iter().zip(colors) {
        let points = channel
            .iter()
            .enumerate()
            .map(|(i, count)| {
                egui::pos2(
                    chart.left() + i as f32 / 255. * chart.width(),
                    chart.bottom() - *count as f32 / maximum * chart.height(),
                )
            })
            .collect();
        p.add(egui::Shape::line(points, Stroke::new(1.25_f32, color)));
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new("0").monospace().size(11.).color(SUB));
        for (label, color) in ["Red", "Green", "Blue"].into_iter().zip(colors) {
            ui.label(RichText::new(label).size(11.).color(color));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new("255").monospace().size(11.).color(SUB));
        });
    });
    ui.add_space(8.);
}

#[cfg(test)]
mod tests {
    use super::*;
    use exif::{Field, In, Tag, Value, experimental::Writer};
    use std::{io::Cursor, sync::Arc};
    use voir::imaging::{Edit, Pixels, edit};

    #[test]
    fn source_tags_survive_edits_and_copy_as_typed_json() {
        let fields = [
            Field {
                tag: Tag::ExposureTime,
                ifd_num: In::PRIMARY,
                value: Value::Rational(vec![(1, 125).into()]),
            },
            Field {
                tag: Tag::Model,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"Test camera".to_vec()]),
            },
            Field {
                tag: Tag::Model,
                ifd_num: In::THUMBNAIL,
                value: Value::Ascii(vec![b"Thumbnail".to_vec()]),
            },
        ];
        let mut writer = Writer::new();
        for field in &fields {
            writer.push_field(field);
        }
        let mut data = Cursor::new(Vec::new());
        writer.write(&mut data, true).unwrap();
        let mut metadata = Metadata::new("JPEG", "image/jpeg", 3, 2, "Rgb8".into());
        metadata.read_exif(data.into_inner());
        assert_eq!(metadata.primary("Model"), Some("Test camera"));
        let tag = metadata.tags.iter().find(|t| t.matches("0x829a")).unwrap();
        assert!(tag.matches("exposuretime") && tag.matches("125"));
        let pixels = Arc::new(Pixels::new(image::RgbaImage::new(3, 2)));
        let mut doc = Document::new("test.jpg".into(), pixels, metadata);
        doc.edit(edit(&doc.pixels.image, Edit::Right).unwrap());
        let json: serde_json::Value = serde_json::from_str(&metadata_json(&doc)).unwrap();
        assert_eq!(json["source"]["width"], 3);
        assert_eq!(json["current"]["width"], 2);
        assert_eq!(json["current"]["stride_bytes"], 8);
        let tags = json["source"]["tags"].as_array().unwrap();
        assert_eq!(tags.iter().filter(|t| t["name"] == "Model").count(), 2);
        let shutter = tags.iter().find(|t| t["id"] == "0x829A").unwrap();
        assert_eq!(shutter["raw"], serde_json::json!([[1, 125]]));
        assert_eq!(shutter["data_type"], "RATIONAL");
    }
}
