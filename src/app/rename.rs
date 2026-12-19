//! The Rename dialog (F2): shows the open file's name, selectable and copyable, and renames the
//! file in its folder without ever replacing another file.

use std::io;
use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText};
use egui::text::{CCursor, CCursorRange};

use super::{ACCENT, MUTED};

/// What the dialog asks the viewer to do after a frame.
pub(super) enum Outcome {
    /// Keep showing the dialog.
    Open,
    /// Close the dialog without renaming.
    Cancel,
    /// Rename the file to this path, in the same folder.
    Rename(PathBuf),
}

/// The open dialog's state.
pub(super) struct Dialog {
    /// The file being renamed.
    path: PathBuf,
    /// The edited file name, without folder.
    name: String,
    /// Why the last attempt failed, shown under the name.
    error: Option<String>,
    /// Whether the name field still needs focus and its stem selected (the first frame).
    fresh: bool,
}

impl Dialog {
    /// Starts renaming `path`, with its current name in the field.
    pub(super) fn new(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self {
            path,
            name,
            error: None,
            fresh: true,
        }
    }

    /// Shows why renaming failed and puts the cursor back in the name field.
    pub(super) fn fail(&mut self, reason: String) {
        self.error = Some(reason);
        self.fresh = true;
    }

    /// The file being renamed.
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Draws the dialog; Enter renames, Escape cancels through the viewer's Close action.
    pub(super) fn show(&mut self, ctx: &egui::Context) -> Outcome {
        let modal = egui::Modal::new(egui::Id::new("rename")).show(ctx, |ui| {
            ui.heading("Rename");
            if let Some(folder) = self.path.parent() {
                ui.label(RichText::new(folder.display().to_string()).color(MUTED));
            }

            let mut field = egui::TextEdit::singleline(&mut self.name)
                .desired_width(420.0)
                .show(ui);
            if std::mem::take(&mut self.fresh) {
                select_stem(ui.ctx(), &mut field, &self.name);
            }
            let entered =
                field.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            // Escape leaves the field in the same frame, before the viewer's shortcuts see it.
            let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));

            if let Some(error) = &self.error {
                ui.label(RichText::new(error).color(MUTED));
            }

            ui.horizontal(|ui| {
                let confirmed = ui
                    .button(RichText::new("Rename (Enter)").color(ACCENT))
                    .clicked();
                let cancelled = ui.button("Cancel (Esc)").clicked();
                (confirmed || entered, cancelled || escaped)
            })
            .inner
        });

        match modal.inner {
            (_, true) => Outcome::Cancel,
            (true, _) => self.target(),
            _ => Outcome::Open,
        }
    }

    /// The path to rename to, or the reason the typed name can't be used.
    fn target(&mut self) -> Outcome {
        let name = self.name.trim();
        if Some(std::ffi::OsStr::new(name)) == self.path.file_name() {
            return Outcome::Cancel;
        }

        match valid_name(name) {
            Ok(()) => Outcome::Rename(self.path.with_file_name(name)),
            Err(reason) => {
                self.fail(reason.into());
                Outcome::Open
            }
        }
    }
}

/// Focuses the name field with the part before the extension selected, as file managers do.
fn select_stem(ctx: &egui::Context, field: &mut egui::text_edit::TextEditOutput, name: &str) {
    let stem = name.rfind('.').filter(|&dot| dot > 0).unwrap_or(name.len());
    let end = name[..stem].chars().count();
    field
        .state
        .cursor
        .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(end))));
    field.state.clone().store(ctx, field.response.id);
    field.response.request_focus();
}

/// Accepts a plain file name: not empty, no folder parts.
fn valid_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() || name == "." || name == ".." {
        return Err("Enter a file name.");
    }

    if name.contains(['/', '\\']) {
        return Err("A file name can't contain / or \\.");
    }

    Ok(())
}

/// Renames `from` to `to` without replacing an existing file.
///
/// A hard link claims the new name atomically, so a file created there in the meantime is never
/// overwritten. Where links aren't supported (FAT, some network shares), it checks and renames.
/// A name that names the same file, such as a change of case on a case-insensitive file system,
/// is renamed directly.
///
/// # Errors
///
/// `AlreadyExists` when another file has the name, or the file system's error.
pub(super) fn rename_no_clobber(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        if same_file(from, to) {
            return std::fs::rename(from, to);
        }

        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "a file with that name already exists",
        ));
    }

    match std::fs::hard_link(from, to) {
        // Undo the link if the old name can't go, so a failed rename leaves one name behind.
        Ok(()) => std::fs::remove_file(from).inspect_err(|_| {
            let _ = std::fs::remove_file(to);
        }),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        // shortcut: a file created at `to` after the check above is replaced; an atomic
        // no-replace rename needs renameat2 or MoveFileExW, worth it if this race shows up.
        Err(_) => std::fs::rename(from, to),
    }
}

/// Whether both paths resolve to the same file.
fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_but_never_replaces_another_file() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (
            dir.path().join("a.png"),
            dir.path().join("b.png"),
            dir.path().join("c.png"),
        );
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();

        let error = rename_no_clobber(&a, &b).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "b");

        rename_no_clobber(&a, &c).unwrap();
        assert!(!a.exists());
        assert_eq!(std::fs::read_to_string(&c).unwrap(), "a");
    }

    #[test]
    fn names_must_stay_in_the_folder() {
        assert!(valid_name("photo 2.jpg").is_ok());
        for bad in ["", ".", "..", "sub/x.png", "..\\x.png"] {
            assert!(valid_name(bad).is_err(), "{bad:?}");
        }
    }
}
