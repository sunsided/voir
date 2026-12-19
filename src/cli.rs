//! Command-line parsing for the `voir` binary.
//!
//! Only a handful of flags exist, so a small hand-written parser keeps the binary free of an
//! argument-parsing dependency while still treating flags as flags and not as image paths.

use std::{ffi::OsString, path::PathBuf};

/// One-line usage, shown in the help text and after a usage error.
pub const USAGE: &str = "Usage: voir [--software] [--] [IMAGE | FOLDER]";

/// What the command line asks the binary to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// Open the viewer, with the image to show first, if any.
    Run {
        /// The image to open, or a folder to open the first image of; relative paths are resolved
        /// against the working directory later.
        path: Option<PathBuf>,
        /// Select a CPU rendering adapter instead of a GPU.
        software: bool,
    },
    /// Print the help text and exit.
    Help,
    /// Print the version and exit.
    Version,
}

/// Parses the arguments after the program name.
///
/// A lone `--` ends option parsing, so an image whose name starts with `-` can still be opened.
///
/// # Errors
///
/// Returns a message for an unknown option or for more than one image path.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut path = None;
    let mut software = false;
    let mut options_done = false;
    for arg in args {
        if !options_done && arg.to_string_lossy().starts_with('-') && arg != "-" {
            match arg.to_string_lossy().as_ref() {
                "--" => options_done = true,
                "--software" => software = true,
                "-h" | "--help" => return Ok(Command::Help),
                "-V" | "--version" => return Ok(Command::Version),
                other => return Err(format!("unknown option '{other}'")),
            }

            continue;
        }

        if path.is_some() {
            return Err("only one image can be opened at a time".into());
        }

        path = Some(PathBuf::from(arg));
    }

    Ok(Command::Run { path, software })
}

/// The text `voir --help` prints.
pub fn help() -> String {
    format!(
        "voir {version} — a quiet, fast image viewer

{USAGE}

Options:
  --software     Select a CPU rendering adapter (e.g. Mesa lavapipe).
  -h, --help     Print this help and exit.
  -V, --version  Print the version and exit.
  --             Treat every following argument as a path.

Drop an image or press Ctrl+O to open. Ctrl+, edits keyboard shortcuts.",
        version = env!("CARGO_PKG_VERSION")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses string arguments, for brevity.
    fn run(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn flags_are_not_taken_for_paths() {
        assert_eq!(run(&["--version"]), Ok(Command::Version));
        assert_eq!(run(&["-V"]), Ok(Command::Version));
        assert_eq!(run(&["image.png", "-h"]), Ok(Command::Help));
        assert!(run(&["--verbose"]).unwrap_err().contains("--verbose"));
        assert!(run(&["-x"]).is_err());
    }

    #[test]
    fn paths_and_the_option_terminator() {
        assert_eq!(
            run(&["--software", "a.png"]),
            Ok(Command::Run {
                path: Some("a.png".into()),
                software: true
            })
        );
        assert_eq!(
            run(&["--", "-dash.png"]),
            Ok(Command::Run {
                path: Some("-dash.png".into()),
                software: false
            })
        );
        assert_eq!(
            run(&[]),
            Ok(Command::Run {
                path: None,
                software: false
            })
        );
        assert!(run(&["a.png", "b.png"]).is_err());
    }
}
