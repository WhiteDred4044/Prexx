use crate::{
    engine,
    model::{Mode, Options, Settings},
    storage::ReportRow,
};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Condvar, Mutex,
    },
};

#[derive(Clone)]
pub struct Job {
    pub path: PathBuf,
    pub options: Options,
    pub relative_dir: PathBuf,
    pub mode: Option<Mode>,
}
pub enum Event {
    Started(usize),
    Progress(usize, f64, f64),
    Finished(usize, ReportRow),
    Failed(usize, String),
    Complete,
}
#[derive(Clone, Default)]
pub struct Control {
    cancel: Arc<AtomicBool>,
    pause: Arc<(Mutex<bool>, Condvar)>,
}
impl Control {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.resume();
    }
    pub fn pause(&self) {
        let (lock, _) = &*self.pause;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
    }
    pub fn resume(&self) {
        let (lock, cv) = &*self.pause;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = false;
        cv.notify_all();
    }
    fn ready(&self) -> bool {
        let (lock, cv) = &*self.pause;
        let mut paused = lock.lock().unwrap_or_else(|e| e.into_inner());
        while *paused && !self.cancel.load(Ordering::Relaxed) {
            paused = cv.wait(paused).unwrap_or_else(|e| e.into_inner());
        }
        !self.cancel.load(Ordering::Relaxed)
    }
}
pub fn start(
    jobs: Vec<Job>,
    mode: Mode,
    settings: Settings,
    dry_run: bool,
) -> (Control, mpsc::Receiver<Event>) {
    let _ = crate::storage::log("INFO", &format!("Batch started with {} files", jobs.len()));
    let control = Control::default();
    let (tx, rx) = mpsc::channel();
    let shared = Arc::new(Mutex::new(
        jobs.into_iter().enumerate().collect::<VecDeque<_>>(),
    ));
    let workers = settings
        .workers
        .clamp(1, 16)
        .min((settings.memory_budget_mib / 256).max(1));
    let c = control.clone();
    std::thread::spawn(move || {
        let mut handles = Vec::new();
        for _ in 0..workers {
            let (queue, tx, c, settings) =
                (shared.clone(), tx.clone(), c.clone(), settings.clone());
            handles.push(std::thread::spawn(move || {
                while c.ready() {
                    let job = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                    let Some((index, job)) = job else {
                        break;
                    };
                    let _ = tx.send(Event::Started(index));
                    let start = std::time::Instant::now();
                    let bytes = std::fs::metadata(&job.path).map(|m| m.len()).unwrap_or(0);
                    let mut settings = settings.clone();
                    if settings.preserve_tree && !settings.output.as_os_str().is_empty() {
                        settings.output.push(&job.relative_dir);
                    }
                    let mut progress = |fraction: f64| {
                        let rate = bytes as f64 * fraction
                            / start.elapsed().as_secs_f64().max(0.001)
                            / 1_048_576.0;
                        let _ = tx.send(Event::Progress(index, fraction, rate));
                    };
                    match engine::process_with_progress(
                        &job.path,
                        &job.options,
                        job.mode.unwrap_or(mode),
                        &settings,
                        &c.cancel,
                        dry_run,
                        &mut progress,
                    ) {
                        Ok(row) => {
                            let _ = tx.send(Event::Finished(index, row));
                        }
                        Err(e) => {
                            let _ = crate::storage::log("ERROR", &e.to_string());
                            let _ = tx.send(Event::Failed(index, e.to_string()));
                        }
                    }
                }
            }));
        }
        for h in handles {
            let _ = h.join();
        }
        let _ = crate::storage::log("INFO", "Batch finished");
        let _ = tx.send(Event::Complete);
    });
    (control, rx)
}
pub fn collect(path: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_file() {
        files.push(path.to_owned());
    } else if meta.is_dir() {
        for entry in std::fs::read_dir(path)? {
            collect(&entry?.path(), files)?;
        }
    }
    Ok(())
}
