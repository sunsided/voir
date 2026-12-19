//! The command palette: a searchable list of every menu action, opened with Ctrl+K, Ctrl+/ or
//! Ctrl+Shift+P.
//!
//! Typing filters the actions by words in any order; Up and Down choose, Enter runs, Escape or
//! a click elsewhere closes. Actions run from here move to the top the next time it opens.

use super::{
    ACCENT,
    inspector::{LINE, SUB},
};
use crate::shortcuts::{Action, Entry, MENUS};
use eframe::egui::{self, Color32, Key, RichText, Stroke, vec2};

/// Width of the palette, in points.
const WIDTH: f32 = 520.;
/// Most rows shown at once.
const ROWS: usize = 12;
/// Most recently run actions remembered for the top of the list.
const RECENT: usize = 8;
/// Background of the palette card.
const FILL: Color32 = Color32::from_rgb(23, 26, 31);
/// Background of the highlighted row.
const HIGHLIGHT: Color32 = Color32::from_rgb(40, 46, 38);

/// One runnable action, with where it lives in the menus.
#[derive(Clone)]
struct Command {
    /// The action to run.
    action: Action,
    /// The menu path, such as `Channel › Oklab`.
    path: String,
    /// Label and path in lower case, for matching.
    haystack: String,
}

/// State of the open palette.
pub(super) struct Palette {
    /// The text typed so far.
    query: String,
    /// The highlighted match, counted from the first match.
    row: usize,
    /// The first match shown; the list shows [`ROWS`] matches from here, always including `row`.
    first: usize,
    /// Whether the text field still needs keyboard focus, on the first frame.
    focus: bool,
}

impl Palette {
    /// Moves the highlight one match down and/or up among `count` matches, wrapping around, and
    /// scrolls the shown matches so the highlighted one stays in view.
    fn step(&mut self, count: usize, down: bool, up: bool) {
        if count == 0 {
            self.row = 0;
            self.first = 0;
            return;
        }

        if down {
            self.row = (self.row + 1) % count;
        }
        if up {
            self.row = (self.row + count - 1) % count;
        }
        self.row = self.row.min(count - 1);
        self.first = self
            .first
            .min(self.row)
            .max((self.row + 1).saturating_sub(ROWS));
    }

    /// A palette with an empty query.
    pub(super) fn new() -> Self {
        Self {
            query: String::new(),
            row: 0,
            first: 0,
            focus: true,
        }
    }
}

/// What the palette asks the app to do after a frame.
pub(super) enum Outcome {
    /// Keep it open.
    Open,
    /// Close it without running anything.
    Close,
    /// Close it and run the action.
    Run(Action),
}

/// Every action in the menus, once each, in menu order, with its menu path.
fn commands() -> Vec<Command> {
    let mut list: Vec<Command> = vec![];
    let mut push = |action: Action, path: String| {
        if action != Action::CommandPalette && !list.iter().any(|c| c.action == action) {
            let haystack = format!("{} {path}", action.label()).to_lowercase();
            list.push(Command {
                action,
                path,
                haystack,
            });
        }
    };
    for (menu, _, entries) in MENUS {
        for entry in *entries {
            match entry {
                Entry::Item(action) => push(*action, (*menu).to_owned()),
                Entry::Submenu(title, actions) => {
                    for action in *actions {
                        push(*action, format!("{menu} › {title}"));
                    }
                }
            }
        }
    }

    list
}

/// The commands whose label or path contains every word of `query`, recently run ones first.
fn matches(query: &str, recent: &[Action]) -> Vec<Command> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut found: Vec<Command> = commands()
        .into_iter()
        .filter(|c| words.iter().all(|w| c.haystack.contains(w.as_str())))
        .collect();
    found.sort_by_key(|c| recent.iter().position(|a| *a == c.action).unwrap_or(RECENT));

    found
}

/// Records `action` as the most recently run one.
pub(super) fn remember(recent: &mut Vec<Action>, action: Action) {
    recent.retain(|a| *a != action);
    recent.insert(0, action);
    recent.truncate(RECENT);
}

/// Shows the palette near the top of the window and handles its keys.
///
/// `label` gives an action's menu text (with its check mark) and `shortcut` its key text.
pub(super) fn show(
    ctx: &egui::Context,
    palette: &mut Palette,
    recent: &[Action],
    label: &dyn Fn(Action) -> String,
    shortcut: &dyn Fn(Action) -> String,
) -> Outcome {
    let found = matches(&palette.query, recent);
    let (up, down, enter, escape) = ctx.input_mut(|i| {
        (
            i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
            i.consume_key(egui::Modifiers::NONE, Key::Enter),
            i.consume_key(egui::Modifiers::NONE, Key::Escape),
        )
    });
    if escape {
        return Outcome::Close;
    }

    palette.step(found.len(), down, up);
    if enter && let Some(command) = found.get(palette.row) {
        return Outcome::Run(command.action);
    }

    let top = ctx.content_rect().top() + 72.;
    let area = egui::Area::new(egui::Id::new("command-palette"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_TOP, vec2(0., top))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(FILL)
                .stroke(Stroke::new(1.0_f32, LINE))
                .corner_radius(10)
                .inner_margin(10)
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(140),
                })
                .show(ui, |ui| {
                    ui.set_width(WIDTH);
                    let shown = palette.first..found.len().min(palette.first + ROWS);
                    rows(ui, palette, &found[shown], label, shortcut)
                })
                .inner
        });
    if let Some(action) = area.inner {
        return Outcome::Run(action);
    }

    if area.response.clicked_elsewhere() {
        return Outcome::Close;
    }

    Outcome::Open
}

/// The search field and the matching rows. Returns the action of a clicked row.
fn rows(
    ui: &mut egui::Ui,
    palette: &mut Palette,
    found: &[Command],
    label: &dyn Fn(Action) -> String,
    shortcut: &dyn Fn(Action) -> String,
) -> Option<Action> {
    let field = ui.add(
        egui::TextEdit::singleline(&mut palette.query)
            .hint_text("Type a command")
            .desired_width(f32::INFINITY)
            .frame(egui::Frame::NONE)
            .font(egui::FontId::proportional(16.)),
    );
    if std::mem::take(&mut palette.focus) {
        field.request_focus();
    }
    if field.changed() {
        palette.row = 0;
        palette.first = 0;
    }
    ui.add_space(4.);
    ui.painter().hline(
        ui.max_rect().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0_f32, LINE),
    );
    ui.add_space(6.);
    if found.is_empty() {
        ui.label(RichText::new("No matching command").color(SUB));
        return None;
    }

    let mut clicked = None;
    for (i, command) in found.iter().enumerate() {
        let i = palette.first + i;
        let highlighted = i == palette.row;
        let response = egui::Frame::new()
            .fill(if highlighted { HIGHLIGHT } else { FILL })
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let text = RichText::new(label(command.action).trim_start().to_owned());
                    ui.label(if highlighted {
                        text.color(ACCENT)
                    } else {
                        text
                    });
                    ui.label(RichText::new(&command.path).size(11.).color(SUB));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(shortcut(command.action)).size(12.).color(SUB));
                    });
                });
            })
            .response
            .interact(egui::Sense::click());
        if response.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
            palette.row = i;
        }
        if response.clicked() {
            clicked = Some(command.action);
        }
    }

    clicked
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_arrows_reach_every_match_and_keep_it_in_view() {
        let mut palette = Palette::new();
        let count = ROWS + 5;
        for _ in 0..ROWS + 2 {
            palette.step(count, true, false);
        }
        assert_eq!(palette.row, ROWS + 2);
        assert_eq!(palette.first, 3);

        palette.step(count, false, true);
        assert_eq!((palette.row, palette.first), (ROWS + 1, 3));
        for _ in 0..ROWS + 1 {
            palette.step(count, false, true);
        }
        assert_eq!((palette.row, palette.first), (0, 0));
        palette.step(count, false, true);
        assert_eq!((palette.row, palette.first), (count - 1, count - ROWS));
    }

    use super::*;

    #[test]
    fn every_menu_action_is_listed_once_and_words_match_in_any_order() {
        let all = commands();
        let mut actions: Vec<_> = all.iter().map(|c| c.action as usize).collect();
        actions.sort_unstable();
        actions.dedup();
        assert_eq!(
            actions.len(),
            all.len(),
            "Hue is in two submenus but listed once"
        );
        assert!(!all.iter().any(|c| c.action == Action::CommandPalette));

        let found = matches("hue oklab", &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].action, Action::ChannelOklabHue);
        assert_eq!(found[0].path, "Channel › Oklab");
    }

    #[test]
    fn recently_run_actions_come_first() {
        let mut recent = vec![];
        remember(&mut recent, Action::Invert);
        remember(&mut recent, Action::Curves);
        remember(&mut recent, Action::Invert);
        assert_eq!(recent, [Action::Invert, Action::Curves]);
        let found = matches("", &recent);
        assert_eq!(found[0].action, Action::Invert);
        assert_eq!(found[1].action, Action::Curves);
    }
}
