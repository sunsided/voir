use eframe::egui::{self, Key, Modifiers};
use serde::{Deserialize, Serialize};
use voir::tiles::Channel;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Open,
    Export,
    /// Moves the open image's file to the trash, after confirmation.
    Delete,
    /// Rename the open file in its folder.
    Rename,
    Previous,
    Next,
    Grayscale,
    Invert,
    Adjust,
    /// Open the Curves dialog.
    Curves,
    /// Open the command palette, a searchable list of every action.
    CommandPalette,
    /// Stretch the tonal range over the full scale, as one edit.
    AutoContrast,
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
    /// Draw a grid between image pixels when zoomed in far.
    PixelGrid,
    Transparent,
    /// Fit images edge to edge instead of keeping a margin around them.
    Seamless,
    /// In the seamless view, resize the window to every image opened.
    ResizeWindow,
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
    /// Show name, version, copyright and the licenses of bundled crates.
    About,
    Close,
}
impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open image",
            Self::Export => "Save as / convert",
            Self::Delete => "Move to trash…",
            Self::Rename => "Rename…",
            Self::Previous => "Previous image",
            Self::Next => "Next image",
            Self::Grayscale => "Grayscale",
            Self::Invert => "Invert colors",
            Self::Adjust => "Brightness / contrast…",
            Self::Curves => "Curves…",
            Self::CommandPalette => "Command palette…",
            Self::AutoContrast => "Auto contrast",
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
            Self::PixelGrid => "Pixel grid",
            Self::Transparent => "Transparent window",
            Self::Seamless => "Seamless fit",
            Self::ResizeWindow => "Resize window to each image",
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
            Self::About => "About voir",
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
        (Rename, Key::F2, false, false),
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
        (Curves, Key::K, true, true),
        (CommandPalette, Key::K, true, false),
        (CommandPalette, Key::Slash, true, false),
        (CommandPalette, Key::P, true, true),
        (AutoContrast, Key::L, true, true),
        (Palette, Key::P, true, false),
    ]
    .into_iter()
    .map(|(a, k, c, s)| Binding::new(a, k, c, s))
    .collect()
}
/// Brings bindings saved by an older release up to date: moves shortcuts whose defaults
/// changed, and gives actions the saved set does not know yet their default shortcuts, leaving
/// a default unbound where the user already uses its keys.
pub fn upgrade(bindings: &mut Vec<Binding>) {
    // Curves moved from Ctrl+K to Ctrl+Shift+K when the command palette took Ctrl+K.
    for binding in bindings.iter_mut() {
        if binding.action == Action::Curves
            && binding.key == Key::K.name()
            && binding.command
            && !binding.shift
            && !binding.alt
        {
            binding.shift = true;
        }
    }
    // New releases can introduce actions without invalidating existing bindings. An action
    // new to the saved set gets all of its default shortcuts.
    let known: Vec<Action> = bindings.iter().map(|b| b.action).collect();
    for mut default in defaults() {
        if !known.contains(&default.action) {
            if bindings.iter().any(|b| {
                b.key == default.key
                    && b.command == default.command
                    && b.shift == default.shift
                    && b.alt == default.alt
            }) {
                default.key.clear();
            }
            bindings.push(default);
        }
    }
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

/// One row of a menu.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// A row that runs an action.
    Item(Action),
    /// A row that opens a submenu of actions, under the given title.
    Submenu(&'static str, &'static [Action]),
}

/// The menus: title, Alt mnemonic and rows, in menu-bar order.
pub const MENUS: &[(&str, Key, &[Entry])] = &[
    (
        "File",
        Key::F,
        &[
            Entry::Item(Action::Open),
            Entry::Item(Action::Export),
            Entry::Item(Action::Rename),
            Entry::Item(Action::Delete),
            Entry::Item(Action::Previous),
            Entry::Item(Action::Next),
            Entry::Item(Action::Close),
        ],
    ),
    (
        "Edit",
        Key::E,
        &[
            Entry::Item(Action::Undo),
            Entry::Item(Action::Redo),
            Entry::Item(Action::FlipH),
            Entry::Item(Action::FlipV),
            Entry::Item(Action::Left),
            Entry::Item(Action::Right),
            Entry::Item(Action::Crop),
            Entry::Item(Action::Resize),
            Entry::Item(Action::Grayscale),
            Entry::Item(Action::Invert),
            Entry::Item(Action::Adjust),
            Entry::Item(Action::Curves),
            Entry::Item(Action::AutoContrast),
        ],
    ),
    (
        "View",
        Key::V,
        &[
            Entry::Item(Action::CommandPalette),
            Entry::Item(Action::Fit),
            Entry::Item(Action::Actual),
            Entry::Item(Action::Minimap),
            Entry::Item(Action::Panorama),
            Entry::Item(Action::Checkerboard),
            Entry::Item(Action::PixelGrid),
            Entry::Item(Action::Seamless),
            Entry::Item(Action::ResizeWindow),
            Entry::Item(Action::Transparent),
            Entry::Item(Action::Palette),
            Entry::Item(Action::Fullscreen),
            Entry::Item(Action::Interface),
        ],
    ),
    (
        "Channel",
        Key::C,
        &[
            Entry::Item(Action::ChannelComposite),
            Entry::Submenu(
                "RGB",
                &[
                    Action::ChannelRed,
                    Action::ChannelGreen,
                    Action::ChannelBlue,
                    Action::ChannelAlpha,
                    Action::ChannelLuminance,
                ],
            ),
            Entry::Submenu(
                "Oklab",
                &[
                    Action::ChannelOklabLightness,
                    Action::ChannelOklabA,
                    Action::ChannelOklabB,
                    Action::ChannelOklabChroma,
                    Action::ChannelOklabHue,
                ],
            ),
            Entry::Submenu(
                "HSL",
                &[
                    Action::ChannelHue,
                    Action::ChannelHslSaturation,
                    Action::ChannelHslLightness,
                ],
            ),
            Entry::Submenu(
                "HSV",
                &[
                    Action::ChannelHue,
                    Action::ChannelHsvSaturation,
                    Action::ChannelHsvValue,
                ],
            ),
            Entry::Item(Action::ChannelTint),
        ],
    ),
    (
        "Tools",
        Key::T,
        &[
            Entry::Item(Action::Ruler),
            Entry::Item(Action::Picker),
            Entry::Item(Action::Histogram),
            Entry::Item(Action::Overview),
            Entry::Item(Action::Exif),
        ],
    ),
    ("Preferences", Key::P, &[Entry::Item(Action::Settings)]),
    ("Help", Key::H, &[Entry::Item(Action::About)]),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The bindings a release before the command palette saved: Curves on Ctrl+K.
    fn before_palette() -> Vec<Binding> {
        let mut saved: Vec<Binding> = defaults()
            .into_iter()
            .filter(|b| b.action != Action::CommandPalette)
            .collect();
        let curves = saved
            .iter_mut()
            .find(|b| b.action == Action::Curves)
            .unwrap();
        curves.shift = false;
        saved
    }

    #[test]
    fn upgrading_moves_curves_off_ctrl_k_and_adds_every_palette_shortcut() {
        let mut bindings = before_palette();
        upgrade(&mut bindings);
        let curves = bindings
            .iter()
            .find(|b| b.action == Action::Curves)
            .unwrap();
        assert_eq!(
            curves.text(),
            Binding::new(Action::Curves, Key::K, true, true).text()
        );

        let palette: Vec<_> = bindings
            .iter()
            .filter(|b| b.action == Action::CommandPalette)
            .collect();
        assert_eq!(palette.len(), 3);
        assert!(
            palette.iter().all(|b| !b.key.is_empty()),
            "no default collides"
        );
        assert!(palette[0].matches(Key::K, Modifiers::COMMAND));
    }

    #[test]
    fn upgrading_keeps_a_custom_curves_shortcut() {
        let mut bindings = before_palette();
        let curves = bindings
            .iter_mut()
            .find(|b| b.action == Action::Curves)
            .unwrap();
        curves.key = Key::U.name().into();
        upgrade(&mut bindings);
        let curves = bindings
            .iter()
            .find(|b| b.action == Action::Curves)
            .unwrap();
        assert!(curves.matches(Key::U, Modifiers::COMMAND));
    }
}
