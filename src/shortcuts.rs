use eframe::egui::{self, Key, Modifiers};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Open,
    Export,
    /// Moves the open image's file to the trash, after confirmation.
    Delete,
    Previous,
    Next,
    Grayscale,
    Invert,
    Adjust,
    FlipH,
    FlipV,
    Left,
    Right,
    Crop,
    Resize,
    Ruler,
    Histogram,
    #[serde(rename = "Metadata")]
    Exif,
    #[serde(rename = "MetadataAlternate")]
    Overview,
    Minimap,
    Panorama,
    Checkerboard,
    Transparent,
    Picker,
    Fit,
    Actual,
    Undo,
    Redo,
    Fullscreen,
    Interface,
    Settings,
    Close,
}
impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open image",
            Self::Export => "Save as / convert",
            Self::Delete => "Move to trash…",
            Self::Previous => "Previous image",
            Self::Next => "Next image",
            Self::Grayscale => "Grayscale",
            Self::Invert => "Invert colors",
            Self::Adjust => "Brightness / contrast…",
            Self::FlipH => "Flip horizontally",
            Self::FlipV => "Flip vertically",
            Self::Left => "Rotate left",
            Self::Right => "Rotate right",
            Self::Crop => "Crop selection",
            Self::Resize => "Resize",
            Self::Ruler => "Ruler",
            Self::Histogram => "Histogram",
            Self::Overview => "Overview",
            Self::Exif => "EXIF",
            Self::Panorama => "Insta360 spherical view",
            Self::Minimap => "Zoom minimap",
            Self::Checkerboard => "Checkerboard",
            Self::Transparent => "Transparent window",
            Self::Picker => "Color picker",
            Self::Fit => "Fit to window",
            Self::Actual => "Actual size",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Interface => "Show interface",
            Self::Fullscreen => "Fullscreen",
            Self::Settings => "Keyboard shortcuts",
            Self::Close => "Close",
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Binding {
    pub action: Action,
    pub key: String,
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
}
impl Binding {
    fn new(action: Action, key: Key, command: bool, shift: bool) -> Self {
        Self {
            action,
            key: key.name().into(),
            command,
            shift,
            alt: false,
        }
    }
    pub fn matches(&self, key: Key, modifiers: Modifiers) -> bool {
        self.key == key.name()
            && self.command == modifiers.command
            && self.shift == modifiers.shift
            && self.alt == modifiers.alt
    }
    pub fn text(&self) -> String {
        format!(
            "{}{}{}{}",
            if self.command {
                if cfg!(target_os = "macos") {
                    "⌘ "
                } else {
                    "Ctrl "
                }
            } else {
                ""
            },
            if self.alt { "Alt " } else { "" },
            if self.shift { "Shift " } else { "" },
            if self.key.is_empty() {
                "Unbound"
            } else {
                &self.key
            }
        )
    }
}
pub fn defaults() -> Vec<Binding> {
    use Action::*;
    [
        (Open, Key::O, true, false),
        (Export, Key::S, true, true),
        (Delete, Key::Delete, false, false),
        (Previous, Key::ArrowLeft, false, false),
        (Next, Key::ArrowRight, false, false),
        (FlipH, Key::H, false, false),
        (FlipV, Key::V, false, false),
        (Left, Key::L, false, false),
        (Right, Key::R, false, false),
        (Crop, Key::C, false, true),
        (Resize, Key::R, true, false),
        (Ruler, Key::L, true, false),
        (Histogram, Key::H, true, false),
        (Exif, Key::E, true, false),
        (Overview, Key::M, true, false),
        (Minimap, Key::M, false, false),
        (Panorama, Key::P, false, false),
        (Checkerboard, Key::B, false, false),
        (Transparent, Key::T, false, false),
        (Picker, Key::I, false, false),
        (Fit, Key::F, false, false),
        (Actual, Key::Num1, false, false),
        (Undo, Key::Z, true, false),
        (Redo, Key::Z, true, true),
        (Fullscreen, Key::F11, false, false),
        (Interface, Key::Tab, false, false),
        (Settings, Key::Comma, true, false),
        (Close, Key::Escape, false, false),
        (Grayscale, Key::G, true, true),
        (Invert, Key::I, true, true),
        (Adjust, Key::B, true, false),
    ]
    .into_iter()
    .map(|(a, k, c, s)| Binding::new(a, k, c, s))
    .collect()
}
pub fn pressed(ctx: &egui::Context, bindings: &[Binding]) -> Option<Action> {
    ctx.input(|i| {
        i.events.iter().find_map(|e| {
            if let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = e
            {
                bindings
                    .iter()
                    .find(|b| b.matches(*key, *modifiers))
                    .map(|b| b.action)
            } else {
                None
            }
        })
    })
}

pub const MENUS: &[(&str, Key, &[Action])] = &[
    (
        "File",
        Key::F,
        &[
            Action::Open,
            Action::Export,
            Action::Delete,
            Action::Previous,
            Action::Next,
            Action::Close,
        ],
    ),
    (
        "Edit",
        Key::E,
        &[
            Action::Undo,
            Action::Redo,
            Action::FlipH,
            Action::FlipV,
            Action::Left,
            Action::Right,
            Action::Crop,
            Action::Resize,
            Action::Grayscale,
            Action::Invert,
            Action::Adjust,
        ],
    ),
    (
        "View",
        Key::V,
        &[
            Action::Fit,
            Action::Actual,
            Action::Minimap,
            Action::Panorama,
            Action::Checkerboard,
            Action::Transparent,
            Action::Fullscreen,
            Action::Interface,
        ],
    ),
    (
        "Tools",
        Key::T,
        &[
            Action::Ruler,
            Action::Picker,
            Action::Histogram,
            Action::Overview,
            Action::Exif,
        ],
    ),
    ("Preferences", Key::P, &[Action::Settings]),
];
