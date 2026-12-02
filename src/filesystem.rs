use std::{fs, path::{Path, PathBuf}, time::SystemTime};
use crossbeam_channel::Sender;

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub hidden: bool,
}

#[derive(Clone, Debug)]
pub enum ScanMessage {
    Entry(Entry),
    Finished(Result<(), String>),
}

pub fn scan_async(path: PathBuf, tx: Sender<ScanMessage>) {
    std::thread::spawn(move || {
        let result = (|| -> anyhow::Result<()> {
            let read = fs::read_dir(&path)?;
            for item in read {
                let item = item?;
                let p = item.path();
                let meta = match item.metadata() {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                let name = item.file_name().to_string_lossy().into_owned();
                let hidden = name.starts_with('.');
                let entry = Entry {
                    path: p,
                    name,
                    is_dir: meta.is_dir(),
                    size: if meta.is_file() { meta.len() } else { 0 },
                    modified: meta.modified().ok(),
                    hidden,
                };
                if tx.send(ScanMessage::Entry(entry)).is_err() { return Ok(()); }
            }
            Ok(())
        })();
        let _ = tx.send(ScanMessage::Finished(result.map_err(|e| e.to_string())));
    });
}

pub fn create_folder(parent: &Path, name: &str) -> anyhow::Result<PathBuf> {
    validate_name(name)?;
    let path = parent.join(name);
    fs::create_dir(&path)?;
    Ok(path)
}

pub fn create_file(parent: &Path, name: &str) -> anyhow::Result<PathBuf> {
    validate_name(name)?;
    let path = parent.join(name);
    fs::File::create(&path)?;
    Ok(path)
}

pub fn rename(path: &Path, new_name: &str) -> anyhow::Result<PathBuf> {
    validate_name(new_name)?;
    let parent = path.parent().ok_or_else(|| anyhow::anyhow!("Cannot rename this location"))?;
    let target = parent.join(new_name);
    if target.exists() { anyhow::bail!("An item with that name already exists"); }
    fs::rename(path, &target)?;
    Ok(target)
}

pub fn delete_to_recycle_bin(path: &Path) -> anyhow::Result<()> {
    trash::delete(path)?;
    Ok(())
}

pub fn validate_name(name: &str) -> anyhow::Result<()> {
    if name.trim().is_empty() || name == "." || name == ".." ||
        name.contains('/') || name.contains('\\') {
        anyhow::bail!("Enter a valid file or folder name");
    }
    Ok(())
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 { format!("{bytes} B") } else { format!("{value:.1} {}", UNITS[unit]) }
}

pub fn open_path(path: &Path) -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    { std::process::Command::new("explorer").arg(path).spawn()?; }
    #[cfg(target_os = "macos")]
    { std::process::Command::new("open").arg(path).spawn()?; }
    #[cfg(all(unix, not(target_os = "macos")))]
    { std::process::Command::new("xdg-open").arg(path).spawn()?; }
    Ok(())
}
