use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Tab {
    pub path: PathBuf,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
}

impl Tab {
    pub fn new(path: PathBuf) -> Self {
        Self { path, back: Vec::new(), forward: Vec::new() }
    }

    pub fn navigate(&mut self, path: PathBuf) {
        if path == self.path { return; }
        self.back.push(self.path.clone());
        self.path = path;
        self.forward.clear();
    }

    pub fn go_back(&mut self) {
        if let Some(previous) = self.back.pop() {
            self.forward.push(self.path.clone());
            self.path = previous;
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(next) = self.forward.pop() {
            self.back.push(self.path.clone());
            self.path = next;
        }
    }

    pub fn parent(&self) -> Option<PathBuf> {
        self.path.parent().map(Path::to_path_buf)
    }
}
