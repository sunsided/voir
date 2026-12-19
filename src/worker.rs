use crate::{
    catalog,
    imaging::{self, Edit, Loaded, Pixels},
};
use std::{
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
};

/// One pending request, regardless of key-repeat speed. In-flight work is bounded by worker count.
pub(crate) struct Latest<T> {
    state: Mutex<(Option<T>, bool)>,
    wake: Condvar,
}
impl<T> Latest<T> {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new((None, false)),
            wake: Condvar::new(),
        }
    }
    pub(crate) fn put(&self, value: T) {
        self.state.lock().unwrap().0 = Some(value);
        self.wake.notify_one();
    }
    pub(crate) fn take(&self) -> Option<T> {
        let mut state = self.state.lock().unwrap();
        loop {
            if state.1 {
                return None;
            }
            if let Some(value) = state.0.take() {
                return Some(value);
            }
            state = self.wake.wait(state).unwrap();
        }
    }
    pub(crate) fn close(&self) {
        self.state.lock().unwrap().1 = true;
        self.wake.notify_all();
    }
}

pub enum Event {
    Preview(u64, eframe::egui::ColorImage),
    Loaded(u64, PathBuf, Result<Loaded, String>),
    /// Every frame of the image a [`Event::Loaded`] with the same id brought, if it is animated.
    Animation(u64, Result<Arc<imaging::Animation>, String>),
    Catalog(u64, Result<Vec<PathBuf>, String>),
    Edited(u64, Result<Arc<Pixels>, String>),
    Saved(u64, u64, PathBuf, Result<(), String>),
    OpenDialog(Option<PathBuf>),
    SaveDialog(Result<Option<(PathBuf, bool)>, String>),
    /// A file left the disk through [`Backend::delete`], or failed to.
    Deleted(PathBuf, Removal, Result<(), String>),
}

/// How [`Backend::delete`] removes a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removal {
    /// Into the system trash, so the file can be restored.
    Trash,
    /// Unlinked for good; used only after the trash refused the file.
    Permanent,
}

pub struct SaveJob {
    pub id: u64,
    pub revision: u64,
    pub path: PathBuf,
    pub pixels: Arc<Pixels>,
    pub codec: crate::codecs::Codec,
    pub options: crate::codecs::ExportOptions,
    pub overwrite: bool,
}

pub struct Backend {
    pub registry: Arc<crate::codecs::Registry>,
    pub events: Receiver<Event>,
    sender: Sender<Event>,
    loads: Arc<Latest<(u64, PathBuf)>>,
    scans: Arc<Latest<(u64, PathBuf)>>,
    latest_load: Arc<AtomicU64>,
    latest_scan: Arc<AtomicU64>,
    repaint: Arc<dyn Fn() + Send + Sync>,
}

fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
        Err("The codec failed unexpectedly; this image could not be processed".into())
    })
}

impl Backend {
    pub fn new(repaint: impl Fn() + Send + Sync + 'static) -> Self {
        Self::with_registry(crate::codecs::Registry::default(), repaint)
    }
    pub fn with_registry(
        registry: crate::codecs::Registry,
        repaint: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let registry = Arc::new(registry);
        let (sender, events) = mpsc::channel();
        let loads = Arc::new(Latest::<(u64, PathBuf)>::new());
        let scans = Arc::new(Latest::<(u64, PathBuf)>::new());
        let latest_load = Arc::new(AtomicU64::new(0));
        let latest_scan = Arc::new(AtomicU64::new(0));
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(repaint);
        for n in 0..2 {
            let registry = registry.clone();
            let (queue, tx, latest, wake) = (
                loads.clone(),
                sender.clone(),
                latest_load.clone(),
                repaint.clone(),
            );
            std::thread::Builder::new()
                .name(format!("voir-decode-{n}"))
                .spawn(move || {
                    while let Some((id, path)) = queue.take() {
                        if latest.load(Ordering::Relaxed) != id {
                            continue;
                        }
                        let preview = |image: image::DynamicImage| {
                            if latest.load(Ordering::Relaxed) == id {
                                let size = [image.width() as usize, image.height() as usize];
                                let color = eframe::egui::ColorImage::from_rgba_unmultiplied(
                                    size,
                                    &image.into_rgba8(),
                                );
                                let _ = tx.send(Event::Preview(id, color));
                                wake();
                            }
                        };
                        let result = guarded(|| registry.load_with_preview(&path, Some(&preview)));
                        let still = result.is_ok();
                        if latest.load(Ordering::Relaxed) == id {
                            if tx.send(Event::Loaded(id, path.clone(), result)).is_err() {
                                break;
                            }
                            wake();
                        }
                        // The still image shows first; frames follow while it is still wanted.
                        let wanted = || latest.load(Ordering::Relaxed) == id;
                        if still && wanted() {
                            let frames = guarded(|| imaging::animation(&path, &wanted));
                            if let Some(frames) = frames.transpose()
                                && wanted()
                            {
                                if tx.send(Event::Animation(id, frames.map(Arc::new))).is_err() {
                                    break;
                                }
                                wake();
                            }
                        }
                    }
                })
                .expect("start decoder worker");
        }
        {
            let registry = registry.clone();
            let (queue, tx, latest, wake) = (
                scans.clone(),
                sender.clone(),
                latest_scan.clone(),
                repaint.clone(),
            );
            std::thread::Builder::new()
                .name("voir-directory".into())
                .spawn(move || {
                    while let Some((id, path)) = queue.take() {
                        let result = catalog::scan(catalog::folder(&path), id, &latest, &registry);
                        if latest.load(Ordering::Relaxed) == id {
                            if tx.send(Event::Catalog(id, result)).is_err() {
                                break;
                            }
                            wake();
                        }
                    }
                })
                .expect("start directory worker");
        }
        Self {
            registry,
            events,
            sender,
            loads,
            scans,
            latest_load,
            latest_scan,
            repaint,
        }
    }
    pub fn load(&self, id: u64, path: PathBuf) {
        self.latest_load.store(id, Ordering::Relaxed);
        self.loads.put((id, path));
    }
    pub fn scan(&self, id: u64, path: PathBuf) {
        self.latest_scan.store(id, Ordering::Relaxed);
        self.scans.put((id, path));
    }
    fn spawn(&self, work: impl FnOnce() -> Event + Send + 'static) {
        let (tx, wake) = (self.sender.clone(), self.repaint.clone());
        std::thread::spawn(move || {
            let _ = tx.send(work());
            wake();
        });
    }
    pub fn edit(&self, id: u64, pixels: Arc<Pixels>, op: Edit) {
        self.spawn(move || Event::Edited(id, guarded(|| imaging::edit(&pixels.image, op))));
    }
    pub fn save(&self, job: SaveJob) {
        self.spawn(move || {
            let result = guarded(|| {
                imaging::save(
                    &job.path,
                    &job.pixels,
                    job.codec,
                    job.options,
                    job.overwrite,
                )
            });
            Event::Saved(job.id, job.revision, job.path, result)
        });
    }
    /// Removes `path` off the UI thread: trash on slow or network drives can copy the whole file.
    pub fn delete(&self, path: PathBuf, removal: Removal) {
        self.spawn(move || {
            let result = match removal {
                Removal::Trash => trash::delete(&path).map_err(|e| e.to_string()),
                Removal::Permanent => std::fs::remove_file(&path).map_err(|e| e.to_string()),
            };
            Event::Deleted(path, removal, result)
        });
    }
    pub fn open_dialog(&self) {
        let extensions = self.registry.extensions();
        self.spawn(move || {
            Event::OpenDialog(
                rfd::FileDialog::new()
                    .add_filter("Images", &extensions)
                    .pick_file(),
            )
        });
    }
    pub fn save_dialog(&self, filename: String, extension: &'static str) {
        self.spawn(move || {
            let result = rfd::FileDialog::new()
                .set_file_name(filename)
                .add_filter("Output image", &[extension])
                .save_file()
                .map(|mut path| {
                    path.set_extension(extension);
                    let exists = path.try_exists().map_err(|e| e.to_string())?;
                    Ok((path, exists))
                })
                .transpose();
            Event::SaveDialog(result)
        });
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        self.loads.close();
        self.scans.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_requests_are_coalesced() {
        let queue = Latest::new();
        for i in 0..10_000 {
            queue.put(i);
        }
        assert_eq!(queue.take(), Some(9_999));
        queue.close();
        assert_eq!(queue.take(), None);
    }
    #[test]
    fn load_does_not_depend_on_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("one.png");
        image::RgbaImage::new(2, 2).save(&path).unwrap();
        let backend = Backend::new(|| {});
        backend.load(1, path.clone());
        match backend
            .events
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
        {
            Event::Loaded(1, actual, Ok(_)) => assert_eq!(path, actual),
            _ => panic!("expected independently decoded image"),
        }
    }
    #[test]
    fn permanent_delete_removes_the_file_and_reports_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gone.png");
        std::fs::write(&path, []).unwrap();
        let backend = Backend::new(|| {});
        backend.delete(path.clone(), Removal::Permanent);
        match backend
            .events
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
        {
            Event::Deleted(actual, Removal::Permanent, Ok(())) => assert_eq!(path, actual),
            _ => panic!("expected a successful permanent delete"),
        }
        assert!(!path.exists());
    }
}
