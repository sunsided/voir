use crate::imaging::Pixels;
use crate::metadata::Metadata;
use std::{collections::VecDeque, path::PathBuf, sync::Arc};

const HISTORY_BYTES: usize = 256 * 1024 * 1024;
/// `saved_revision` of a document whose file is gone; no real revision ever reaches it.
const NOT_ON_DISK: u64 = u64::MAX;

#[derive(Clone)]
struct Version {
    pixels: Arc<Pixels>,
    revision: u64,
}

pub struct Document {
    pub path: PathBuf,
    pub pixels: Arc<Pixels>,
    pub metadata: Metadata,
    pub revision: u64,
    pub saved_revision: u64,
    /// Other revisions that show the file on disk unchanged: renders of the same source with
    /// other display settings, such as another palette of an indexed image.
    unchanged: Vec<u64>,
    next_revision: u64,
    undo: VecDeque<Version>,
    redo: Vec<Version>,
}

impl Document {
    pub fn new(path: PathBuf, pixels: Arc<Pixels>, metadata: Metadata) -> Self {
        Self {
            path,
            pixels,
            metadata,
            revision: 0,
            saved_revision: 0,
            unchanged: Vec::new(),
            next_revision: 1,
            undo: VecDeque::new(),
            redo: Vec::new(),
        }
    }
    pub fn dirty(&self) -> bool {
        self.revision != self.saved_revision && !self.unchanged.contains(&self.revision)
    }
    /// Records that `revision` was written to the document's file.
    pub fn mark_saved(&mut self, revision: u64) {
        self.saved_revision = revision;
        self.unchanged.clear();
    }
    /// Records that the file was deleted, so every revision counts as unsaved until saved again.
    pub fn mark_deleted(&mut self) {
        self.saved_revision = NOT_ON_DISK;
        self.unchanged.clear();
    }
    /// Like [`Self::edit`], for `pixels` that render the same source with other display
    /// settings: when the document had no unsaved changes, the new revision has none either.
    pub fn render(&mut self, pixels: Arc<Pixels>) {
        let clean = !self.dirty();
        self.edit(pixels);
        if clean {
            self.unchanged.push(self.revision);
        }
    }
    fn current(&self) -> Version {
        Version {
            pixels: self.pixels.clone(),
            revision: self.revision,
        }
    }
    pub fn edit(&mut self, pixels: Arc<Pixels>) {
        self.undo.push_back(self.current());
        self.redo.clear();
        let mut bytes: usize = self
            .undo
            .iter()
            .map(|v| v.pixels.image.as_raw().len())
            .sum();
        while bytes > HISTORY_BYTES || self.undo.len() > 16 {
            if let Some(old) = self.undo.pop_front() {
                bytes -= old.pixels.image.as_raw().len();
            }
        }
        self.pixels = pixels;
        self.revision = self.next_revision;
        self.next_revision += 1;
    }
    pub fn undo(&mut self) -> bool {
        if let Some(v) = self.undo.pop_back() {
            self.redo.push(self.current());
            self.pixels = v.pixels;
            self.revision = v.revision;
            true
        } else {
            false
        }
    }
    pub fn redo(&mut self) -> bool {
        if let Some(v) = self.redo.pop() {
            self.undo.push_back(self.current());
            self.pixels = v.pixels;
            self.revision = v.revision;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pixels(v: u8) -> Arc<Pixels> {
        Arc::new(Pixels::new(image::RgbaImage::from_pixel(
            2,
            2,
            image::Rgba([v, 0, 0, 255]),
        )))
    }
    #[test]
    fn dirty_tracks_saved_revision_across_history_and_branching() {
        let mut doc = Document::new("x.png".into(), pixels(0), Metadata::default());
        doc.edit(pixels(1));
        assert!(doc.dirty());
        doc.mark_saved(doc.revision);
        doc.undo();
        assert!(doc.dirty());
        doc.redo();
        assert!(!doc.dirty());
        doc.undo();
        doc.edit(pixels(2));
        assert!(doc.dirty());
        assert!(!doc.redo());
    }
    #[test]
    fn deleted_file_stays_dirty_until_saved() {
        let mut doc = Document::new("x.png".into(), pixels(0), Metadata::default());
        doc.mark_deleted();
        assert!(doc.dirty());
        doc.edit(pixels(1));
        doc.undo();
        assert!(doc.dirty());
        doc.mark_saved(doc.revision);
        assert!(!doc.dirty());
    }
    #[test]
    fn renders_of_a_clean_document_stay_clean_until_another_save() {
        let mut doc = Document::new("x.lbm".into(), pixels(0), Metadata::default());
        doc.render(pixels(1));
        assert!(!doc.dirty());
        doc.edit(pixels(2));
        assert!(doc.dirty());
        doc.render(pixels(3));
        assert!(doc.dirty());
        doc.undo();
        doc.undo();
        assert!(!doc.dirty());
        doc.mark_saved(doc.revision);
        doc.undo();
        assert!(doc.dirty());
    }
}
