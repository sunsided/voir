use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// The folder [`scan`] lists for the image at `path`.
pub fn folder(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// The supported images in `folder`, sorted by path.
///
/// Name-only discovery: never stat entries or open neighboring images on a network drive.
/// Cancellation is checked between entries (an in-flight OS read itself is not cancellable).
pub fn scan(
    folder: &Path,
    generation: u64,
    latest: &AtomicU64,
    registry: &crate::codecs::Registry,
) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(folder).map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for entry in entries {
        if latest.load(Ordering::Relaxed) != generation {
            return Ok(Vec::new());
        }
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if registry.supports(&path) {
            files.push(path);
        }
    }
    files.sort_unstable();
    Ok(files)
}

/// Index of the image `delta` steps from `current` in the sorted `files` that [`scan`] returns.
///
/// An image in the list clamps at either end and yields `None` when the step goes nowhere.
/// An image missing from the list, such as one just deleted, steps from the gap it left,
/// so the next and previous images are its former neighbors; past either end yields `None`.
pub fn neighbor(files: &[PathBuf], current: &Path, delta: isize) -> Option<usize> {
    let last = files.len().checked_sub(1)?;
    match files.binary_search_by(|p| p.as_path().cmp(current)) {
        Ok(index) => {
            let target = index.saturating_add_signed(delta).min(last);
            (target != index).then_some(target)
        }
        Err(gap) => {
            let target = if delta > 0 {
                gap.checked_add_signed(delta - 1)
            } else {
                gap.checked_add_signed(delta)
            };
            target.filter(|&t| t <= last)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neighbor_steps_through_the_list_and_across_gaps() {
        let files: Vec<PathBuf> = ["a", "c", "e"].iter().map(PathBuf::from).collect();
        let at = |name: &str, delta| neighbor(&files, Path::new(name), delta);
        assert_eq!(at("c", 1), Some(2));
        assert_eq!(at("c", -1), Some(0));
        assert_eq!(at("e", 1), None);
        assert_eq!(at("a", -5), None);
        assert_eq!(at("a", 5), Some(2));
        assert_eq!(at("d", 1), Some(2));
        assert_eq!(at("d", -1), Some(1));
        assert_eq!(at("f", 1), None);
        assert_eq!(at("f", -1), Some(2));
        assert_eq!(at("0", -1), None);
        assert_eq!(neighbor(&[], Path::new("a"), 1), None);
    }
    #[test]
    fn folder_of_a_bare_name_is_the_working_directory() {
        assert_eq!(folder(Path::new("a.png")), Path::new("."));
        assert_eq!(folder(Path::new("x/a.png")), Path::new("x"));
    }
    #[test]
    fn discovery_is_name_only_and_cancellable() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b.PNG", "a.jpg", "notes.txt"] {
            std::fs::write(dir.path().join(name), []).unwrap();
        }
        let selected = dir.path().join("a.jpg");
        let latest = AtomicU64::new(1);
        let files = scan(
            folder(&selected),
            1,
            &latest,
            &crate::codecs::Registry::default(),
        )
        .unwrap();
        assert_eq!(files, vec![selected.clone(), dir.path().join("b.PNG")]);
        assert!(
            scan(dir.path(), 0, &latest, &crate::codecs::Registry::default())
                .unwrap()
                .is_empty()
        );
    }
}
