mod about;
mod animation;
mod commands;
mod curves;
mod histogram;
mod inspector;
mod navigation;
mod panorama;
mod picker;
mod rename;
mod retro;
mod rulers;
use crate::config;
use crate::shortcuts::{self, Action, Binding, Entry};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use std::path::{Path, PathBuf};
use voir::{
    document::Document,
    imaging::Edit,
    worker::{Backend, Event, Removal, SaveJob},
};

const ACCENT: Color32 = Color32::from_rgb(204, 245, 112);
const MUTED: Color32 = Color32::from_rgb(136, 144, 153);
/// voir's version as shown in the interface, for example `v0.2.0`.
const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
#[derive(Clone, Copy, PartialEq)]
enum Tool {
    View,
    Crop,
    Ruler,
    Picker,
}
enum Pending {
    Open(PathBuf),
    Close,
}
/// A deletion waiting for the user to confirm it.
enum Deletion {
    /// Move this file to the trash?
    Confirm(PathBuf),
    /// The trash refused this file, with this reason; delete it permanently instead?
    TrashFailed(PathBuf, String),
}

#[derive(Default, Debug, PartialEq)]
struct Menu {
    root: usize,
    row: Option<usize>,
    /// The highlighted row of the open submenu, if the row under `row` opened one.
    sub: Option<usize>,
}

/// How images are shown; kept in the configuration file.
#[derive(Clone, serde::Serialize, serde::Deserialize, novafile::NovaSchema)]
#[serde(default)]
pub(crate) struct ViewOptions {
    /// Show the minimap while the image is larger than the window.
    #[nova(default = "true")]
    pub(crate) minimap: bool,
    /// Draw a grid between image pixels when zoomed in far: every tenth pixel from
    /// [`navigation::TENS_FROM`], every pixel from [`navigation::ONES_FROM`] points per pixel.
    #[nova(default = "true")]
    pub(crate) pixel_grid: bool,
    /// Draw a checkerboard behind transparent pixels.
    #[nova(default = "true")]
    pub(crate) checkerboard: bool,
    /// Let the desktop show through transparent pixels, where the window system allows it.
    #[nova(default = "false")]
    pub(crate) transparent: bool,
    /// Show a single red, green or blue channel in its own color instead of gray.
    #[nova(default = "false")]
    pub(crate) tint_channel: bool,
    /// Fit images edge to edge, and size the window to the image, instead of keeping a margin
    /// around them.
    #[nova(default = "true")]
    pub(crate) seamless: bool,
    /// In the seamless view, resize the window to every image opened, not only the first.
    #[nova(default = "true")]
    pub(crate) resize_window: bool,
    /// The channel on screen; every session starts with the composite image.
    #[serde(skip)]
    channel: voir::tiles::Channel,
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            minimap: true,
            pixel_grid: true,
            checkerboard: true,
            transparent: false,
            tint_channel: false,
            seamless: true,
            resize_window: true,
            channel: voir::tiles::Channel::Composite,
        }
    }
}

impl ViewOptions {
    /// What the tile renderer should draw for `doc`, opened under `id`, in the current view mode.
    fn source(&self, doc: &Document, id: u64) -> voir::tiles::Source {
        voir::tiles::Source {
            pixels: doc.pixels.clone(),
            document: (id, doc.revision),
            display: voir::tiles::Display {
                channel: self.channel,
                tint: self.tint_channel,
            },
        }
    }
    /// Space kept free around a fitted image.
    fn fit_margin(&self) -> Vec2 {
        if self.seamless {
            Vec2::ZERO
        } else {
            navigation::FIT_MARGIN
        }
    }
    fn menu_label(&self, action: Action) -> String {
        let checked = match action {
            Action::Minimap => self.minimap,
            Action::Checkerboard => self.checkerboard,
            Action::PixelGrid => self.pixel_grid,
            Action::Transparent => self.transparent,
            Action::Seamless => self.seamless,
            Action::ResizeWindow => self.resize_window,
            Action::ChannelTint => self.tint_channel,
            _ => match action.channel() {
                Some(channel) => self.channel == channel,
                None => return action.label().into(),
            },
        };
        format!("{}  {}", if checked { "✔" } else { "   " }, action.label())
    }
}

/// Share of the monitor a snugly fitted window may take, leaving room for panels and docks.
const MONITOR_SHARE: f32 = 0.92;

pub struct Voir {
    #[cfg(all(target_os = "linux", feature = "wayland-dnd"))]
    wayland_dnd: Option<smithay_clipboard::UriDrops>,
    backend: Backend,
    doc: Option<Document>,
    tiles: voir::tiles::Renderer,
    preview: Option<egui::TextureHandle>,
    view: ViewOptions,
    /// Window settings from the configuration file.
    window: config::Window,
    /// The configuration file the view and window settings are saved to.
    config: config::Store,
    id: u64,
    scan_id: u64,
    selected: Option<PathBuf>,
    files: Vec<PathBuf>,
    scanning: bool,
    loading: bool,
    editing: bool,
    saving: bool,
    dialog: bool,
    pending: Option<Pending>,
    /// The open deletion prompt, if any.
    delete: Option<Deletion>,
    /// The Rename dialog, while open.
    rename: Option<rename::Dialog>,
    /// A delete job is running on the backend.
    deleting: bool,
    exit_after_save: bool,
    allow_close: bool,
    error: Option<String>,
    status: String,
    zoom: f32,
    fit: bool,
    pan: Vec2,
    tool: Tool,
    rulers: rulers::Rulers,
    start: Option<Pos2>,
    end: Option<Pos2>,
    picker: picker::Picker,
    camera: Option<panorama::Camera>,
    histogram: bool,
    /// Single-channel counts behind the histogram overlay.
    histogram_cache: histogram::Cache,
    metadata: bool,
    details: inspector::Details,
    /// The first image opened in a window sizes the window to it, once its canvas has been laid out.
    fit_window: bool,
    /// No image has loaded in this window yet; the first one sizes the window to it.
    first_image: bool,
    canvas: Rect,
    resize: bool,
    resize_percent: bool,
    resize_width: f32,
    resize_height: f32,
    lock_aspect: bool,
    export: bool,
    export_target: Option<PathBuf>,
    export_codec: usize,
    quality: u8,
    optimize: bool,
    settings: bool,
    /// Index into `bindings` of the shortcut being recorded in the Keyboard shortcuts window.
    capture: Option<usize>,
    /// The open command palette.
    commands: Option<commands::Palette>,
    /// Actions run from the command palette, most recent first.
    recent: Vec<Action>,
    bindings: Vec<Binding>,
    fullscreen: bool,
    menu: Option<Menu>,
    alt_pending: bool,
    alt_held: bool,
    adjustments: bool,
    #[cfg(target_os = "macos")]
    native_menu: crate::native_menu::NativeMenu,
    brightness: i32,
    contrast: f32,
    /// The open Curves dialog, if any.
    curves: Option<curves::Dialog>,
    /// The About window, while it is open.
    about: Option<about::About>,
    /// The Palette page of the open indexed image, if it is one.
    retro: Option<retro::Page>,
    /// Playback of the open image, when it is animated.
    animation: Option<animation::Player>,
    /// The user closed the Palette page; it stays closed for the next indexed images.
    palette_closed: bool,
}

impl Voir {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        path: Option<PathBuf>,
        store: config::Store,
        loaded: config::Loaded,
    ) -> Self {
        let (view, window) = match loaded {
            config::Loaded::Read(config) => (config.view, config.window),
            // Settings saved by versions before the configuration file.
            config::Loaded::Missing => (
                cc.storage
                    .and_then(|s| eframe::get_value(s, "view"))
                    .unwrap_or_default(),
                config::Window::default(),
            ),
            config::Loaded::Broken(reason) => {
                eprintln!("voir: ignoring the configuration file, using defaults: {reason}");
                Default::default()
            }
        };
        let mut bindings: Vec<Binding> = cc
            .storage
            .and_then(|s| eframe::get_value(s, "shortcuts"))
            .unwrap_or_else(shortcuts::defaults);
        let ctx = cc.egui_ctx.clone();
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(22, 24, 28);
        visuals.window_fill = Color32::from_rgb(29, 32, 37);
        visuals.extreme_bg_color = Color32::from_rgb(14, 16, 19);
        visuals.selection.bg_fill = ACCENT.gamma_multiply(0.3);
        visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
        visuals.widgets.active.bg_fill = Color32::from_rgb(73, 88, 52);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(48, 53, 60);
        visuals.widgets.noninteractive.bg_stroke =
            Stroke::new(1.0_f32, Color32::from_rgb(46, 50, 57));
        visuals.window_corner_radius = 10.into();
        ctx.set_visuals(visuals);
        ctx.global_style_mut(|s| {
            s.spacing.item_spacing = Vec2::new(10.0, 7.0);
            s.spacing.button_padding = Vec2::new(12.0, 7.0);
            s.text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(14.0));
            s.text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(13.0));
        });
        shortcuts::upgrade(&mut bindings);
        let repaint = ctx.clone();
        let mut app = Self {
            #[cfg(all(target_os = "linux", feature = "wayland-dnd"))]
            wayland_dnd: smithay_clipboard::UriDrops::attach(cc, {
                let ctx = ctx.clone();
                move || ctx.request_repaint()
            }),
            backend: Backend::new(move || repaint.request_repaint()),
            doc: None,
            preview: None,
            view,
            window,
            config: store,
            tiles: voir::tiles::Renderer::new(ctx.clone()),
            id: 0,
            scan_id: 0,
            selected: None,
            files: vec![],
            scanning: false,
            loading: false,
            editing: false,
            saving: false,
            dialog: false,
            pending: None,
            delete: None,
            rename: None,
            deleting: false,
            exit_after_save: false,
            allow_close: false,
            error: None,
            status: "Ready when you are".into(),
            zoom: 1.0,
            fit: true,
            pan: Vec2::ZERO,
            tool: Tool::View,
            rulers: Default::default(),
            start: None,
            end: None,
            picker: picker::Picker::new(cc.storage),
            camera: None,
            histogram: false,
            histogram_cache: histogram::Cache::default(),
            metadata: false,
            details: Default::default(),
            fit_window: false,
            first_image: true,
            canvas: Rect::NOTHING,
            resize: false,
            resize_percent: false,
            resize_width: 1.0,
            resize_height: 1.0,
            lock_aspect: true,
            export: false,
            export_target: None,
            export_codec: 0,
            quality: 90,
            optimize: true,
            settings: false,
            capture: None,
            commands: None,
            recent: Vec::new(),
            bindings: bindings.clone(),
            fullscreen: false,
            menu: None,
            alt_pending: false,
            alt_held: false,
            adjustments: false,
            #[cfg(target_os = "macos")]
            native_menu: crate::native_menu::NativeMenu::new(ctx.clone(), &bindings),
            brightness: 0,
            contrast: 0.0,
            curves: None,
            about: None,
            retro: None,
            animation: None,
            palette_closed: false,
        };
        match path {
            Some(dir) if dir.is_dir() => {
                let latest = std::sync::atomic::AtomicU64::new(0);
                match voir::catalog::scan(&dir, 0, &latest, &app.backend.registry) {
                    Ok(files) => match files.into_iter().next() {
                        Some(first) => app.open(first),
                        None => app.error = Some(format!("No images in {}", dir.display())),
                    },
                    Err(e) => app.error = Some(format!("{}: {e}", dir.display())),
                }
            }
            Some(path) => app.open(path),
            None => {}
        }
        app
    }
    fn output_codec(&self) -> voir::codecs::Codec {
        self.backend.registry.codecs()[self.export_codec]
    }
    fn blocked(&self) -> bool {
        self.editing
            || self.saving
            || self.dialog
            || self.pending.is_some()
            || self.export_target.is_some()
            || self.delete.is_some()
            || self.rename.is_some()
            || self.deleting
    }
    fn editable(&self) -> bool {
        self.doc.is_some() && !self.loading && !self.blocked()
    }
    fn open(&mut self, path: PathBuf) {
        let path = if path.is_absolute() {
            path
        } else {
            std::env::current_dir().unwrap_or_default().join(path)
        };
        let new_folder = self.selected.as_ref().and_then(|p| p.parent()) != path.parent();
        self.id += 1;
        self.doc = None;
        self.retro = None;
        self.animation = None;
        self.camera = None;
        self.preview = None;
        self.tiles.clear();
        self.resize = false;
        self.export = false;
        self.tool = Tool::View;
        self.rulers = Default::default();
        if new_folder || self.selected.is_none() {
            self.scan_id += 1;
            self.files.clear();
            self.scanning = true;
            self.backend.scan(self.scan_id, path.clone());
        }
        self.selected = Some(path.clone());
        self.loading = true;
        self.error = None;
        self.status = "Opening image…".into();
        self.backend.load(self.id, path);
    }
    fn request(&mut self, pending: Pending, ctx: &egui::Context) {
        if matches!(pending, Pending::Close) {
            if self.saving {
                self.pending = Some(pending);
                self.exit_after_save = true;
                return;
            }
            if self.editing {
                self.pending = Some(pending);
                return;
            }
        }
        if self.blocked() {
            return;
        }
        if self.doc.as_ref().is_some_and(Document::dirty) {
            self.pending = Some(pending);
        } else {
            self.perform(pending, ctx);
        }
    }
    fn perform(&mut self, pending: Pending, ctx: &egui::Context) {
        match pending {
            Pending::Open(path) => self.open(path),
            Pending::Close => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
    /// Sizes the window to the image, leaving maximized and fullscreen windows alone.
    ///
    /// In the seamless view the window wraps the image at 100 %, growing or shrinking, and an
    /// image larger than [`MONITOR_SHARE`] of the monitor is scaled down to fit there, keeping its
    /// aspect ratio, so the image fills the window without bars. This happens for the first image
    /// and, unless [`ViewOptions::resize_window`] is off, for every image opened after it.
    /// Without the seamless view only a fresh window shrinks to show the image with a margin.
    /// The window never goes below the configured [`config::Window::min_size`].
    fn fit_window(&mut self, ctx: &egui::Context, window: Vec2) {
        if !self.fit_window || !self.canvas.is_positive() {
            return;
        }
        self.fit_window = false;
        let Some(doc) = &self.doc else { return };
        let viewport = ctx.input(|i| i.viewport().clone());
        if viewport.maximized == Some(true) || viewport.fullscreen == Some(true) {
            return;
        }
        let (w, h) = doc.pixels.image.dimensions();
        let image = Vec2::new(w as f32, h as f32) / ctx.pixels_per_point();
        let chrome = window - self.canvas.size();
        let target = if self.view.seamless {
            let decorations = match (viewport.outer_rect, viewport.inner_rect) {
                (Some(outer), Some(inner)) => outer.size() - inner.size(),
                _ => Vec2::ZERO,
            };
            let screen = viewport
                .monitor_size
                .map_or(window, |monitor| monitor * MONITOR_SHARE - decorations);
            let room = screen - chrome;
            let scale = (room.x / image.x).min(room.y / image.y).min(1.);
            (image * scale + chrome).max(self.window.min_size())
        } else {
            let margin = self.view.fit_margin();
            (image + margin + chrome)
                .min(window)
                .max(self.window.min_size())
        };
        if target != window {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target));
        }
    }

    fn refresh_texture(&mut self, _ctx: &egui::Context) {
        self.tiles.clear();
        self.camera = None;
        self.start = None;
        self.end = None;
        self.picker.reset_sample();
    }
    fn events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.backend.events.try_recv() {
            match event {
                Event::Preview(id, color) if id == self.id && self.loading => {
                    self.preview = Some(ctx.load_texture(
                        "opening-preview",
                        color,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                Event::Animation(id, result) if id == self.id => match result {
                    Ok(frames) => self.animation = Some(animation::Player::new(frames)),
                    // A broken or oversized animation still shows its first frame.
                    Err(e) => {
                        if let Some(doc) = &mut self.doc {
                            doc.metadata.warning.get_or_insert(e);
                        }
                    }
                },
                Event::Loaded(id, path, result) if id == self.id => {
                    self.loading = false;
                    match result {
                        Ok(loaded) => {
                            let spherical =
                                loaded.metadata.lenses.is_some() && self.tool == Tool::View;
                            self.fit_window = std::mem::take(&mut self.first_image)
                                || (self.view.seamless && self.view.resize_window);
                            let closed = self.palette_closed;
                            self.retro = loaded
                                .indexed
                                .map(|source| retro::Page::new(source, !closed));
                            self.doc = Some(Document::new(path, loaded.pixels, loaded.metadata));
                            self.refresh_texture(ctx);
                            if spherical {
                                self.camera = Some(Default::default());
                            }
                            self.fit = true;
                            self.pan = Vec2::ZERO;
                            self.status = "".into();
                        }
                        Err(e) => {
                            self.error = Some(e);
                            self.preview = None;
                            self.status = "Could not open image".into();
                        }
                    }
                }
                Event::Catalog(id, result) if id == self.scan_id => {
                    self.scanning = false;
                    match result {
                        Ok(files) => self.files = files,
                        Err(e) => self.error = Some(format!("Folder navigation unavailable: {e}")),
                    }
                }
                Event::Edited(id, result) if id == self.id => {
                    self.editing = false;
                    match result {
                        Ok(pixels) => {
                            if let Some(doc) = &mut self.doc {
                                doc.edit(pixels);
                            }
                            self.refresh_texture(ctx);
                            self.status = "Edited · original file untouched".into();
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                Event::Saved(id, revision, path, result) => {
                    self.saving = false;
                    match result {
                        Ok(()) => {
                            if id == self.id
                                && let Some(doc) = &mut self.doc
                            {
                                doc.mark_saved(revision);
                            }
                            self.status = format!("Saved {}", path.display());
                            self.export = false;
                            if self.exit_after_save {
                                self.exit_after_save = false;
                                if let Some(pending) = self.pending.take() {
                                    self.perform(pending, ctx);
                                }
                            }
                        }
                        Err(e) => {
                            self.error = Some(e);
                            self.exit_after_save = false;
                        }
                    }
                }
                Event::OpenDialog(path) => {
                    self.dialog = false;
                    if let Some(path) = path {
                        self.request(Pending::Open(path), ctx);
                    }
                }
                Event::Deleted(path, removal, result) => self.deleted(path, removal, result),
                Event::SaveDialog(result) => {
                    self.dialog = false;
                    match result {
                        Ok(Some((path, exists))) => {
                            if exists {
                                self.export_target = Some(path);
                            } else {
                                self.save_to(path, false);
                            }
                        }
                        Ok(None) => self.exit_after_save = false,
                        Err(e) => {
                            self.error = Some(e);
                            self.exit_after_save = false;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    /// Shows the open command palette and runs the action picked in it.
    fn command_palette(&mut self, ctx: &egui::Context) {
        let Some(mut palette) = self.commands.take() else {
            return;
        };
        let outcome = commands::show(
            ctx,
            &mut palette,
            &self.recent,
            &|action| self.view.menu_label(action),
            &|action| self.shortcut(action),
        );
        match outcome {
            commands::Outcome::Open => self.commands = Some(palette),
            commands::Outcome::Close => {}
            commands::Outcome::Run(action) => {
                commands::remember(&mut self.recent, action);
                if action != Action::Interface || !self.blocked() {
                    self.action(action, ctx);
                }
            }
        }
    }
    /// Stretches the image's tonal range over the full scale as one edit, like Auto in Curves.
    fn auto_contrast(&mut self) {
        let Some(doc) = &self.doc else { return };
        let space = voir::curves::Space::Srgb;
        let bins = voir::curves::histogram(&doc.pixels.image, space);
        let curves = voir::curves::Curves::auto(space, &bins);
        if curves.is_identity() {
            self.status = "The image already spans the full tonal range".into();
            return;
        }

        self.edit(Edit::Curves(std::sync::Arc::new(curves.compile())));
    }
    fn edit(&mut self, op: Edit) {
        if !self.editable() {
            return;
        }
        let doc = self.doc.as_ref().unwrap();
        self.editing = true;
        self.status = "Processing…".into();
        self.backend.edit(self.id, doc.pixels.clone(), op);
    }
    fn save_to(&mut self, path: PathBuf, overwrite: bool) {
        if let Some(doc) = &self.doc {
            self.saving = true;
            self.backend.save(SaveJob {
                id: self.id,
                revision: doc.revision,
                path,
                pixels: doc.pixels.clone(),
                codec: self.output_codec(),
                options: voir::codecs::ExportOptions {
                    quality: self.quality,
                    optimize: self.optimize,
                },
                overwrite,
            });
        }
    }
    fn navigate(&mut self, delta: isize, ctx: &egui::Context) {
        if let Some(next) = self
            .selected
            .as_ref()
            .and_then(|p| voir::catalog::neighbor(&self.files, p, delta))
        {
            self.request(Pending::Open(self.files[next].clone()), ctx);
        }
    }
    /// Applies a finished delete job: the image stays open, unsaved, so it can still be saved.
    fn deleted(&mut self, path: PathBuf, removal: Removal, result: Result<(), String>) {
        self.deleting = false;
        match (result, removal) {
            (Ok(()), _) => {
                if let Some(doc) = self.doc.as_mut().filter(|doc| doc.path == path) {
                    doc.mark_deleted();
                }

                if let Ok(index) = self.files.binary_search(&path) {
                    self.files.remove(index);
                }

                self.status = match removal {
                    Removal::Trash => "Moved to trash · still open, save to keep it",
                    Removal::Permanent => "Deleted · still open, save to keep it",
                }
                .into();
            }
            (Err(e), Removal::Trash) => self.delete = Some(Deletion::TrashFailed(path, e)),
            (Err(e), Removal::Permanent) => self.error = Some(format!("Could not delete: {e}")),
        }
    }
    fn action(&mut self, action: Action, ctx: &egui::Context) {
        if action == Action::Close {
            if egui::Popup::is_any_open(ctx) {
                egui::Popup::close_all(ctx);
                self.menu = None;
                return;
            }
            if self.pending.is_some() {
                self.pending = None;
                self.exit_after_save = false;
                return;
            }
            if self.delete.take().is_some() || self.rename.take().is_some() {
                return;
            }
            if self.settings
                || self.export
                || self.resize
                || self.adjustments
                || self.curves.is_some()
                || self.about.is_some()
            {
                self.curves = None;
                self.about = None;
                self.adjustments = false;
                self.settings = false;
                self.export = false;
                self.resize = false;
                self.capture = None;
                return;
            }
            if self.tool != Tool::View {
                self.set_tool(Tool::View);
                return;
            }
            self.request(Pending::Close, ctx);
            return;
        }
        if self.blocked() {
            return;
        }
        match action {
            Action::Open => {
                self.dialog = true;
                self.backend.open_dialog();
            }
            Action::Export if self.doc.is_some() => self.export = true,
            Action::Delete => {
                if let Some(doc) = &self.doc {
                    self.delete = Some(Deletion::Confirm(doc.path.clone()));
                }
            }
            Action::Rename => {
                if let Some(doc) = &self.doc {
                    self.rename = Some(rename::Dialog::new(doc.path.clone()));
                }
            }
            Action::Previous => self.navigate(-1, ctx),
            Action::Next => self.navigate(1, ctx),
            Action::Grayscale => self.edit(Edit::Grayscale),
            Action::Invert => self.edit(Edit::Invert),
            Action::Adjust => self.adjustments = true,
            Action::Palette => {
                if let Some(page) = &mut self.retro {
                    let shown = page.open && !self.metadata;
                    page.open = !shown;
                    self.palette_closed = shown;
                    if page.open {
                        self.metadata = false;
                    }
                }
            }
            Action::CommandPalette => {
                self.menu = None;
                self.commands = match self.commands {
                    Some(_) => None,
                    None => Some(commands::Palette::new()),
                };
            }
            Action::Curves if self.doc.is_some() => {
                self.curves.get_or_insert_with(curves::Dialog::new);
            }
            Action::AutoContrast => self.auto_contrast(),
            Action::FlipH => self.edit(Edit::FlipH),
            Action::FlipV => self.edit(Edit::FlipV),
            Action::Left => self.edit(Edit::Left),
            Action::Right => self.edit(Edit::Right),
            Action::Crop => self.set_tool(Tool::Crop),
            Action::Ruler => self.set_tool(Tool::Ruler),
            Action::Picker => self.set_tool(Tool::Picker),
            Action::Histogram => self.histogram = !self.histogram,
            Action::Overview | Action::Exif => {
                self.metadata = true;
                self.details.page = if action == Action::Overview {
                    inspector::Page::Overview
                } else {
                    inspector::Page::Exif
                };
            }
            Action::Panorama => {
                if self.camera.is_some() {
                    self.camera = None;
                } else if self
                    .doc
                    .as_ref()
                    .is_some_and(|doc| doc.revision == 0 && doc.metadata.lenses.is_some())
                {
                    self.set_tool(Tool::View);
                    self.camera = Some(Default::default());
                }
            }
            Action::Minimap => self.view.minimap = !self.view.minimap,
            Action::Checkerboard => self.view.checkerboard = !self.view.checkerboard,
            Action::PixelGrid => self.view.pixel_grid = !self.view.pixel_grid,
            Action::Transparent => self.view.transparent = !self.view.transparent,
            Action::Seamless => {
                self.view.seamless = !self.view.seamless;
                self.fit_window = self.view.seamless;
            }
            Action::ResizeWindow => {
                self.view.resize_window = !self.view.resize_window;
                self.fit_window = self.view.seamless && self.view.resize_window;
            }
            Action::ChannelTint => self.view.tint_channel = !self.view.tint_channel,
            _ if let Some(channel) = action.channel() => self.view.channel = channel,
            Action::Resize if self.editable() => {
                let size = self.doc.as_ref().unwrap().pixels.image.dimensions();
                self.resize_width = size.0 as f32;
                self.resize_height = size.1 as f32;
                self.resize_percent = false;
                self.resize = true;
            }
            Action::Fit => {
                if let Some(camera) = &mut self.camera {
                    *camera = Default::default();
                }
                self.fit = true;
                self.pan = Vec2::ZERO;
            }
            Action::Actual => {
                self.camera = None;
                self.fit = false;
                self.zoom = 1.0;
                self.pan = Vec2::ZERO;
            }
            Action::Undo | Action::Redo if self.editable() => {
                let doc = self.doc.as_mut().unwrap();
                let changed = if action == Action::Undo {
                    doc.undo()
                } else {
                    doc.redo()
                };
                if changed {
                    self.refresh_texture(ctx);
                }
            }
            Action::Fullscreen => {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
            }
            Action::Interface => self.toggle_menu(ctx),
            Action::Settings => self.settings = !self.settings,
            Action::About => {
                self.about = match self.about {
                    Some(_) => None,
                    None => Some(about::About::default()),
                };
            }
            _ => {}
        }
    }
    fn set_tool(&mut self, tool: Tool) {
        self.tool = if self.tool == tool { Tool::View } else { tool };
        self.camera = None;
        self.rulers.cancel_drag();
        self.picker.reset_sample();
        self.start = None;
        self.end = None;
    }
    fn shortcut(&self, action: Action) -> String {
        self.bindings
            .iter()
            .find(|b| b.action == action)
            .map(Binding::text)
            .unwrap_or_default()
    }
    fn menu_item(&mut self, ui: &mut egui::Ui, action: Action) {
        if ui
            .add(
                egui::Button::new(self.view.menu_label(action))
                    .shortcut_text(self.shortcut(action)),
            )
            .clicked()
        {
            self.action(action, ui.ctx());
            ui.close();
        }
    }
    fn menus(&mut self, ui: &mut egui::Ui) {
        for (label, _, entries) in shortcuts::MENUS {
            ui.menu_button(*label, |ui| {
                scroll_menu(ui, |ui| {
                    for entry in *entries {
                        match entry {
                            Entry::Item(action) => self.menu_item(ui, *action),
                            Entry::Submenu(title, actions) => {
                                ui.menu_button(*title, |ui| {
                                    for action in *actions {
                                        self.menu_item(ui, *action);
                                    }
                                });
                            }
                        }
                    }
                });
            });
        }
    }
    fn toggle_menu(&mut self, ctx: &egui::Context) {
        egui::Popup::close_all(ctx);
        ctx.memory_mut(|m| m.stop_text_input());
        self.menu = self.menu.is_none().then(Menu::default);
    }

    fn menu_input(&mut self, ctx: &egui::Context) -> bool {
        if self.dialog
            || self.pending.is_some()
            || self.export_target.is_some()
            || self.delete.is_some()
            || self.rename.is_some()
            || self.export
            || self.resize
            || self.settings
            || self.adjustments
        {
            self.alt_pending = false;
            self.alt_held = false;
            return false;
        }
        let (alt, focused, keys) = ctx.input(|i| {
            let keys = i
                .events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        repeat,
                        ..
                    } => Some((*key, *modifiers, *repeat)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            (i.modifiers.alt, i.focused, keys)
        });
        if !focused {
            self.alt_pending = false;
            self.alt_held = false;
            return false;
        }
        if !cfg!(target_os = "macos") {
            if alt && !ctx.input(|i| i.modifiers.ctrl || i.modifiers.shift || i.modifiers.command) {
                if !self.alt_held {
                    self.alt_pending = true;
                }
            } else if alt {
                self.alt_pending = false;
            }
            self.alt_held = alt;
            if keys.iter().any(|(_, m, _)| m.alt) || ctx.input(|i| i.pointer.any_pressed()) {
                self.alt_pending = false;
            }
            if !alt && std::mem::take(&mut self.alt_pending) {
                self.toggle_menu(ctx);
            }
        }
        let mut handled = false;
        for (key, modifiers, repeat) in keys {
            let toggle = self
                .bindings
                .iter()
                .any(|b| b.action == Action::Interface && b.matches(key, modifiers));
            let mnemonic = !cfg!(target_os = "macos")
                && (modifiers.alt || self.menu.as_ref().is_some_and(|m| m.row.is_none()))
                && !modifiers.ctrl
                && !modifiers.command
                && !modifiers.shift;
            if toggle && (key == egui::Key::Tab || !ctx.egui_wants_keyboard_input()) {
                if !repeat {
                    self.toggle_menu(ctx);
                }
            } else if mnemonic
                && let Some(root) = shortcuts::MENUS.iter().position(|(_, k, _)| *k == key)
            {
                ctx.memory_mut(|m| m.stop_text_input());
                self.menu = Some(Menu {
                    root,
                    row: Some(0),
                    sub: None,
                });
            } else if let Some(menu) = &mut self.menu
                && !modifiers.any()
            {
                use egui::Key::*;
                let entries = shortcuts::MENUS[menu.root].2;
                let submenu = menu.row.and_then(|row| match entries[row] {
                    Entry::Submenu(_, actions) => Some(actions),
                    Entry::Item(_) => None,
                });
                match key {
                    ArrowRight if menu.sub.is_none() && submenu.is_some() => menu.sub = Some(0),
                    ArrowLeft if menu.sub.is_some() => menu.sub = None,
                    ArrowLeft | ArrowRight => {
                        menu.sub = None;
                        let count = shortcuts::MENUS.len();
                        menu.root =
                            (menu.root + if key == ArrowRight { 1 } else { count - 1 }) % count;
                        menu.row = menu.row.map(|_| 0);
                    }
                    ArrowUp | ArrowDown => {
                        if let (Some(sub), Some(actions)) = (&mut menu.sub, submenu) {
                            *sub = step(*sub, actions.len(), key == ArrowDown);
                        } else {
                            let count = entries.len();
                            menu.row = Some(match menu.row {
                                Some(row) => step(row, count, key == ArrowDown),
                                None if key == ArrowDown => 0,
                                None => count - 1,
                            });
                        }
                    }
                    Enter | Space => {
                        let chosen = match (menu.row, menu.sub, submenu) {
                            (Some(_), Some(sub), Some(actions)) => Some(actions[sub]),
                            (Some(_), None, Some(_)) => {
                                menu.sub = Some(0);
                                None
                            }
                            (Some(row), _, None) => match entries[row] {
                                Entry::Item(action) => Some(action),
                                Entry::Submenu(..) => None,
                            },
                            (None, ..) => {
                                menu.row = Some(0);
                                None
                            }
                        };
                        if let Some(action) = chosen {
                            self.menu = None;
                            if action != Action::Interface {
                                self.action(action, ctx);
                            }
                        }
                    }
                    Escape => self.menu = None,
                    _ => continue,
                }
            } else {
                continue;
            }
            // egui schedules Tab/arrow focus traversal before App::ui gets the event.
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            ctx.input_mut(|i| {
                i.consume_key(modifiers, key);
            });
            handled = true;
        }
        handled
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let Some(menu) = &mut self.menu else { return };
        let mut selected = None;
        let mut dismiss = false;
        let panel = egui::Panel::top("standard-menu")
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(25, 28, 32))
                    .inner_margin(egui::Margin::symmetric(10, 5)),
            )
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let moved = ui.input(|i| i.pointer.delta() != Vec2::ZERO);
                    let mut roots = vec![];
                    for (index, (name, _, _)) in shortcuts::MENUS.iter().enumerate() {
                        let active = index == menu.root;
                        let button = egui::Button::new(RichText::new(*name).color(if active {
                            ACCENT
                        } else {
                            Color32::LIGHT_GRAY
                        }))
                        .frame_when_inactive(active);
                        let response = ui.add(button);
                        if response.clicked() {
                            if active && menu.row.is_some() {
                                dismiss = true;
                            } else {
                                menu.root = index;
                                menu.row = Some(0);
                                menu.sub = None;
                            }
                        } else if moved && response.hovered() && menu.row.is_some() && !active {
                            menu.root = index;
                            menu.row = Some(0);
                            menu.sub = None;
                        }
                        roots.push(response);
                    }
                    let sub = &mut menu.sub;
                    let shortcut = |action: Action| {
                        self.bindings
                            .iter()
                            .find(|b| b.action == action)
                            .map(Binding::text)
                            .unwrap_or_default()
                    };
                    if let Some(row) = &mut menu.row {
                        let mut open = true;
                        egui::Popup::menu(&roots[menu.root])
                            .open_bool(&mut open)
                            .show(|ui| {
                                ui.set_min_width(248.0);
                                ui.spacing_mut().button_padding = egui::vec2(12., 8.);
                                let stepped = ui.input(|i| {
                                    i.key_pressed(egui::Key::ArrowUp)
                                        || i.key_pressed(egui::Key::ArrowDown)
                                });
                                scroll_menu(ui, |ui| {
                                    for (i, entry) in
                                        shortcuts::MENUS[menu.root].2.iter().enumerate()
                                    {
                                        let (label, keys) = match entry {
                                            Entry::Item(action) => {
                                                (self.view.menu_label(*action), shortcut(*action))
                                            }
                                            Entry::Submenu(title, _) => {
                                                (format!("     {title}"), "›".to_owned())
                                            }
                                        };
                                        let item = ui.add(
                                            egui::Button::new(label)
                                                .shortcut_text(keys)
                                                .selected(*row == i),
                                        );
                                        if item.hovered() && moved && *row != i {
                                            *row = i;
                                            *sub = None;
                                        }
                                        if stepped && *row == i {
                                            item.scroll_to_me(None);
                                        }
                                        match entry {
                                            Entry::Item(action) => {
                                                if item.clicked() {
                                                    selected = Some(*action);
                                                }
                                            }
                                            Entry::Submenu(_, actions) => {
                                                if (item.clicked() || (item.hovered() && moved))
                                                    && sub.is_none()
                                                {
                                                    *sub = Some(0);
                                                }
                                                if *row == i
                                                    && let Some(current) = sub
                                                {
                                                    selected = selected.or(submenu_popup(
                                                        &item, actions, current, moved, &self.view,
                                                        &shortcut,
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                });
                            });
                        dismiss |= !open;
                    }
                });
            });
        if dismiss
            || selected.is_some()
            || (menu.row.is_none() && panel.response.clicked_elsewhere())
        {
            self.menu = None;
        }
        if let Some(action) = selected
            && action != Action::Interface
        {
            self.action(action, ui.ctx());
        }
    }
    fn footer(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(25, 28, 32))
                    .inner_margin(egui::Margin::symmetric(16, 8)),
            )
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    if self.loading || self.editing || self.saving || self.scanning {
                        ui.spinner();
                    }
                    if let Some(doc) = &self.doc {
                        let (w, h) = doc.pixels.image.dimensions();
                        ui.label(RichText::new(format!("{w} × {h}")).monospace());
                        ui.separator();
                        ui.label(
                            RichText::new(if let Some(camera) = &self.camera {
                                format!("{:.0}° FOV", camera.degrees())
                            } else {
                                let ppp = ui.ctx().pixels_per_point();
                                format!("{:.0}%", navigation::snap(self.zoom, ppp) * 100.0)
                            })
                            .monospace()
                            .color(ACCENT),
                        );
                        if doc.dirty() {
                            ui.label(RichText::new("● edited").color(ACCENT));
                        }

                        if self.view.channel != voir::tiles::Channel::Composite {
                            ui.separator();
                            ui.label(
                                RichText::new(format!("Viewing {}", self.view.channel.label()))
                                    .color(ACCENT),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("A little less interface. A lot more image.")
                                .color(MUTED),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Next").on_hover_text("Next image").clicked() {
                            self.navigate(1, ui.ctx());
                        }
                        let index = self
                            .selected
                            .as_ref()
                            .and_then(|p| self.files.binary_search(p).ok());
                        ui.label(
                            RichText::new(index.map_or_else(
                                || {
                                    if self.scanning {
                                        "listing…".into()
                                    } else {
                                        "—".into()
                                    }
                                },
                                |i| format!("{} / {}", i + 1, self.files.len()),
                            ))
                            .monospace()
                            .color(MUTED),
                        );
                        if ui
                            .button("Previous")
                            .on_hover_text("Previous image")
                            .clicked()
                        {
                            self.navigate(-1, ui.ctx());
                        }
                        if ui.button("Fit").clicked() {
                            self.action(Action::Fit, ui.ctx());
                        }
                        if ui.button("1:1").clicked() {
                            self.action(Action::Actual, ui.ctx());
                        }
                    });
                });
            });
    }
    fn canvas(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show_inside(ui, |ui| {
                let area = ui.max_rect();
                self.canvas = area;
                if self.doc.is_none() && self.loading {
                    if let Some(texture) = &self.preview {
                        let size = texture.size_vec2();
                        let rect = Rect::from_center_size(
                            area.center(),
                            size * navigation::fit(area, size, self.view.fit_margin()),
                        );
                        ui.painter().image(
                            texture.id(),
                            rect,
                            Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(1.)),
                            Color32::WHITE,
                        );
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.spinner();
                        });
                    }
                    return;
                }
                if self.doc.is_none() {
                    ui.scope_builder(
                        egui::UiBuilder::new().max_rect(Rect::from_center_size(
                            area.center(),
                            Vec2::new(480.0, 260.0),
                        )),
                        |ui| {
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new("voir").size(76.0).strong().color(ACCENT));

                                ui.add_space(16.0);
                                if ui.button("Open an image  ↗").clicked() {
                                    self.action(Action::Open, ui.ctx());
                                }
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("or drop one anywhere · right-click for tools")
                                        .color(MUTED),
                                );
                                ui.add_space(18.0);
                                ui.label(
                                    RichText::new("Tab for menus · Ctrl+, for shortcuts")
                                        .small()
                                        .color(MUTED),
                                );
                                ui.label(RichText::new(VERSION).small().color(MUTED));
                            });
                        },
                    );
                    return;
                }
                let response = ui.allocate_rect(area, Sense::click_and_drag());
                response.context_menu(|ui| {
                    ui.set_min_width(220.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("voir").size(20.0).strong().color(ACCENT));
                        ui.label(RichText::new(VERSION).small().color(MUTED));
                    });
                    ui.separator();
                    self.menus(ui);
                });
                let doc = self.doc.as_ref().unwrap();
                if let (Some(camera), Some(lenses)) = (&mut self.camera, doc.metadata.lenses) {
                    if let Some(texture) = self
                        .tiles
                        .panorama(ui.ctx(), self.view.source(doc, self.id))
                    {
                        self.preview = None;
                        camera.show(ui, &response, texture, lenses);
                    } else {
                        ui.put(
                            Rect::from_center_size(area.center(), Vec2::splat(28.)),
                            egui::Spinner::new(),
                        );
                    }
                    let button = Rect::from_min_size(
                        area.left_bottom() + egui::vec2(14., -48.),
                        egui::vec2(155., 34.),
                    );
                    if ui
                        .put(
                            button,
                            egui::Button::new("360°  ·  Flat view")
                                .shortcut_text(self.shortcut(Action::Panorama))
                                .fill(Color32::from_black_alpha(185)),
                        )
                        .on_hover_text(
                            "Drag to look around · Wheel to zoom · Double-click to reset",
                        )
                        .clicked()
                    {
                        self.camera = None;
                    }
                    return;
                }
                let area = if self.tool == Tool::Ruler {
                    rulers::canvas(area)
                } else {
                    area
                };
                let size = Vec2::new(
                    doc.pixels.image.width() as f32,
                    doc.pixels.image.height() as f32,
                );
                if self.fit {
                    self.zoom = navigation::fit(area, size, self.view.fit_margin()).min(1.);
                }
                if response.hovered() && self.pending.is_none() && !self.loading {
                    let ((factor, scroll), pointer, delta, pan_key) = ui.input(|i| {
                        (
                            navigation::motion(i, area),
                            i.pointer.hover_pos(),
                            i.pointer.delta(),
                            i.key_down(egui::Key::Space)
                                || i.pointer.button_down(egui::PointerButton::Middle),
                        )
                    });
                    if factor != 1. {
                        // The raw zoom accumulates small steps; the view shows it snapped.
                        let ppp = ui.ctx().pixels_per_point();
                        let old = navigation::snap(self.zoom, ppp);
                        self.zoom = (self.zoom * factor).clamp(0.001, 128.);
                        let new = navigation::snap(self.zoom, ppp);
                        self.fit = false;
                        if let Some(pointer) = pointer {
                            self.pan += (pointer - area.center() - self.pan) * (1. - new / old);
                        }
                    }
                    if scroll != Vec2::ZERO {
                        self.pan += scroll;
                        self.fit = false;
                    }
                    if pan_key {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        if ui.input(|i| i.pointer.any_down()) {
                            self.pan += delta;
                            self.fit = false;
                        }
                    }
                }
                let ppp = ui.ctx().pixels_per_point();
                let zoom = navigation::snap(self.zoom, ppp);
                let image_rect = navigation::image_rect(area.center() + self.pan, size, zoom, ppp);
                let painter = ui.painter_at(area);
                let visible = image_rect.intersect(area);
                let full = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(1.));
                // Frames show the file as loaded, so an edit, or a single-channel view, stops them.
                let revision = doc.revision;
                let channel = self.view.channel;
                let player = self
                    .animation
                    .as_mut()
                    .filter(|_| revision == 0 && channel == voir::tiles::Channel::Composite);
                let alpha = doc.pixels.has_alpha || player.as_ref().is_some_and(|p| p.has_alpha());
                let animated = player.and_then(|p| p.overlay(ui.ctx()));
                // A restrained checkerboard communicates alpha without stealing attention.
                if self.view.checkerboard && alpha && visible.is_positive() {
                    navigation::checkerboard(&painter, visible);
                }
                // A frame replaces the still image, whose tiles still build for the minimap.
                let still = if animated.is_some() {
                    painter.with_clip_rect(Rect::NOTHING)
                } else {
                    painter.clone()
                };
                self.tiles.paint(
                    ui.ctx(),
                    &still,
                    image_rect,
                    area,
                    self.view.source(doc, self.id),
                );
                if self.tiles.overview().is_some() {
                    self.preview = None;
                } else if let Some(texture) = &self.preview {
                    still.image(texture.id(), image_rect, full, Color32::WHITE);
                }
                if let Some(frame) = animated {
                    painter.image(frame, image_rect, full, Color32::WHITE);
                }
                // Previews cover the tiles, so dragging or animating never invalidates them.
                let cycling = self
                    .retro
                    .as_mut()
                    .and_then(|page| page.overlay(ui.ctx(), revision));
                if let Some(preview) = self
                    .curves
                    .as_ref()
                    .and_then(curves::Dialog::preview)
                    .or(cycling)
                {
                    painter.rect_filled(visible, 0, Color32::from_gray(37));
                    painter.image(preview, image_rect, full, Color32::WHITE);
                }
                // Above previews, below tool overlays such as guides and the crop frame.
                if self.view.pixel_grid {
                    navigation::pixel_grid(&painter, image_rect, area, zoom, ppp);
                }
                let to_pixel = |p: Pos2| {
                    Pos2::new(
                        ((p.x - image_rect.min.x) / zoom).clamp(0.0, size.x),
                        ((p.y - image_rect.min.y) / zoom).clamp(0.0, size.y),
                    )
                };
                let from_pixel = |p: Pos2| image_rect.min + p.to_vec2() * zoom;
                let panning = ui.input(|i| {
                    i.key_down(egui::Key::Space)
                        || i.pointer.button_down(egui::PointerButton::Middle)
                });
                let interactive = self.editable() && !panning;
                let guiding = self.tool == Tool::Ruler
                    && self
                        .rulers
                        .show(ui, &response, image_rect, zoom, interactive);
                if matches!(self.tool, Tool::Ruler | Tool::Crop)
                    && interactive
                    && !guiding
                    && (response.hovered() || response.dragged())
                {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                    if response.drag_started_by(egui::PointerButton::Primary)
                        && let Some(p) = ui
                            .input(|i| i.pointer.press_origin())
                            .filter(|p| visible.contains(*p))
                    {
                        self.start = Some(to_pixel(p));
                        self.end = self.start;
                    }
                    if response.dragged_by(egui::PointerButton::Primary)
                        && self.start.is_some()
                        && let Some(p) = response.interact_pointer_pos()
                    {
                        self.end = Some(to_pixel(p));
                    }
                }
                if let (Some(a), Some(b)) = (self.start, self.end) {
                    match self.tool {
                        Tool::Crop => {
                            painter.rect_stroke(
                                Rect::from_two_pos(from_pixel(a), from_pixel(b)),
                                0,
                                Stroke::new(1.5_f32, ACCENT),
                                egui::StrokeKind::Inside,
                            );
                        }
                        Tool::Ruler => {
                            painter.line_segment(
                                [from_pixel(a), from_pixel(b)],
                                Stroke::new(1.5_f32, ACCENT),
                            );
                            let d = b - a;
                            rulers::label(
                                &painter,
                                from_pixel(b),
                                format!(
                                    "{:.1} px · {:.1}°   Δx {:.0}  Δy {:.0}",
                                    d.length(),
                                    d.y.atan2(d.x).to_degrees(),
                                    d.x,
                                    d.y
                                ),
                                ACCENT,
                            );
                        }
                        _ => {}
                    }
                }
                if self.view.minimap
                    && let Some(texture) = self.tiles.overview()
                    && let Some(pan) = navigation::minimap(ui, area, image_rect, texture)
                {
                    self.pan = pan;
                    self.fit = false;
                    ui.ctx().request_repaint();
                }
                if self.histogram {
                    histogram::overlay(
                        ui,
                        area,
                        &mut self.histogram_cache,
                        self.id,
                        doc,
                        self.view.channel,
                    );
                }
                if self.picker.canvas(
                    ui,
                    &response,
                    &doc.pixels.image,
                    image_rect,
                    interactive && self.tool == Tool::Picker,
                ) {
                    self.status = "Color saved and copied".into();
                }
            });
    }
    fn windows(&mut self, ctx: &egui::Context) {
        if self.adjustments {
            let mut open = true;
            egui::Window::new("Brightness / contrast")
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.add(egui::Slider::new(&mut self.brightness, -100..=100).text("Brightness"));
                    ui.add(egui::Slider::new(&mut self.contrast, -100.0..=100.0).text("Contrast"));
                    ui.add_enabled_ui(self.editable(), |ui| {
                        if ui.button("Apply brightness").clicked() {
                            self.edit(Edit::Brightness(self.brightness));
                            self.brightness = 0;
                        }
                        if ui.button("Apply contrast").clicked() {
                            self.edit(Edit::Contrast(self.contrast));
                            self.contrast = 0.0;
                        }
                    });
                });
            self.adjustments = open;
        }
        if self.resize {
            let mut open = true;
            egui::Window::new("Resize image")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    let Some(doc) = &self.doc else {
                        return;
                    };
                    let (w, h) = doc.pixels.image.dimensions();
                    let aspect = w as f32 / h as f32;
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(!self.resize_percent, "Pixels")
                            .clicked()
                            && self.resize_percent
                        {
                            self.resize_width *= w as f32 / 100.0;
                            self.resize_height *= h as f32 / 100.0;
                            self.resize_percent = false;
                        }
                        if ui
                            .selectable_label(self.resize_percent, "Percentage")
                            .clicked()
                            && !self.resize_percent
                        {
                            self.resize_width *= 100.0 / w as f32;
                            self.resize_height *= 100.0 / h as f32;
                            self.resize_percent = true;
                        }
                    });
                    let max = if self.resize_percent {
                        10000.0
                    } else {
                        131072.0
                    };
                    ui.horizontal(|ui| {
                        ui.label("Width");
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.resize_width)
                                    .range(0.01..=max)
                                    .speed(1.0),
                            )
                            .changed()
                            && self.lock_aspect
                        {
                            self.resize_height = if self.resize_percent {
                                self.resize_width
                            } else {
                                self.resize_width / aspect
                            };
                        }
                        ui.label("Height");
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.resize_height)
                                    .range(0.01..=max)
                                    .speed(1.0),
                            )
                            .changed()
                            && self.lock_aspect
                        {
                            self.resize_width = if self.resize_percent {
                                self.resize_height
                            } else {
                                self.resize_height * aspect
                            };
                        }
                    });
                    ui.checkbox(&mut self.lock_aspect, "Keep proportions");
                    let new_w = (self.resize_width
                        * if self.resize_percent {
                            w as f32 / 100.0
                        } else {
                            1.0
                        })
                    .round() as u32;
                    let new_h = (self.resize_height
                        * if self.resize_percent {
                            h as f32 / 100.0
                        } else {
                            1.0
                        })
                    .round() as u32;
                    ui.label(format!("{w} × {h} → {new_w} × {new_h} · Lanczos3"));
                    let valid = voir::imaging::validate_size(new_w, new_h);
                    if let Err(e) = &valid {
                        ui.colored_label(Color32::LIGHT_RED, e);
                    }
                    if ui
                        .add_enabled(
                            valid.is_ok() && self.editable(),
                            egui::Button::new("Resize"),
                        )
                        .clicked()
                    {
                        self.edit(Edit::Resize(new_w, new_h));
                        self.resize = false;
                    }
                });
            self.resize &= open;
        }
        if self.export {
            let mut open = true;
            egui::Window::new("Save as / convert").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                ui.label(RichText::new("A new file. Your choice of format.").size(17.0)); ui.add_space(10.0);
                ui.add_enabled_ui(!self.dialog && !self.saving && self.export_target.is_none(), |ui| {
                egui::ComboBox::from_label("Format").selected_text(self.output_codec().extension().to_uppercase()).show_ui(ui, |ui| {
                    for (index, codec) in self.backend.registry.codecs().iter().enumerate().filter(|(_, c)| c.encode.is_some()) { ui.selectable_value(&mut self.export_codec, index, codec.name); }
                });
                if self.output_codec().quality { ui.add(egui::Slider::new(&mut self.quality, 1..=100).text("Quality")); }
                if self.output_codec().optimize { ui.checkbox(&mut self.optimize, "Smaller file · slower encoding"); }
                });
                ui.label(RichText::new("Exports contain pixels only; source EXIF/ICC tags are not copied.\nJPEG flattens transparency onto white. GIF exports a still frame.").small().color(MUTED));
                if self.camera.is_some() {ui.label("Exports keep the flat lens layout.");}
                if self.saving { ui.spinner(); ui.label("Writing safely…"); }
                if ui.add_enabled(!self.saving && !self.dialog && self.export_target.is_none() && self.doc.is_some(), egui::Button::new(RichText::new("Choose destination  ↗").color(ACCENT))).clicked() {
                    let stem = self.doc.as_ref().and_then(|d| d.path.file_stem()).unwrap_or_default().to_string_lossy();
                    self.dialog = true;
                    self.backend.save_dialog(format!("{stem}.{}", self.output_codec().extension()), self.output_codec().extension());
                }
            });
            if !self.dialog && !self.saving {
                self.export &= open;
            }
        }
        if let Some(about) = &mut self.about
            && !about.show(ctx)
        {
            self.about = None;
        }
        if self.settings {
            let mut open = true;
            egui::Window::new("Keyboard shortcuts")
                .open(&mut open)
                .default_width(460.0)
                .show(ctx, |ui| {
                    ui.label("Click a binding, then press a key combination.");
                    ui.label(
                        RichText::new(
                            "Wheel to zoom · Shift for horizontal pan · Ctrl for vertical pan\nSpace + drag or middle-drag to pan",
                        )
                        .small()
                        .color(MUTED),
                    );
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(480.0)
                        .show(ui, |ui| {
                            egui::Grid::new("bindings")
                                .num_columns(2)
                                .spacing([24.0, 8.0])
                                .show(ui, |ui| {
                                    for (index, binding) in self.bindings.iter().enumerate() {
                                        ui.label(binding.action.label());
                                        let label = if self.capture == Some(index) {
                                            "Press a shortcut…".into()
                                        } else {
                                            binding.text()
                                        };
                                        if ui.button(label).clicked() {
                                            self.capture = Some(index);
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                    if ui.button("Reset defaults").clicked() {
                        self.bindings = shortcuts::defaults();
                        self.capture = None;
                    }
                });
            self.settings = open;
            if !open {
                self.capture = None;
            }
        }
        if self.pending.is_some()
            && !self.export
            && !self.saving
            && !self.editing
            && !self.dialog
            && self.export_target.is_none()
        {
            use egui::Key;
            let prompt = egui::Modal::new(egui::Id::new("unsaved")).show(ctx, |ui| {
                ui.heading("Keep your changes?");
                ui.label("The image has unsaved edits.");
                ui.horizontal(|ui| {
                    [
                        (Key::S, ui.button("Save as… (S)")),
                        (Key::D, ui.button("Discard (D)")),
                        (Key::C, ui.button("Cancel (C)")),
                    ]
                    .into_iter()
                    .find_map(|(key, button)| button.clicked().then_some(key))
                })
                .inner
            });
            // Ignore held keys and the keystroke that first opened the prompt.
            let choice = prompt.inner.or_else(|| {
                if !prompt.is_top_modal || prompt.any_popup_open {
                    return None;
                }
                ctx.input(|i| {
                    i.events.iter().find_map(|event| match event {
                        egui::Event::Key {
                            key: key @ (Key::S | Key::D | Key::C),
                            pressed: true,
                            repeat: false,
                            modifiers,
                            ..
                        } if modifiers.is_none() => Some(*key),
                        _ => None,
                    })
                })
            });
            match choice {
                Some(Key::S) => {
                    self.exit_after_save = true;
                    self.export = true;
                }
                Some(Key::D) => {
                    self.exit_after_save = false;
                    if let Some(pending) = self.pending.take() {
                        self.perform(pending, ctx);
                    }
                }
                Some(Key::C) => {
                    self.pending = None;
                    self.exit_after_save = false;
                }
                _ => {}
            }
        }
        self.deletion_prompt(ctx);
        self.rename_prompt(ctx);
        if self.export_target.is_some() {
            egui::Modal::new(egui::Id::new("overwrite")).show(ctx, |ui| {
                ui.heading("Replace existing file?");
                ui.label(self.export_target.as_ref().unwrap().display().to_string());
                ui.horizontal(|ui| {
                    if ui.button("Replace").clicked() {
                        let path = self.export_target.take().unwrap();
                        self.save_to(path, true);
                    }
                    if ui.button("Cancel").clicked() {
                        self.export_target = None;
                        self.exit_after_save = false;
                    }
                });
            });
        }
    }

    /// Shows the Rename dialog and renames the open file when it is confirmed.
    fn rename_prompt(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.rename else {
            return;
        };
        let to = match dialog.show(ctx) {
            rename::Outcome::Open => return,
            rename::Outcome::Cancel => {
                self.rename = None;
                return;
            }
            rename::Outcome::Rename(to) => to,
        };
        let from = dialog.path().to_path_buf();
        match rename::rename_no_clobber(&from, &to) {
            Ok(()) => {
                self.rename = None;
                self.renamed(&from, to);
            }
            Err(e) => dialog.fail(format!("Could not rename: {e}")),
        }
    }

    /// Points the open document, the selection and the folder list at the file's new name.
    fn renamed(&mut self, from: &Path, to: PathBuf) {
        if let Some(doc) = self.doc.as_mut().filter(|doc| doc.path == from) {
            doc.path = to.clone();
        }

        if self.selected.as_deref() == Some(from) {
            self.selected = Some(to.clone());
        }

        if let Ok(index) = self.files.binary_search_by(|p| p.as_path().cmp(from)) {
            self.files.remove(index);
            let at = self.files.binary_search(&to).unwrap_or_else(|gap| gap);
            self.files.insert(at, to.clone());
        }

        self.status = format!(
            "Renamed to {}",
            to.file_name().unwrap_or_default().to_string_lossy()
        );
    }

    /// Asks before deleting; Enter confirms, Escape cancels through [`Action::Close`].
    fn deletion_prompt(&mut self, ctx: &egui::Context) {
        let Some(deletion) = &self.delete else {
            return;
        };
        let (heading, path, detail, confirm, removal) = match deletion {
            Deletion::Confirm(path) => (
                "Move to trash?",
                path,
                None,
                "Move to trash (Enter)",
                Removal::Trash,
            ),
            Deletion::TrashFailed(path, reason) => (
                "Delete permanently?",
                path,
                Some(format!(
                    "The trash refused the file: {reason}\nThis cannot be undone."
                )),
                "Delete permanently (Enter)",
                Removal::Permanent,
            ),
        };
        let prompt = egui::Modal::new(egui::Id::new("delete")).show(ctx, |ui| {
            ui.heading(heading);
            ui.label(path.display().to_string());
            if let Some(detail) = &detail {
                ui.label(RichText::new(detail).color(MUTED));
            }

            ui.label("The image stays open, so you can still save it.");
            ui.horizontal(|ui| {
                let confirmed = ui.button(RichText::new(confirm).color(ACCENT)).clicked();
                let cancelled = ui.button("Cancel (Esc)").clicked();
                (confirmed, cancelled)
            })
            .inner
        });
        let (mut confirmed, cancelled) = prompt.inner;
        // Ignore a held Enter and any keystroke while another modal is on top.
        if prompt.is_top_modal && !prompt.any_popup_open {
            confirmed |= ctx.input(|i| {
                i.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Enter,
                            pressed: true,
                            repeat: false,
                            ..
                        }
                    )
                })
            });
        }

        if cancelled {
            self.delete = None;
        } else if confirmed {
            let path = path.clone();
            self.delete = None;
            self.deleting = true;
            self.backend.delete(path, removal);
        }
    }

    #[cfg(all(target_os = "linux", feature = "wayland-dnd"))]
    fn wayland_input(&mut self, input: &mut egui::RawInput, uris: std::io::Result<String>) {
        match uris.and_then(|list| dropped_path(&list)) {
            Ok(path) => input.dropped_files.push(egui::DroppedFile {
                path: Some(path),
                ..Default::default()
            }),
            Err(e) => self.error = Some(format!("Wayland file drop failed: {e}")),
        }
    }
}

#[cfg(all(target_os = "linux", feature = "wayland-dnd"))]
fn dropped_path(list: &str) -> std::io::Result<PathBuf> {
    let path = list
        .lines()
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .filter(|line| line.starts_with("file:/") && !line.contains(char::is_control))
        .and_then(|line| url::Url::parse(line).ok())
        .filter(|url| url.query().is_none() && url.fragment().is_none())
        .and_then(|url| url.to_file_path().ok())
        .filter(|p| p.is_absolute() && !p.as_os_str().as_encoded_bytes().contains(&0));
    path.ok_or_else(|| std::io::Error::other("Expected a local file URI"))
}

impl eframe::App for Voir {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        if self.view.transparent {
            [0.; 4]
        } else {
            Color32::from_rgb(13, 15, 18).to_normalized_gamma_f32()
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // A drop can arrive while the file manager still obscures the window.
        // eframe runs logic even on frames where it skips ui.
        self.events(ctx);
        if let Some(path) = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone())) {
            self.request(Pending::Open(path), ctx);
        }
    }

    #[cfg(all(target_os = "linux", feature = "wayland-dnd"))]
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        if let Some(uris) = self.wayland_dnd.as_ref().and_then(|dnd| dnd.take()) {
            self.wayland_input(input, uris);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.request(Pending::Close, &ctx);
        }
        #[cfg(target_os = "macos")]
        {
            self.native_menu.sync(&self.bindings);
            let actions: Vec<_> = self.native_menu.actions().collect();
            for action in actions {
                self.action(action, &ctx);
            }
        }
        self.command_palette(&ctx);
        let menu_handled =
            self.capture.is_none() && self.commands.is_none() && self.menu_input(&ctx);
        if let Some(index) = self.capture
            && self.pending.is_none()
        {
            if let Some((key, modifiers)) = ctx.input(|i| {
                i.events.iter().find_map(|e| {
                    if let egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } = e
                    {
                        Some((*key, *modifiers))
                    } else {
                        None
                    }
                })
            }) {
                if key != egui::Key::Escape {
                    // Swap collisions so every action remains reachable.
                    let old = self.bindings.get(index).cloned();
                    if let Some((_, other)) = self
                        .bindings
                        .iter_mut()
                        .enumerate()
                        .find(|(i, b)| *i != index && b.matches(key, modifiers))
                        && let Some(old) = old
                    {
                        other.key = old.key;
                        other.command = old.command;
                        other.shift = old.shift;
                        other.alt = old.alt;
                    }
                    if let Some(b) = self.bindings.get_mut(index) {
                        b.key = key.name().into();
                        b.command = modifiers.command;
                        b.shift = modifiers.shift;
                        b.alt = modifiers.alt;
                    }
                }
                self.capture = None;
            }
        } else if !menu_handled
            && let Some(action) = shortcuts::pressed(&ctx, &self.bindings)
            && (!ctx.egui_wants_keyboard_input()
                || (matches!(action, Action::Overview | Action::Exif)
                    && ctx.input(|i| i.modifiers.command)
                    && inspector::search_lost_focus(&ctx)))
            && action != Action::Interface
            && !(action == Action::Close && self.metadata && inspector::search_lost_focus(&ctx))
        {
            self.menu = None;
            self.action(action, &ctx);
        }
        let title = self.doc.as_ref().map_or_else(
            || "voir".into(),
            |d| {
                let (w, h) = d.pixels.image.dimensions();
                format!(
                    "{}{} ({w} × {h}) — voir",
                    if d.dirty() { "● " } else { "" },
                    d.path.file_name().unwrap_or_default().to_string_lossy()
                )
            },
        );
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        if self.menu.is_some() {
            self.footer(ui);
            self.menu_bar(ui);
        }
        if let Some(error) = &self.error.clone() {
            egui::Panel::top("error").show_inside(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(Color32::LIGHT_RED, error);
                    if ui.small_button("Dismiss").clicked() {
                        self.error = None;
                    }
                });
            });
        }
        let window = ui.max_rect().size();
        self.inspector(ui);
        self.canvas(ui);
        self.fit_window(&ctx, window);
        self.windows(&ctx);
    }
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let config = config::Config {
            view: self.view.clone(),
            window: self.window,
        };
        if let Err(e) = self.config.save(&config) {
            eprintln!("voir: could not save the configuration file: {e}");
        }
        eframe::set_value(storage, "shortcuts", &self.bindings);
        eframe::set_value(storage, "saved_colors", &self.picker.saved);
    }
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;
    fn app() -> (egui::Context, Voir) {
        let ctx = egui::Context::default();
        let app = Voir::new(
            &eframe::CreationContext::_new_kittest(ctx.clone()),
            None,
            crate::config::Store::open(None).0,
            crate::config::Loaded::Missing,
        );
        (ctx, app)
    }
    #[test]
    fn inspector_shortcuts_select_pages_and_view_toggles_are_independent() {
        use eframe::App;
        use egui::{Key, Modifiers};
        let (ctx, mut app) = app();
        let press = |app: &mut Voir, key, modifiers| {
            let input = egui::RawInput {
                modifiers,
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()));
        };
        press(&mut app, Key::E, Modifiers::COMMAND);
        assert!(app.metadata && app.details.page == inspector::Page::Exif);
        press(&mut app, Key::M, Modifiers::COMMAND);
        assert!(app.metadata && app.details.page == inspector::Page::Overview);
        assert!(app.view.minimap && app.view.checkerboard && !app.view.transparent);
        press(&mut app, Key::M, Modifiers::NONE);
        assert!(!app.view.minimap && app.metadata);
        press(&mut app, Key::T, Modifiers::NONE);
        assert!(app.view.checkerboard && app.view.transparent);
        press(&mut app, Key::B, Modifiers::NONE);
        assert!(!app.view.checkerboard && app.view.transparent);
        assert_eq!(app.clear_color(&egui::Visuals::dark())[3], 0.);
    }

    #[test]
    fn wheel_anchors_zoom_and_modifiers_only_pan() {
        use egui::{Event, Modifiers, vec2};
        let (ctx, mut app) = app();
        let pixels = voir::imaging::Pixels::new(image::RgbaImage::new(200, 200));
        app.doc = Some(Document::new(
            "test.png".into(),
            pixels.into(),
            Default::default(),
        ));
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let offset = vec2(45., 50.);
        let frame = |app: &mut Voir, events| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| app.canvas(ui));
        };
        let wheel = |modifiers| Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0., 1.),
            phase: egui::TouchPhase::Move,
            modifiers,
        };
        frame(
            &mut app,
            vec![Event::PointerMoved(screen.center() + offset)],
        );
        frame(&mut app, vec![wheel(Modifiers::NONE)]);
        assert!(app.zoom > 1. && !app.fit);
        // The point under the pointer stays put at the zoom actually shown.
        let shown = navigation::snap(app.zoom, ctx.pixels_per_point());
        assert!(((offset - app.pan) / shown - offset).length() < 0.001);
        let (zoom, pan) = (app.zoom, app.pan);
        frame(&mut app, vec![wheel(Modifiers::SHIFT)]);
        assert_eq!(app.pan, pan + vec2(40., 0.));
        frame(&mut app, vec![wheel(Modifiers::CTRL)]);
        frame(&mut app, vec![]);
        assert_eq!(app.pan, pan + Vec2::splat(40.));
        assert_eq!(app.zoom, zoom);
        frame(&mut app, vec![Event::Zoom(1.5)]);
        assert_eq!(app.zoom, zoom * 1.5);
        let pan = app.pan;
        frame(&mut app, vec![Event::Zoom(2.0)]);
        let before = navigation::snap(zoom * 1.5, ctx.pixels_per_point());
        let after = navigation::snap(app.zoom, ctx.pixels_per_point());
        assert!(after > before, "{before} -> {after}");
        let anchor = (offset - pan) / before;
        assert!(((offset - app.pan) / after - anchor).length() < 0.001);
    }

    #[cfg(all(target_os = "linux", feature = "wayland-dnd"))]
    #[test]
    fn wayland_drops_require_a_local_file_and_keep_the_first_path() {
        let list = "# Files\r\nfile://localhost/tmp/a%20b%23.png\r\nfile:///tmp/c.png\r\n";
        assert_eq!(dropped_path(list).unwrap(), PathBuf::from("/tmp/a b#.png"));
        for invalid in [
            "# no files",
            "https://example.com/image.png",
            "file://example.com/image.png",
            "file:relative.png",
            "file:///tmp/image%00.png",
        ] {
            assert!(dropped_path(invalid).is_err(), "{invalid}");
        }
    }

    #[cfg(all(target_os = "linux", feature = "wayland-dnd"))]
    #[test]
    fn wayland_drop_opens_a_png_even_when_eframe_skips_painting() {
        use eframe::App;
        let (ctx, mut app) = app();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("drop #1.png");
        image::RgbaImage::new(3, 2).save(&path).unwrap();
        let mut input = egui::RawInput::default();
        let uri = url::Url::from_file_path(&path).unwrap();
        app.wayland_input(&mut input, Ok(format!("# test\r\n{uri}\r\n")));
        let mut frame = eframe::Frame::_new_kittest();
        let _ = ctx.run_ui(input, |ui| app.logic(ui.ctx(), &mut frame));
        assert_eq!(app.selected.as_ref(), Some(&path));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while app.loading {
            assert!(std::time::Instant::now() < deadline, "image load timed out");
            app.events(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(app.doc.unwrap().pixels.image.dimensions(), (3, 2));
    }
    fn input(
        app: &mut Voir,
        ctx: &egui::Context,
        modifiers: egui::Modifiers,
        key: Option<egui::Key>,
    ) {
        let mut raw = egui::RawInput {
            modifiers,
            ..Default::default()
        };
        if let Some(key) = key {
            raw.events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            });
        }
        let _ = ctx.run_ui(raw, |ui| {
            app.menu_input(ui.ctx());
        });
    }
    #[test]
    fn keyboard_menu_opens_and_runs_submenu_entries() {
        use egui::{Key, Modifiers};
        let (ctx, mut app) = app();
        let none = Modifiers::NONE;
        input(&mut app, &ctx, Modifiers::ALT, Some(Key::C));
        let root = shortcuts::MENUS
            .iter()
            .position(|(title, _, _)| *title == "Channel")
            .unwrap();
        assert_eq!(
            app.menu.as_ref().map(|m| (m.root, m.row, m.sub)),
            Some((root, Some(0), None))
        );

        // Row 1 is the RGB submenu: Right opens it, Left closes it again.
        input(&mut app, &ctx, none, Some(Key::ArrowDown));
        input(&mut app, &ctx, none, Some(Key::ArrowRight));
        assert_eq!(app.menu.as_ref().and_then(|m| m.sub), Some(0));
        input(&mut app, &ctx, none, Some(Key::ArrowLeft));
        assert_eq!(
            app.menu.as_ref().map(|m| (m.root, m.sub)),
            Some((root, None))
        );

        // Enter opens it too; Down moves inside it, and Enter runs the entry.
        input(&mut app, &ctx, none, Some(Key::Enter));
        input(&mut app, &ctx, none, Some(Key::ArrowDown));
        input(&mut app, &ctx, none, Some(Key::Enter));
        assert!(app.menu.is_none());
        assert_eq!(app.view.channel, voir::tiles::Channel::Green);
    }

    #[test]
    fn default_canvas_is_clear_and_alt_menu_supports_keyboard_navigation() {
        let (ctx, mut app) = app();
        assert!(app.menu.is_none());
        input(&mut app, &ctx, egui::Modifiers::ALT, None);
        input(&mut app, &ctx, egui::Modifiers::NONE, None);
        assert_eq!(app.menu, Some(Menu::default()));
        input(
            &mut app,
            &ctx,
            egui::Modifiers::NONE,
            Some(egui::Key::ArrowRight),
        );
        input(
            &mut app,
            &ctx,
            egui::Modifiers::NONE,
            Some(egui::Key::ArrowDown),
        );
        assert_eq!(
            app.menu,
            Some(Menu {
                root: 1,
                row: Some(0),
                sub: None,
            })
        );
        input(
            &mut app,
            &ctx,
            egui::Modifiers::NONE,
            Some(egui::Key::Escape),
        );
        assert!(app.menu.is_none());
        assert!(!app.allow_close);
        input(&mut app, &ctx, egui::Modifiers::ALT, Some(egui::Key::V));
        assert_eq!(
            app.menu,
            Some(Menu {
                root: 2,
                row: Some(0),
                sub: None,
            })
        );
    }
    #[test]
    fn tab_toggles_the_same_menu_as_alt_even_with_focus_or_a_dropdown() {
        use egui::{Key, Modifiers};
        let (ctx, mut app) = app();
        let press = |app: &mut Voir, key| {
            input(app, &ctx, Modifiers::NONE, Some(key));
            let _ = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                        repeat: false,
                    }],
                    ..Default::default()
                },
                |ui| {
                    app.menu_input(ui.ctx());
                    if app.menu.is_some() {
                        app.menu_bar(ui);
                    }
                },
            );
        };
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("other-control")));
        press(&mut app, Key::Tab);
        assert_eq!(app.menu, Some(Menu::default()));
        assert!(!ctx.egui_wants_keyboard_input());
        press(&mut app, Key::ArrowDown);
        assert_eq!(app.menu.as_ref().unwrap().row, Some(0));
        press(&mut app, Key::Tab);
        assert!(app.menu.is_none());
        input(&mut app, &ctx, Modifiers::ALT, None);
        input(&mut app, &ctx, Modifiers::NONE, None);
        assert_eq!(app.menu, Some(Menu::default()));
        press(&mut app, Key::Tab);
        assert!(app.menu.is_none());
        app.resize = true;
        press(&mut app, Key::Tab);
        assert!(app.menu.is_none());
    }
    #[test]
    fn unsaved_prompt_uses_plain_keys_once_and_only_while_visible() {
        use eframe::App;
        use egui::{Key, Modifiers};
        let (ctx, mut app) = app();
        let pixels = std::sync::Arc::new(voir::imaging::Pixels::new(image::RgbaImage::new(2, 2)));
        let mut doc = Document::new("edited.png".into(), pixels.clone(), Default::default());
        doc.edit(pixels);
        app.doc = Some(doc);
        let frame = |app: &mut Voir, key: Option<Key>, modifiers, pressed| {
            let input = egui::RawInput {
                modifiers,
                events: key
                    .into_iter()
                    .map(|key| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        modifiers,
                        repeat: false,
                    })
                    .collect(),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()));
        };
        let show = |app: &mut Voir| {
            app.request(Pending::Close, &ctx);
            frame(app, None, Modifiers::NONE, false);
        };
        show(&mut app);
        frame(&mut app, Some(Key::D), Modifiers::COMMAND, true);
        frame(&mut app, Some(Key::D), Modifiers::NONE, true);
        assert!(!app.allow_close && app.pending.is_some());
        frame(&mut app, Some(Key::D), Modifiers::NONE, false);
        frame(&mut app, Some(Key::C), Modifiers::NONE, true);
        assert!(app.pending.is_none() && app.doc.as_ref().unwrap().dirty());
        show(&mut app);
        frame(&mut app, Some(Key::S), Modifiers::NONE, true);
        assert!(app.export && app.exit_after_save && app.pending.is_some());
        frame(&mut app, Some(Key::D), Modifiers::NONE, true);
        assert!(!app.allow_close);
        frame(&mut app, Some(Key::D), Modifiers::NONE, false);
        app.export = false;
        frame(&mut app, None, Modifiers::NONE, false);
        frame(&mut app, Some(Key::D), Modifiers::NONE, true);
        assert!(app.allow_close && app.pending.is_none());
    }
    #[test]
    fn dirty_navigation_and_close_wait_for_a_decision() {
        let (ctx, mut app) = app();
        let pixels = std::sync::Arc::new(voir::imaging::Pixels::new(image::RgbaImage::new(2, 2)));
        let mut doc = Document::new("original.png".into(), pixels.clone(), Default::default());
        doc.edit(pixels);
        app.doc = Some(doc);
        app.request(Pending::Open("next.png".into()), &ctx);
        assert!(matches!(app.pending, Some(Pending::Open(_))));
        assert!(!app.loading);
        assert_eq!(
            app.doc.as_ref().unwrap().path,
            PathBuf::from("original.png")
        );
        app.pending = None;
        app.request(Pending::Close, &ctx);
        assert!(matches!(app.pending, Some(Pending::Close)));
        assert!(!app.allow_close);
        app.pending = None;
        app.doc.as_mut().unwrap().undo();
        app.request(Pending::Close, &ctx);
        assert!(app.allow_close);
    }
}

/// The next row after `row` in a menu of `count` rows, wrapping around; the previous one when
/// `down` is false.
fn step(row: usize, count: usize, down: bool) -> usize {
    if down {
        (row + 1) % count
    } else {
        (row + count - 1) % count
    }
}

/// Shows a submenu of `actions` beside the row `anchor`, with `current` highlighted, and returns
/// the action clicked, if any.
fn submenu_popup(
    anchor: &egui::Response,
    actions: &[Action],
    current: &mut usize,
    moved: bool,
    view: &ViewOptions,
    shortcut: &dyn Fn(Action) -> String,
) -> Option<Action> {
    let mut clicked = None;
    egui::Popup::menu(anchor)
        .id(anchor.id.with("submenu"))
        .open(true)
        .align(egui::RectAlign::RIGHT_START)
        .show(|ui| {
            ui.set_min_width(248.0);
            ui.spacing_mut().button_padding = egui::vec2(12., 8.);
            for (i, action) in actions.iter().enumerate() {
                let item = ui.add(
                    egui::Button::new(view.menu_label(*action))
                        .shortcut_text(shortcut(*action))
                        .selected(*current == i),
                );
                if item.hovered() && moved {
                    *current = i;
                }
                if item.clicked() {
                    clicked = Some(*action);
                }
            }
        });

    clicked
}

/// Lays out menu items in a vertical scroll area no taller than the window, so a menu taller
/// than the window can still reach its last item. egui then moves the popup to fit on screen.
///
/// The popup's ui starts at egui's default area height (400 points) and then keeps the size of
/// its last frame, so a scroll area in it would never grow past that; raising the ui's limit
/// first lets a long menu use the whole window.
fn scroll_menu(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    let room = (ui.ctx().content_rect().height() - 48.0).max(80.0);
    ui.set_max_height(room);
    egui::ScrollArea::vertical()
        .max_height(room)
        .show(ui, add_contents);
}
#[cfg(test)]
mod rename_tests {
    use super::*;

    #[test]
    fn f2_maps_to_rename_and_opens_the_dialog() {
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::Key {
            key: egui::Key::F2,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut found = None;
        let _ = ctx.run_ui(raw, |ui| {
            found = shortcuts::pressed(ui.ctx(), &shortcuts::defaults());
        });
        assert_eq!(found, Some(Action::Rename));
    }
}
