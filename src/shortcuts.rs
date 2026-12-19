use eframe::egui::{self, Key, Modifiers};
use serde::{Deserialize, Serialize};
use voir::tiles::Channel;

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
    /// Open the Curves dialog.
    Curves,
    /// Show or hide the Palette page for indexed images.
    Palette,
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
    /// Show all channels again after viewing a single one.
    ChannelComposite,
    /// Show only the red channel.
    ChannelRed,
    /// Show only the green channel.
    ChannelGreen,
    /// Show only the blue channel.
    ChannelBlue,
    /// Show only the alpha channel.
    ChannelAlpha,
    /// Show only the luminance.
    ChannelLuminance,
    /// Show only the Oklab lightness.
    ChannelOklabLightness,
    /// Show only the Oklab a (green–red).
    ChannelOklabA,
    /// Show only the Oklab b (blue–yellow).
    ChannelOklabB,
    /// Show only the Oklab chroma.
    ChannelOklabChroma,
    /// Show only the Oklab hue.
    ChannelOklabHue,
    /// Show only the HSL/HSV hue.
    ChannelHue,
    /// Show only the HSL saturation.
    ChannelHslSaturation,
    /// Show only the HSL lightness.
    ChannelHslLightness,
    /// Show only the HSV saturation.
    ChannelHsvSaturation,
    /// Show only the HSV value.
    ChannelHsvValue,
    /// Toggle showing a single color channel in its own color instead of gray.
    ChannelTint,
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
            Self::Curves => "Curves…",
            Self::Palette => "Palette and display…",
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
            Self::ChannelComposite => "All channels",
            Self::ChannelRed => "Red channel",
            Self::ChannelGreen => "Green channel",
            Self::ChannelBlue => "Blue channel",
            Self::ChannelAlpha => "Alpha channel",
            Self::ChannelLuminance => "Luminance",
            Self::ChannelOklabLightness => "Oklab lightness",
            Self::ChannelOklabA => "Oklab a (green–red)",
            Self::ChannelOklabB => "Oklab b (blue–yellow)",
            Self::ChannelOklabChroma => "Oklab chroma",
            Self::ChannelOklabHue => "Oklab hue",
            Self::ChannelHue => "HSL/HSV hue",
            Self::ChannelHslSaturation => "HSL saturation",
            Self::ChannelHslLightness => "HSL lightness",
            Self::ChannelHsvSaturation => "HSV saturation",
            Self::ChannelHsvValue => "HSV value",
            Self::ChannelTint => "Tint single channel",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Interface => "Show interface",
            Self::Fullscreen => "Fullscreen",
            Self::Settings => "Keyboard shortcuts",
            Self::Close => "Close",
        }
    }
    /// The channel this action switches the view to, if it is one of the channel actions.
    pub fn channel(self) -> Option<Channel> {
        match self {
            Self::ChannelComposite => Some(Channel::Composite),
            Self::ChannelRed => Some(Channel::Red),
            Self::ChannelGreen => Some(Channel::Green),
            Self::ChannelBlue => Some(Channel::Blue),
            Self::ChannelAlpha => Some(Channel::Alpha),
            Self::ChannelLuminance => Some(Channel::Luminance),
            Self::ChannelOklabLightness => Some(Channel::OklabLightness),
            Self::ChannelOklabA => Some(Channel::OklabA),
            Self::ChannelOklabB => Some(Channel::OklabB),
            Self::ChannelOklabChroma => Some(Channel::OklabChroma),
            Self::ChannelOklabHue => Some(Channel::OklabHue),
            Self::ChannelHue => Some(Channel::Hue),
            Self::ChannelHslSaturation => Some(Channel::HslSaturation),
            Self::ChannelHslLightness => Some(Channel::HslLightness),
            Self::ChannelHsvSaturation => Some(Channel::HsvSaturation),
            Self::ChannelHsvValue => Some(Channel::HsvValue),
            _ => None,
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
        (ChannelComposite, Key::Num0, true, false),
        (ChannelRed, Key::Num1, true, false),
        (ChannelGreen, Key::Num2, true, false),
        (ChannelBlue, Key::Num3, true, false),
        (ChannelAlpha, Key::Num4, true, false),
        (ChannelLuminance, Key::Num5, true, false),
        (ChannelTint, Key::T, true, true),
        (Undo, Key::Z, true, false),
        (Redo, Key::Z, true, true),
        (Fullscreen, Key::F11, false, false),
        (Interface, Key::Tab, false, false),
        (Settings, Key::Comma, true, false),
        (Close, Key::Escape, false, false),
        (Grayscale, Key::G, true, true),
        (Invert, Key::I, true, true),
        (Adjust, Key::B, true, false),
        (Curves, Key::K, true, false),
        (Palette, Key::P, true, false),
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
            Action::Curves,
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
            Action::Palette,
            Action::Fullscreen,
            Action::Interface,
        ],
    ),
    (
        "Channel",
        Key::C,
        &[
            Action::ChannelComposite,
            Action::ChannelRed,
            Action::ChannelGreen,
            Action::ChannelBlue,
            Action::ChannelAlpha,
            Action::ChannelLuminance,
            Action::ChannelOklabLightness,
            Action::ChannelOklabA,
            Action::ChannelOklabB,
            Action::ChannelOklabChroma,
            Action::ChannelOklabHue,
            Action::ChannelHue,
            Action::ChannelHslSaturation,
            Action::ChannelHslLightness,
            Action::ChannelHsvSaturation,
            Action::ChannelHsvValue,
            Action::ChannelTint,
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
