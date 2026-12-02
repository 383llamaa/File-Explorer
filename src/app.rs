use crate::{filesystem::{self, Entry, ScanMessage}, navigation::Tab, settings::Settings, transfer::{self, TransferEvent, TransferTask}};
use crossbeam_channel::{unbounded, Receiver};
use eframe::egui;
use std::{path::PathBuf, time::UNIX_EPOCH};

pub struct LumenApp {
    tabs: Vec<Tab>,
    active: usize,
    entries: Vec<Entry>,
    scan_rx: Option<Receiver<ScanMessage>>,
    loading: bool,
    selected: Option<PathBuf>,
    clipboard: Vec<PathBuf>,
    clipboard_move: bool,
    address: String,
    search: String,
    status: String,
    settings: Settings,
    new_name: String,
    rename_name: String,
    show_new_folder: bool,
    show_new_file: bool,
    show_rename: bool,
    transfer: Option<TransferTask>,
    transfer_status: String,
    transfer_progress: f32,
    transfer_cancelled: bool,
    show_properties: bool,
    sort_mode: String,
}

impl LumenApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let settings = Settings::load();
        // A restrained, high-contrast theme with comfortable spacing.
        let mut visuals = if settings.dark_mode { egui::Visuals::dark() } else { egui::Visuals::light() };
        if settings.dark_mode {
            visuals.panel_fill = egui::Color32::from_rgb(19, 22, 29);
            visuals.window_fill = egui::Color32::from_rgb(24, 28, 36);
            visuals.extreme_bg_color = egui::Color32::from_rgb(13, 16, 22);
            visuals.faint_bg_color = egui::Color32::from_rgb(30, 35, 44);
            visuals.selection.bg_fill = egui::Color32::from_rgb(48, 91, 145);
            visuals.widgets.active.bg_fill = egui::Color32::from_rgb(55, 112, 178);
            visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(42, 53, 68);
            visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(31, 37, 47);
        }
        cc.egui_ctx.set_visuals(visuals);
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(8.0, 7.0);
        style.spacing.button_padding = egui::vec2(10.0, 6.0);
        cc.egui_ctx.set_style(style);
        let initial = std::env::var_os("USERPROFILE").map(PathBuf::from)
            .filter(|p| p.exists()).or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        let mut app = Self {
            tabs: vec![Tab::new(initial.clone())], active: 0, entries: Vec::new(),
            scan_rx: None, loading: false, selected: None, clipboard: Vec::new(),
            clipboard_move: false, address: initial.display().to_string(), search: String::new(),
            status: "Ready".into(), settings, new_name: String::new(), rename_name: String::new(),
            show_new_folder: false, show_new_file: false, show_rename: false,
            transfer: None, transfer_status: String::new(), transfer_progress: 0.0,
            transfer_cancelled: false, show_properties: false, sort_mode: "Name".into(),
        };
        app.refresh();
        app
    }

    fn path(&self) -> PathBuf { self.tabs[self.active].path.clone() }

    fn refresh(&mut self) {
        self.entries.clear();
        let (tx, rx) = unbounded();
        self.scan_rx = Some(rx);
        self.loading = true;
        filesystem::scan_async(self.path(), tx);
    }

    fn navigate(&mut self, path: PathBuf) {
        if path.is_dir() {
            self.tabs[self.active].navigate(path.clone());
            self.address = path.display().to_string();
            self.selected = None;
            self.search.clear();
            self.refresh();
        } else {
            self.status = "That location is not a directory".into();
        }
    }

    fn paste(&mut self) {
        if self.clipboard.is_empty() { return; }
        let task = transfer::start_copy(self.clipboard.clone(), self.path(), self.clipboard_move);
        self.transfer = Some(task);
        self.transfer_status = "Starting transfer…".into();
        self.transfer_progress = 0.0;
    }

    fn selected_path(&self) -> Option<PathBuf> { self.selected.clone() }

    fn poll_background(&mut self, ctx: &egui::Context) {
        if let Some(rx) = self.scan_rx.clone() {
            let mut scan_finished = false;
            while let Ok(message) = rx.try_recv() {
                match message {
                    ScanMessage::Entry(entry) => self.entries.push(entry),
                    ScanMessage::Finished(result) => {
                        self.loading = false;
                        if let Err(e) = result { self.status = e; }
                        self.entries.sort_by(|a,b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
                        scan_finished = true;
                        break;
                    }
                }
            }
            if scan_finished { self.scan_rx = None; }
        }
        let mut finished = false;
        if let Some(task) = &self.transfer {
            while let Ok(event) = task.rx.try_recv() {
                match event {
                    TransferEvent::Started { total } => self.transfer_status = format!("Transferring {total} item(s)…"),
                    TransferEvent::Progress { current, total, bytes, speed, current_name } => {
                        self.transfer_progress = if total == 0 { 1.0 } else { current as f32 / total as f32 };
                        self.transfer_status = format!("{current}/{total} · {current_name} · {} copied · {}/s",
                            filesystem::format_size(bytes), filesystem::format_size(speed as u64));
                    }
                    TransferEvent::Finished { copied, errors, cancelled } => {
                        self.transfer_cancelled = cancelled;
                        self.transfer_status = if errors.is_empty() {
                            format!("Finished · {copied} item(s) copied{}", if cancelled { " · cancelled" } else { "" })
                        } else { format!("Finished with {copied} copied and {} error(s)", errors.len()) };
                        if !errors.is_empty() { self.status = errors.join(" | "); }
                        finished = true;
                    }
                }
            }
        }
        if finished { self.transfer = None; self.refresh(); }
        if self.loading || self.transfer.is_some() { ctx.request_repaint_after(std::time::Duration::from_millis(40)); }
    }


    fn copy_selected_path(&mut self, ctx: &egui::Context) {
        if let Some(path) = self.selected_path() {
            ctx.copy_text(path.display().to_string());
            self.status = "Path copied to clipboard".into();
        }
    }

    fn open_terminal_here(&mut self) {
        let path = self.path();
        #[cfg(windows)]
        let result = std::process::Command::new("cmd")
            .args(["/K", &format!("cd /d \"{}\"", path.display())])
            .current_dir(&path).spawn();
        #[cfg(not(windows))]
        let result = std::process::Command::new("sh")
            .arg("-lc").arg("exec $SHELL")
            .current_dir(&path).spawn();
        match result {
            Ok(_) => self.status = "Terminal opened in this folder".into(),
            Err(e) => self.status = format!("Could not open terminal: {e}"),
        }
    }

    fn sort_entries(&self, entries: &mut [Entry]) {
        match self.sort_mode.as_str() {
            "Size" => entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| b.size.cmp(&a.size))),
            "Date modified" => entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| b.modified.cmp(&a.modified))),
            "Type" => entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| {
                a.path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
                    .cmp(&b.path.extension().unwrap_or_default().to_string_lossy().to_lowercase())
            })),
            _ => entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))),
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.tabs[self.active].back.is_empty(), egui::Button::new("←")).clicked() {
                self.tabs[self.active].go_back(); self.address = self.path().display().to_string(); self.refresh();
            }
            if ui.add_enabled(!self.tabs[self.active].forward.is_empty(), egui::Button::new("→")).clicked() {
                self.tabs[self.active].go_forward(); self.address = self.path().display().to_string(); self.refresh();
            }
            if ui.button("↑").on_hover_text("Parent folder").clicked() {
                if let Some(parent) = self.tabs[self.active].parent() { self.navigate(parent); }
            }
            if ui.button("⟳").on_hover_text("Refresh").clicked() { self.refresh(); }
            ui.separator();
            let response = ui.add(egui::TextEdit::singleline(&mut self.address).desired_width(ui.available_width() * 0.52).hint_text("Enter folder path…"));
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let path = PathBuf::from(self.address.trim());
                self.navigate(path);
            }
            if ui.button("Go").clicked() { self.navigate(PathBuf::from(self.address.trim())); }
            ui.separator();
            ui.add(egui::TextEdit::singleline(&mut self.search).desired_width(170.0).hint_text("Filter items…"));
            if ui.button("⌘").on_hover_text("Open terminal here").clicked() { self.open_terminal_here(); }
        });
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.heading("LUMEN");
        ui.label(egui::RichText::new("FILE EXPLORER").small().weak());
        ui.add_space(12.0);
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        let locations = [
            ("Home", home.clone()), ("Desktop", home.join("Desktop")),
            ("Downloads", home.join("Downloads")), ("Documents", home.join("Documents")),
            ("Pictures", home.join("Pictures")),
        ];
        for (label, path) in locations {
            if path.exists() && ui.selectable_label(self.path() == path, format!("  ◦  {label}")).clicked() {
                self.navigate(path);
            }
        }
        ui.add_space(14.0);
        ui.separator();
        ui.label(egui::RichText::new("THIS PC").small().weak());
        #[cfg(windows)]
        for letter in b'C'..=b'Z' {
            let path = PathBuf::from(format!("{}:\\", letter as char));
            if path.exists() && ui.selectable_label(self.path() == path, format!("  ▣  {}:", letter as char)).clicked() {
                self.navigate(path);
            }
        }
        #[cfg(not(windows))]
        if ui.button("  /").clicked() { self.navigate(PathBuf::from("/")); }
        ui.add_space(12.0);
        ui.separator();
        if ui.button("＋  New tab").clicked() {
            self.tabs.push(Tab::new(home)); self.active = self.tabs.len()-1;
            self.address = self.path().display().to_string(); self.refresh();
        }
        if ui.button("☼  Toggle theme").clicked() {
            self.settings.dark_mode = !self.settings.dark_mode;
            if self.settings.dark_mode { ui.ctx().set_visuals(egui::Visuals::dark()); }
            else { ui.ctx().set_visuals(egui::Visuals::light()); }
            self.settings.save();
        }
        if ui.checkbox(&mut self.settings.show_hidden, "Show hidden files").changed() {
            self.settings.save();
            self.refresh();
        }
    }

    fn file_list(&mut self, ui: &mut egui::Ui) {
        let filter = self.search.to_lowercase();
        let mut visible: Vec<Entry> = self.entries.iter()
            .filter(|e| (self.settings.show_hidden || !e.hidden) && (filter.is_empty() || e.name.to_lowercase().contains(&filter)))
            .cloned().collect();

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading(egui::RichText::new(self.path().file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| self.path().display().to_string())).size(22.0).strong());
                ui.label(egui::RichText::new(self.path().display().to_string()).weak().small());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.loading { ui.spinner(); }
                ui.label(egui::RichText::new(format!("{} items", visible.len())).weak());
            });
        });
        ui.add_space(8.0);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.button("＋  New folder").clicked() { self.new_name.clear(); self.show_new_folder = true; }
            if ui.button("＋  New file").clicked() { self.new_name.clear(); self.show_new_file = true; }
            ui.separator();
            if ui.add_enabled(self.selected.is_some(), egui::Button::new("Rename")).clicked() {
                if let Some(p) = self.selected_path() {
                    self.rename_name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                    self.show_rename = true;
                }
            }
            if ui.add_enabled(self.selected.is_some(), egui::Button::new("Delete")).clicked() {
                if let Some(p) = self.selected_path() {
                    match filesystem::delete_to_recycle_bin(&p) {
                        Ok(()) => { self.selected = None; self.status = "Moved to Recycle Bin".into(); self.refresh(); }
                        Err(e) => self.status = format!("Delete failed: {e}"),
                    }
                }
            }
            ui.separator();
            if ui.add_enabled(self.selected.is_some(), egui::Button::new("Copy")).clicked() {
                if let Some(p) = self.selected_path() { self.clipboard = vec![p]; self.clipboard_move = false; self.status = "Ready to copy".into(); }
            }
            if ui.add_enabled(self.selected.is_some(), egui::Button::new("Cut")).clicked() {
                if let Some(p) = self.selected_path() { self.clipboard = vec![p]; self.clipboard_move = true; self.status = "Ready to move".into(); }
            }
            if ui.add_enabled(!self.clipboard.is_empty() && self.transfer.is_none(), egui::Button::new("Paste")).clicked() { self.paste(); }
            if ui.add_enabled(self.selected.is_some(), egui::Button::new("Open location")).clicked() {
                if let Some(p) = self.selected_path() { if let Err(e) = filesystem::open_path(&p) { self.status = e.to_string(); } }
            }
            if ui.add_enabled(self.selected.is_some(), egui::Button::new("Properties")).clicked() {
                self.show_properties = true;
            }
            if ui.add_enabled(self.selected.is_some(), egui::Button::new("Copy path")).clicked() {
                if let Some(p) = self.selected_path() {
                    ui.ctx().copy_text(p.display().to_string());
                    self.status = "Path copied to clipboard".into();
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Sort by").weak());
            egui::ComboBox::from_id_salt("lumen_sort_mode")
                .selected_text(&self.sort_mode)
                .show_ui(ui, |ui| {
                    for mode in ["Name", "Date modified", "Size", "Type"] {
                        ui.selectable_value(&mut self.sort_mode, mode.to_string(), mode);
                    }
                });
            ui.separator();
            ui.label(egui::RichText::new("View").weak());
            if ui.selectable_label(self.settings.details_view, "Details").clicked() {
                self.settings.details_view = true;
                self.settings.save();
            }
            if ui.selectable_label(!self.settings.details_view, "Compact").clicked() {
                self.settings.details_view = false;
                self.settings.save();
            }
        });
        self.sort_entries(&mut visible);
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if visible.is_empty() && !self.loading {
                ui.add_space(32.0);
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new("This folder is empty").size(18.0).strong());
                    ui.label(egui::RichText::new("Create a folder or file, or choose another location.").weak());
                });
            }
            if self.settings.details_view {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Name").strong().small());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new("Size       ").strong().small());
                        ui.label(egui::RichText::new("Modified").strong().small());
                    });
                });
                ui.separator();
            }
            for entry in &visible {
                let path = entry.path.clone();
                let selected = self.selected.as_ref() == Some(&path);
                let icon = if entry.is_dir { "📁" } else { "📄" };
                let response = ui.horizontal(|ui| {
                    let label = if self.settings.details_view {
                        format!("{icon}  {}", entry.name)
                    } else {
                        format!("{icon}  {}", entry.name)
                    };
                    let response = ui.selectable_label(selected, label);
                    if self.settings.details_view {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !entry.is_dir {
                                ui.label(egui::RichText::new(filesystem::format_size(entry.size)).weak().small());
                            } else {
                                ui.label(egui::RichText::new("—").weak().small());
                            }
                            if let Some(time) = entry.modified {
                                let secs = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
                                ui.label(egui::RichText::new(format!("{secs}")).weak().small());
                            }
                        });
                    } else {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !entry.is_dir {
                                ui.label(egui::RichText::new(filesystem::format_size(entry.size)).weak().small());
                            }
                        });
                    }
                    response
                }).inner;
                if response.clicked() { self.selected = Some(path.clone()); }
                if response.double_clicked() {
                    if entry.is_dir { self.navigate(path.clone()); }
                    else if let Err(e) = filesystem::open_path(&path) { self.status = e.to_string(); }
                }
                response.context_menu(|ui| {
                    if ui.button("Open").clicked() {
                        if entry.is_dir { self.navigate(path.clone()); }
                        else if let Err(e) = filesystem::open_path(&path) { self.status = e.to_string(); }
                        ui.close();
                    }
                    if ui.button("Copy").clicked() {
                        self.clipboard = vec![path.clone()];
                        self.clipboard_move = false;
                        self.status = "Ready to copy".into();
                        ui.close();
                    }
                    if ui.button("Cut").clicked() {
                        self.clipboard = vec![path.clone()];
                        self.clipboard_move = true;
                        self.status = "Ready to move".into();
                        ui.close();
                    }
                    if ui.button("Rename").clicked() {
                        self.selected = Some(path.clone());
                        self.rename_name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                        self.show_rename = true;
                        ui.close();
                    }
                    if ui.button("Properties").clicked() {
                        self.selected = Some(path.clone());
                        self.show_properties = true;
                        ui.close();
                    }
                    if ui.button("Copy as path").clicked() {
                        ui.ctx().copy_text(path.display().to_string());
                        self.status = "Path copied to clipboard".into();
                        ui.close();
                    }
                    if ui.button("Delete to Recycle Bin").clicked() {
                        match filesystem::delete_to_recycle_bin(&path) {
                            Ok(()) => { self.selected = None; self.status = "Moved to Recycle Bin".into(); self.refresh(); }
                            Err(e) => self.status = format!("Delete failed: {e}"),
                        }
                        ui.close();
                    }
                });
                ui.separator();
            }
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.show_new_folder || self.show_new_file {
            let is_folder = self.show_new_folder;
            egui::Window::new(if is_folder { "Create folder" } else { "Create file" }).collapsible(false).resizable(false).show(ctx, |ui| {
                ui.label("Name"); ui.text_edit_singleline(&mut self.new_name);
                ui.horizontal(|ui| {
                    if ui.button("Create").clicked() {
                        let result = if is_folder { filesystem::create_folder(&self.path(), &self.new_name) }
                            else { filesystem::create_file(&self.path(), &self.new_name) };
                        match result { Ok(_) => { self.status = "Created successfully".into(); self.refresh(); }
                            Err(e) => self.status = format!("Create failed: {e}") }
                        self.show_new_folder = false; self.show_new_file = false;
                    }
                    if ui.button("Cancel").clicked() { self.show_new_folder = false; self.show_new_file = false; }
                });
            });
        }
        if self.show_rename {
            egui::Window::new("Rename").collapsible(false).resizable(false).show(ctx, |ui| {
                ui.label("New name"); ui.text_edit_singleline(&mut self.rename_name);
                ui.horizontal(|ui| {
                    if ui.button("Rename").clicked() {
                        if let Some(path) = self.selected_path() {
                            match filesystem::rename(&path, &self.rename_name) {
                                Ok(new_path) => { self.selected = Some(new_path); self.status = "Renamed successfully".into(); self.refresh(); }
                                Err(e) => self.status = format!("Rename failed: {e}"),
                            }
                        }
                        self.show_rename = false;
                    }
                    if ui.button("Cancel").clicked() { self.show_rename = false; }
                });
            });
        }
        if self.show_properties {
            if let Some(path) = self.selected_path() {
                let metadata = std::fs::metadata(&path).ok();
                egui::Window::new("Properties")
                    .collapsible(false).resizable(true).default_width(390.0)
                    .show(ctx, |ui| {
                        ui.heading(path.file_name().unwrap_or_default().to_string_lossy());
                        ui.label(egui::RichText::new(path.display().to_string()).weak().small());
                        ui.separator();
                        ui.horizontal(|ui| { ui.label("Type"); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(if path.is_dir() { "File folder" } else { "File" });
                        }); });
                        if let Some(meta) = metadata {
                            ui.horizontal(|ui| { ui.label("Size"); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(filesystem::format_size(meta.len()));
                            }); });
                            ui.horizontal(|ui| { ui.label("Read-only"); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(if meta.permissions().readonly() { "Yes" } else { "No" });
                            }); });
                            if let Ok(created) = meta.created() {
                                ui.horizontal(|ui| { ui.label("Created (Unix time)"); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(created.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs().to_string());
                                }); });
                            }
                            if let Ok(modified) = meta.modified() {
                                ui.horizontal(|ui| { ui.label("Modified (Unix time)"); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(modified.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs().to_string());
                                }); });
                            }
                        } else {
                            ui.colored_label(egui::Color32::RED, "Could not read file metadata");
                        }
                        ui.separator();
                        if ui.button("Copy full path").clicked() {
                            ui.ctx().copy_text(path.display().to_string());
                            self.status = "Path copied to clipboard".into();
                        }
                        if ui.button("Close").clicked() { self.show_properties = false; }
                    });
            } else {
                self.show_properties = false;
            }
        }
    }
}

impl eframe::App for LumenApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background(ctx);
        let (refresh, back, forward, parent, copy, cut, paste, rename, delete, properties, terminal, open_selected) = ctx.input(|i| (
            i.key_pressed(egui::Key::F5),
            i.modifiers.alt && i.key_pressed(egui::Key::ArrowLeft),
            i.modifiers.alt && i.key_pressed(egui::Key::ArrowRight),
            i.key_pressed(egui::Key::Backspace) && !i.modifiers.ctrl,
            i.modifiers.ctrl && i.key_pressed(egui::Key::C),
            i.modifiers.ctrl && i.key_pressed(egui::Key::X),
            i.modifiers.ctrl && i.key_pressed(egui::Key::V),
            i.key_pressed(egui::Key::F2),
            i.key_pressed(egui::Key::Delete),
            i.modifiers.alt && i.key_pressed(egui::Key::Enter),
            i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::T),
            i.key_pressed(egui::Key::Enter),
        ));
        if refresh { self.refresh(); }
        if back { self.tabs[self.active].go_back(); self.address = self.path().display().to_string(); self.refresh(); }
        if forward { self.tabs[self.active].go_forward(); self.address = self.path().display().to_string(); self.refresh(); }
        if parent { if let Some(p) = self.tabs[self.active].parent() { self.navigate(p); } }
        if copy { if let Some(p) = self.selected_path() { self.clipboard = vec![p]; self.clipboard_move = false; self.status = "Ready to copy".into(); } }
        if cut { if let Some(p) = self.selected_path() { self.clipboard = vec![p]; self.clipboard_move = true; self.status = "Ready to move".into(); } }
        if paste && self.transfer.is_none() { self.paste(); }
        if rename {
            if let Some(p) = self.selected_path() {
                self.rename_name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                self.show_rename = true;
            }
        }
        if delete {
            if let Some(p) = self.selected_path() {
                match filesystem::delete_to_recycle_bin(&p) {
                    Ok(()) => { self.selected = None; self.status = "Moved to Recycle Bin".into(); self.refresh(); }
                    Err(e) => self.status = format!("Delete failed: {e}"),
                }
            }
        }
        if properties && self.selected.is_some() { self.show_properties = true; }
        if terminal { self.open_terminal_here(); }
        if open_selected {
            if let Some(p) = self.selected_path() {
                if p.is_dir() { self.navigate(p); }
                else if let Err(e) = filesystem::open_path(&p) { self.status = e.to_string(); }
            }
        }
        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("LUMEN").strong().size(16.0));
                ui.label(egui::RichText::new("FILE EXPLORER").weak().small());
                ui.separator();
                // Build labels first so the immutable borrow of `self.tabs` ends
                // before a tab click mutates the application state.
                let tab_labels: Vec<String> = self.tabs.iter().map(|tab| {
                    tab.path.file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| tab.path.display().to_string())
                }).collect();

                for (i, label) in tab_labels.iter().enumerate() {
                    if ui.selectable_label(i == self.active, format!("{}  ×", label)).clicked() {
                        self.active = i;
                        self.address = self.path().display().to_string();
                        self.refresh();
                    }
                }
                if ui.small_button("+").clicked() {
                    let path = self.path(); self.tabs.push(Tab::new(path)); self.active = self.tabs.len()-1; self.refresh();
                }
            });
            self.toolbar(ui);
            ui.add_space(3.0);
        });
        egui::SidePanel::left("sidebar").resizable(true).default_width(205.0).width_range(150.0..=330.0).show(ctx, |ui| self.sidebar(ui));
        egui::CentralPanel::default().show(ctx, |ui| self.file_list(ui));
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("●").color(egui::Color32::from_rgb(70, 180, 120)));
                ui.label(&self.status);
                if !self.transfer_status.is_empty() {
                    ui.separator(); ui.label(&self.transfer_status);
                    ui.add(egui::ProgressBar::new(self.transfer_progress).desired_width(120.0));
                    if self.transfer.is_some() && ui.small_button("Cancel").clicked() {
                        if let Some(task) = &self.transfer { task.cancel(); }
                    }
                }
            });
        });
        self.dialogs(ctx);
    }
}
