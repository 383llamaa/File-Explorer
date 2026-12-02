use crossbeam_channel::{unbounded, Receiver};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, atomic::{AtomicBool, Ordering}},
    thread,
    time::Instant,
};

#[derive(Clone, Debug)]
pub enum TransferEvent {
    Started { total: usize },
    Progress { current: usize, total: usize, bytes: u64, speed: f64, current_name: String },
    Finished { copied: usize, errors: Vec<String>, cancelled: bool },
}

pub struct TransferTask {
    pub rx: Receiver<TransferEvent>,
    cancel: Arc<AtomicBool>,
}

impl TransferTask {
    pub fn cancel(&self) { self.cancel.store(true, Ordering::Relaxed); }
}

pub fn start_copy(sources: Vec<PathBuf>, destination: PathBuf, move_files: bool) -> TransferTask {
    let (tx, rx) = unbounded();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    thread::Builder::new().name("lumen-transfer".into()).spawn(move || {
        let total = sources.len();
        let _ = tx.send(TransferEvent::Started { total });
        let mut copied = 0usize;
        let mut errors = Vec::new();
        let started = Instant::now();
        let mut bytes = 0u64;

        for (index, source) in sources.iter().enumerate() {
            if worker_cancel.load(Ordering::Relaxed) { break; }
            let Some(name) = source.file_name() else { continue };
            let target = destination.join(name);
            let result = if source.is_dir() {
                copy_directory(source, &target, &worker_cancel, &mut bytes)
            } else {
                copy_file(source, &target, &worker_cancel, &mut bytes)
            };
            match result {
                Ok(()) => {
                    copied += 1;
                    if move_files {
                        let remove = if source.is_dir() { fs::remove_dir_all(source) } else { fs::remove_file(source) };
                        if let Err(e) = remove { errors.push(format!("Copied, but could not remove {}: {e}", source.display())); }
                    }
                }
                Err(e) => errors.push(format!("{}: {e}", source.display())),
            }
            let elapsed = started.elapsed().as_secs_f64().max(0.001);
            let _ = tx.send(TransferEvent::Progress {
                current: index + 1, total, bytes, speed: bytes as f64 / elapsed,
                current_name: name.to_string_lossy().into_owned(),
            });
        }
        let _ = tx.send(TransferEvent::Finished {
            copied, errors, cancelled: worker_cancel.load(Ordering::Relaxed),
        });
    }).expect("failed to start transfer worker");
    TransferTask { rx, cancel }
}

fn copy_file(src: &Path, dst: &Path, cancel: &AtomicBool, bytes: &mut u64) -> anyhow::Result<()> {
    if cancel.load(Ordering::Relaxed) { anyhow::bail!("Cancelled"); }
    if dst.exists() { anyhow::bail!("Destination already exists"); }
    if let Some(parent) = dst.parent() { fs::create_dir_all(parent)?; }
    let mut input = File::open(src)?;
    let mut output = OpenOptions::new().write(true).create_new(true).open(dst)?;
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) { drop(output); let _ = fs::remove_file(dst); anyhow::bail!("Cancelled"); }
        let n = input.read(&mut buffer)?;
        if n == 0 { break; }
        output.write_all(&buffer[..n])?;
        *bytes += n as u64;
    }
    output.flush()?;
    Ok(())
}

fn copy_directory(src: &Path, dst: &Path, cancel: &AtomicBool, bytes: &mut u64) -> anyhow::Result<()> {
    if dst.exists() { anyhow::bail!("Destination already exists"); }
    fs::create_dir_all(dst)?;
    for item in walkdir::WalkDir::new(src) {
        if cancel.load(Ordering::Relaxed) { let _ = fs::remove_dir_all(dst); anyhow::bail!("Cancelled"); }
        let item = item?;
        let relative = item.path().strip_prefix(src)?;
        let target = dst.join(relative);
        if item.file_type().is_dir() { fs::create_dir_all(&target)?; }
        else if item.file_type().is_file() { copy_file(item.path(), &target, cancel, bytes)?; }
    }
    Ok(())
}
