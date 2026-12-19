//! macOS's global menu is independent of the image canvas. All commands use the same action dispatcher.
use crate::shortcuts::{Action, Binding, Entry, MENUS};
use eframe::egui;
use muda::{
    Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu, accelerator::Accelerator,
};
use std::sync::{
    Arc,
    mpsc::{self, Receiver},
};

pub struct NativeMenu {
    menu: Menu,
    receiver: Receiver<MenuId>,
    commands: Vec<(MenuId, Action)>,
    signature: Vec<String>,
}
impl NativeMenu {
    pub fn new(ctx: egui::Context, bindings: &[Binding]) -> Self {
        let (sender, receiver) = mpsc::channel();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let _ = sender.send(event.id);
            ctx.request_repaint();
        })));
        let mut this = Self {
            menu: Menu::new(),
            receiver,
            commands: vec![],
            signature: vec![],
        };
        this.sync(bindings);
        this
    }
    pub fn sync(&mut self, bindings: &[Binding]) {
        let signature: Vec<_> = bindings.iter().map(Binding::text).collect();
        if self.signature == signature {
            return;
        }
        self.signature = signature;
        self.commands.clear();
        let menu = Menu::new();
        let app = Submenu::new("voir", true);
        let about = MenuItem::new("About voir", true, None);
        self.commands.push((about.id().clone(), Action::About));
        let settings = MenuItem::new(
            "Settings…",
            true,
            Some(
                "Cmd+Comma"
                    .parse::<Accelerator>()
                    .expect("valid accelerator"),
            ),
        );
        self.commands
            .push((settings.id().clone(), Action::Settings));
        // A custom Quit routes through unsaved-change protection instead of terminating NSApplication.
        let quit = MenuItem::new(
            "Quit voir",
            true,
            Some(
                "Cmd+KeyQ"
                    .parse::<Accelerator>()
                    .expect("valid accelerator"),
            ),
        );
        self.commands.push((quit.id().clone(), Action::Close));
        app.append_items(&[
            &about,
            &PredefinedMenuItem::separator(),
            &settings,
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::services(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(None),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .expect("build application menu");
        menu.append(&app).expect("add application menu");
        for (label, _, entries) in MENUS {
            let submenu = Submenu::new(*label, true);
            for entry in *entries {
                match entry {
                    Entry::Item(action) => {
                        let item = self.item(*action, bindings);
                        submenu.append(&item).expect("add menu item");
                    }
                    Entry::Submenu(title, actions) => {
                        let nested = Submenu::new(*title, true);
                        for action in *actions {
                            let item = self.item(*action, bindings);
                            nested.append(&item).expect("add menu item");
                        }
                        submenu.append(&nested).expect("add submenu");
                    }
                }
            }
            menu.append(&submenu).expect("add menu");
        }
        menu.init_for_nsapp();
        self.menu = menu;
    }
    /// A menu item that runs `action`, with its shortcut as accelerator where macOS can show it.
    fn item(&mut self, action: Action, bindings: &[Binding]) -> MenuItem {
        let accelerator = bindings.iter().find(|b| b.action == action).and_then(|b| {
            if !b.command && !b.alt {
                return None;
            }
            let key = if b.key.len() == 1 && b.key.as_bytes()[0].is_ascii_alphabetic() {
                format!("Key{}", b.key)
            } else {
                b.key.clone()
            };
            format!(
                "{}{}{}{}",
                if b.command { "Cmd+" } else { "" },
                if b.alt { "Alt+" } else { "" },
                if b.shift { "Shift+" } else { "" },
                key
            )
            .parse::<Accelerator>()
            .ok()
        });
        let item = MenuItem::new(action.label(), true, accelerator);
        self.commands.push((item.id().clone(), action));

        item
    }
    pub fn actions(&self) -> impl Iterator<Item = Action> + '_ {
        self.receiver.try_iter().filter_map(|id| {
            self.commands
                .iter()
                .find(|(candidate, _)| *candidate == id)
                .map(|(_, action)| *action)
        })
    }
}
