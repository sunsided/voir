use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Name-only discovery: never stat entries or open neighboring images on a network drive.
/// Cancellation is checked between entries (an in-flight OS read itself is not cancellable).
pub fn scan(
    path: &Path,
    generation: u64,
    latest: &AtomicU64,
    registry: &crate::codecs::Registry,
) -> Result<Vec<PathBuf>, String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let entries = std::fs::read_dir(parent).map_err(|e| e.to_string())?;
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_is_name_only_and_cancellable() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b.PNG", "a.jpg", "notes.txt"] {
            std::fs::write(dir.path().join(name), []).unwrap();
        }
        let selected = dir.path().join("a.jpg");
        let latest = AtomicU64::new(1);
        let files = scan(&selected, 1, &latest, &crate::codecs::Registry::default()).unwrap();
        assert_eq!(files, vec![selected.clone(), dir.path().join("b.PNG")]);
        assert!(
            scan(&selected, 0, &latest, &crate::codecs::Registry::default())
                .unwrap()
                .is_empty()
        );
    }
}
