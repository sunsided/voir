//! The user's configuration file, `config.nova`, in the platform's configuration directory.
//!
//! It holds the settings a user may want to edit by hand: how images are shown and how small the
//! window may get. It is written in NOVA text and checked against the schema derived from
//! [`Config`], which is also committed as `assets/config.novs` for editors.
//!
//! The file is only written when a setting changed in the application, and then as a patch of
//! the changed keys into the existing text, so comments and layout written by hand survive. A
//! file that cannot be read is never overwritten: the application runs with defaults and warns.

use crate::app::ViewOptions;
use eframe::egui::Vec2;
use novafile::NovaSchema;
use novafile::patch::{Op, OpKind, Patch};
use novafile::text::Path as TextPath;
use novafile::value::Value;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The `@schema` line that starts a configuration file written from scratch.
const HEADER: &str = "@schema voir-config@1.0.0\n\
    # Settings of voir, the image viewer. Its schema is assets/config.novs in the source.\n\n";

/// Everything the configuration file holds. Keys left out of the file take their defaults.
#[derive(Default, Serialize, Deserialize, NovaSchema)]
#[nova(name = "voir-config", version = "1.0.0")]
#[serde(default)]
pub struct Config {
    /// How images are shown.
    #[nova(default = "{}")]
    pub view: ViewOptions,
    /// The application window.
    #[nova(default = "{}")]
    pub window: Window,
}

/// Settings of the application window.
#[derive(Clone, Copy, Serialize, Deserialize, NovaSchema)]
#[serde(default)]
pub struct Window {
    /// Smallest width of the window's content in points. Fitting the window to an image never
    /// goes below it.
    #[nova(range = "320..7680", default = "640")]
    pub min_width: u16,
    /// Smallest height of the window's content in points. Fitting the window to an image never
    /// goes below it.
    #[nova(range = "240..4320", default = "440")]
    pub min_height: u16,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            min_width: 640,
            min_height: 440,
        }
    }
}

impl Window {
    /// The smallest size of the window's content, in points.
    pub fn min_size(self) -> Vec2 {
        Vec2::new(f32::from(self.min_width), f32::from(self.min_height))
    }
}

/// What [`Store::open`] found.
pub enum Loaded {
    /// The file was read and is valid.
    Read(Config),
    /// There is no file yet; settings from an older version may be carried over.
    Missing,
    /// There is a file, but it cannot be used, for this reason. Run with defaults.
    Broken(String),
}

/// The configuration file and the settings last read from or written to it.
pub struct Store {
    /// Where the file lives; `None` if the platform has no configuration directory.
    path: Option<PathBuf>,
    /// The file's state as far as this process knows it.
    state: State,
}

/// The file's state as far as this process knows it.
enum State {
    /// No file exists; the first save writes a complete one.
    Missing,
    /// The file holds these settings, apart from edits made by hand since.
    Synced(Value),
    /// The file could not be read; it is never written.
    Broken,
}

impl Store {
    /// Reads the configuration file at `path`, if there is one.
    pub fn open(path: Option<PathBuf>) -> (Self, Loaded) {
        let loaded = path.as_deref().map_or(Loaded::Missing, read);
        let state = match &loaded {
            Loaded::Read(config) => to_value(config).map_or(State::Broken, State::Synced),
            Loaded::Missing => State::Missing,
            Loaded::Broken(_) => State::Broken,
        };

        (Self { path, state }, loaded)
    }

    /// Writes `config` if it differs from what the file was last known to hold.
    ///
    /// A new file gets every setting. An existing file gets only the keys that changed, patched
    /// into its text, so comments and hand edits to other keys are kept.
    ///
    /// # Errors
    ///
    /// Fails, without touching the file, if `config` cannot be serialized, the file cannot be
    /// read back or patched, or the new text cannot be written.
    pub fn save(&mut self, config: &Config) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };

        let value = to_value(config)?;
        let text = match &self.state {
            State::Broken => return Ok(()),
            State::Synced(saved) if *saved == value => return Ok(()),
            State::Synced(saved) => patched(path, saved, &value)?,
            State::Missing => full(config)?,
        };
        // Never write what voir itself could not read back.
        parse(&text)?;
        let replace = matches!(self.state, State::Synced(_));
        write(path, &text, replace)?;
        self.state = State::Synced(value);

        Ok(())
    }
}

/// Where the configuration file lives: `voir/config.nova` in the platform's configuration
/// directory, or `None` if it has none.
pub fn path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("voir").join("config.nova"))
}

/// The platform's directory for per-user configuration.
fn config_dir() -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::home_dir().map(|home| home.join("Library").join("Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .or_else(|| std::env::home_dir().map(|home| home.join(".config")))
    }
}

/// Reads and validates the configuration file at `path`.
fn read(path: &Path) -> Loaded {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text).map_or_else(Loaded::Broken, Loaded::Read),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Loaded::Missing,
        Err(e) => Loaded::Broken(e.to_string()),
    }
}

/// Parses configuration text, checking it against the schema.
fn parse(text: &str) -> Result<Config, String> {
    novafile::serde::from_str_with_schema(text, &Config::novafile_schema())
        .map_err(|e| e.to_string())
}

/// The settings as a NOVA value, the form patches are computed on.
fn to_value(config: &Config) -> Result<Value, String> {
    novafile::serde::to_value(config).map_err(|e| e.to_string())
}

/// A complete configuration file holding `config`.
fn full(config: &Config) -> Result<String, String> {
    let body = novafile::serde::to_string(config).map_err(|e| e.to_string())?;
    Ok(format!("{HEADER}{body}"))
}

/// The text of the file at `path` with the settings that changed from `saved` to `value` patched
/// in.
///
/// Every change sets its key, whatever the file holds there now, and adds it if the file
/// leaves it out.
fn patched(path: &Path, saved: &Value, value: &Value) -> Result<String, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    if text.trim().is_empty() {
        return novafile::serde::from_value(value.clone())
            .map_err(|e| e.to_string())
            .and_then(|config: Config| full(&config));
    }

    let file = novafile::text::parse(&text).map_err(|e| e.to_string())?;
    let patch = settings_patch(&file, saved, value);

    novafile::patch::apply_to_source(&text, &patch, &|_| Ok(()))
        .map(|edit| edit.text)
        .map_err(|e| format!("{e:?}"))
}

/// A patch that writes the settings that changed from `saved` to `value` into the file holding
/// `file`.
///
/// Every change sets its key, whatever the file holds there now. A key whose record the file
/// leaves out sets the outermost missing record instead, with all of its settings.
fn settings_patch(file: &Value, saved: &Value, value: &Value) -> Patch {
    let mut patch = Patch {
        base: None,
        ..novafile::patch::diff(saved, value)
    };
    let mut ops: Vec<Op> = Vec::new();
    for op in patch.ops.drain(..) {
        let target = missing_parent(file, &op.path).unwrap_or(op.path);
        let covered = ops.iter().any(|set| target.0.starts_with(&set.path.0));
        let Ok(new) = novafile::patch::select(value, &target) else {
            continue;
        };
        if !covered {
            ops.push(Op {
                path: target,
                kind: OpKind::Set(new),
                line: 0,
            });
        }
    }
    patch.ops = ops;

    patch
}

/// The outermost record on the way to `path` that `file` leaves out, if any.
fn missing_parent(file: &Value, path: &TextPath) -> Option<TextPath> {
    (1..path.0.len())
        .map(|len| TextPath(path.0[..len].to_vec()))
        .find(|parent| novafile::patch::select(file, parent).is_err())
}

/// Writes `text` to the file at `path` in one step, creating its directory if needed.
///
/// Unless `replace` is set, fails rather than overwrite a file that appeared since voir found
/// none, such as one the user just created by hand.
fn write(path: &Path, text: &str, replace: bool) -> Result<(), String> {
    use std::io::Write as _;

    let dir = path
        .parent()
        .ok_or("the configuration path has no directory")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    if replace {
        file.persist(path).map_err(|e| e.to_string())?;
    } else {
        file.persist_noclobber(path).map_err(|e| e.to_string())?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The configuration file at `name` in a fresh temporary directory.
    fn scratch(name: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("voir").join(name);
        (dir, path)
    }

    #[test]
    fn committed_schema_matches_the_types() {
        let derived = Config::novafile_schema().to_string();
        let committed = include_str!("../assets/config.novs");
        if std::env::var_os("VOIR_BLESS").is_some() {
            std::fs::write(
                concat!(env!("CARGO_MANIFEST_DIR"), "/assets/config.novs"),
                &derived,
            )
            .unwrap();
        }
        assert_eq!(
            committed, derived,
            "run the tests with VOIR_BLESS=1 to update it"
        );
    }

    #[test]
    fn a_new_file_holds_every_setting_and_reads_back() {
        let (_dir, path) = scratch("config.nova");
        let (mut store, loaded) = Store::open(Some(path.clone()));
        assert!(matches!(loaded, Loaded::Missing));

        let mut config = Config::default();
        config.view.minimap = false;
        store.save(&config).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("@schema voir-config@1.0.0"), "{text}");
        let read = parse(&text).unwrap();
        assert!(!read.view.minimap);
        assert_eq!(read.window.min_width, 640);
    }

    #[test]
    fn schema_defaults_match_the_rust_defaults() {
        let empty = to_value(&parse("").unwrap()).unwrap();
        assert_eq!(empty, to_value(&Config::default()).unwrap());
    }

    #[test]
    fn keys_left_out_take_their_defaults() {
        let config = parse("window:\n  min_width: 800\n").unwrap();
        assert_eq!(config.window.min_width, 800);
        assert_eq!(config.window.min_height, 440);
        assert!(config.view.seamless);
    }

    #[test]
    fn saving_adds_a_record_the_file_leaves_out() {
        let (_dir, path) = scratch("config.nova");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "# only a comment\nwindow:\n  min_width: 800\n").unwrap();
        let (mut store, loaded) = Store::open(Some(path.clone()));
        let Loaded::Read(mut config) = loaded else {
            panic!("not read")
        };

        config.view.minimap = false;
        store.save(&config).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("# only a comment"), "{saved}");
        let read = parse(&saved).unwrap();
        assert!(!read.view.minimap);
        assert!(read.view.seamless);
        assert_eq!(read.window.min_width, 800);
    }

    #[test]
    fn a_file_created_after_starting_is_not_overwritten() {
        let (_dir, path) = scratch("config.nova");
        let (mut store, _) = Store::open(Some(path.clone()));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "# just created\n").unwrap();

        assert!(store.save(&Config::default()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# just created\n");
    }

    #[test]
    fn unusable_files_are_reported_and_never_overwritten() {
        for text in [
            "window:\n  min_width: 10\n",
            "window:\n  min_width: wide\n",
            "view:\n  minimapp: false\n",
            "view: [\n",
        ] {
            let (_dir, path) = scratch("config.nova");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            let (mut store, loaded) = Store::open(Some(path.clone()));
            assert!(matches!(loaded, Loaded::Broken(_)), "{text}");

            store.save(&Config::default()).unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
    }

    #[test]
    fn saving_patches_only_changed_keys_and_keeps_comments() {
        let (_dir, path) = scratch("config.nova");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = "# mine\nwindow:\n  min_width: 800 # wide screens\nview:\n  minimap: true\n";
        std::fs::write(&path, text).unwrap();
        let (mut store, loaded) = Store::open(Some(path.clone()));
        let Loaded::Read(mut config) = loaded else {
            panic!("not read")
        };

        // Unchanged settings write nothing.
        store.save(&config).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

        config.view.checkerboard = false;
        config.window.min_height = 500;
        store.save(&config).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(
            saved.contains("# mine") && saved.contains("min_width: 800 # wide screens"),
            "{saved}"
        );
        let read = parse(&saved).unwrap();
        assert!(!read.view.checkerboard);
        assert_eq!(read.window.min_width, 800);
        assert_eq!(read.window.min_height, 500);
    }
}
