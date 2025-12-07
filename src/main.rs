use eframe::egui;
use rfd::FileDialog;
use rodio::{Decoder, Sink, Source};
use std::{
    fs::File,
    io::BufReader,
    sync::Arc,
    time::{Duration, Instant},
};

fn main() -> eframe::Result<()> {
    let native_options = eframe::NativeOptions::default();

    // run_native returns eframe::Result<()>, so we can just return it
    eframe::run_native(
        "Audio Player",
        native_options,
        Box::new(|cc| {
            // ---- Font setup ----
            let mut fonts = egui::FontDefinitions::default();

            // Primary CJK font
            fonts.font_data.insert(
                "noto_cjk".to_owned(),
                egui::FontData::from_static(include_bytes!("../assets/NotoSansCJK-Regular.otf"))
                    .into(),
            );

            // Fallback font for symbols
            fonts.font_data.insert(
                "noto_symbols".to_owned(),
                egui::FontData::from_static(include_bytes!(
                    "../assets/NotoSansSymbols-VariableFont_wght.ttf"
                ))
                .into(),
            );

            // Proportional family: CJK first, symbols fallback
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "noto_cjk".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push("noto_symbols".to_owned());

            // Monospace family (optional)
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .insert(0, "noto_cjk".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("noto_symbols".to_owned());

            // Apply fonts inside the closure using cc
            cc.egui_ctx.set_fonts(fonts);
            // ----------------------

            // Create your app
            Ok(Box::new(AudioApp::new()) as Box<dyn eframe::App>)
        }),
    )
}

/*
fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "Rust Audio Player 🎵",
        options,
        Box::new(|_cc| Ok(Box::new(AudioApp::new()))),
    )
}
 */

struct AudioApp {
    _stream: Option<rodio::OutputStream>,
    handle: Option<rodio::OutputStreamHandle>,
    sink: Option<Arc<Sink>>,
    current_file: Option<String>,
    duration: Option<Duration>,
    start_time: Option<Instant>,
    is_paused: bool,
    volume: f32, // 0.0–1.0
    loop_mode: LoopMode,
    loop_mode_of_sink: LoopMode,
    playlist: Vec<String>,        // list of file paths
    current_index: Option<usize>, // index of current track in playlist
    last_error: Option<String>,
    sort_mode: SortMode,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoopMode {
    None,
    One,
    All,
}

impl LoopMode {
    fn next(self) -> Self {
        use LoopMode::*;
        match self {
            None => One,
            One => All,
            All => None,
        }
    }

    fn label(self) -> &'static str {
        use LoopMode::*;
        match self {
            None => "🔁 Loop: Off",
            One => "🔂 Loop: One",
            All => "🔁 Loop: All",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortMode {
    None,
    FileName,
    Duration,
}

impl SortMode {
    fn next(self) -> Self {
        use SortMode::*;
        match self {
            None => FileName,
            FileName => Duration,
            Duration => None,
        }
    }

    fn label(self) -> &'static str {
        use SortMode::*;
        match self {
            None => "Sort: Off",
            FileName => "Sort: FileName",
            Duration => "Sort: Duration",
        }
    }
}

impl AudioApp {
    fn new() -> Self {
        let (stream, handle) =
            rodio::OutputStream::try_default().expect("Failed to open default audio device");

        Self {
            _stream: Some(stream),
            handle: Some(handle),
            sink: None,
            current_file: None,
            duration: None,
            start_time: None,
            is_paused: false,
            volume: 1.0,
            loop_mode: LoopMode::None,
            loop_mode_of_sink: LoopMode::None,
            playlist: Vec::new(),
            current_index: None,
            last_error: None,
            sort_mode: SortMode::None,
        }
    }

    fn load_and_play(&mut self, path: &str) -> anyhow::Result<()> {
        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();

        if !["wav", "mp3"].contains(&ext.as_str()) {
            anyhow::bail!("Unsupported file type: {ext}");
        }

        //let (stream, handle) = rodio::OutputStream::try_default()?;
        //let sink = Sink::try_new(&handle)?;
        let handle = self.handle.as_ref().unwrap();
        let sink = Sink::try_new(handle)?;

        // Load and decode the file
        let file = File::open(path)?;
        let buf = BufReader::new(file);
        let source = Decoder::new(buf)?;

        // Duration is optional — not all sources provide it
        let duration = source.total_duration();

        // Respect current loop setting
        if self.loop_mode == LoopMode::One {
            sink.append(source.repeat_infinite());
        } else {
            sink.append(source);
        }

        sink.set_volume(self.volume);
        sink.play();

        self.sink = Some(Arc::new(sink));
        self.current_file = Some(path.to_string());
        self.duration = duration;
        self.start_time = Some(Instant::now());
        self.is_paused = false;
        self.loop_mode_of_sink = self.loop_mode;
        Ok(())
    }

    fn is_finished(&self) -> bool {
        if let Some(sink) = &self.sink {
            sink.empty()
        } else {
            true
        }
    }

    fn add_to_playlist(&mut self, path: &str) {
        // Normalize path (to handle same file with different relative paths)
        let normalized = std::fs::canonicalize(path)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| path.to_string());

        // Check if already in playlist
        if self.playlist.iter().any(|p| {
            std::fs::canonicalize(p)
                .map(|q| q == std::path::PathBuf::from(&normalized))
                .unwrap_or(false)
        }) {
            eprintln!("Duplicate ignored: {normalized}");
            return;
        }

        // Add new track
        self.playlist.push(normalized.clone());
        if self.current_index.is_none() {
            self.current_index = Some(0);
        }
    }

    fn remove_from_playlist(&mut self, index: usize) {
        if index >= self.playlist.len() {
            return;
        }

        // Stop if deleting the current track
        if Some(index) == self.current_index {
            if let Some(sink) = &self.sink {
                sink.stop();
            }
            self.sink = None;
            self.current_file = None;
            self.duration = None;
            self.start_time = None;
            self.is_paused = false;
        }

        self.playlist.remove(index);

        // Adjust current_index
        if let Some(curr) = self.current_index {
            if self.playlist.is_empty() {
                self.current_index = None;
            } else if index < curr {
                self.current_index = Some(curr - 1);
            } else if index == curr {
                // Play next track if available
                if curr < self.playlist.len() {
                    self.play_at_index(curr);
                } else {
                    self.current_index = self.playlist.len().checked_sub(1);
                }
            }
        }
    }

    fn play_at_index(&mut self, index: usize) {
        if index < self.playlist.len() {
            let path = self.playlist[index].clone();
            if let Err(e) = self.load_and_play(&path) {
                self.last_error = Some(format!("{e:?}"));
                eprintln!("Error playing {path}: {e:?}");
            } else {
                self.current_index = Some(index);
                self.current_file = Some(path);
            }
        }
    }

    fn next_track(&mut self) {
        if let Some(i) = self.current_index {
            if !self.playlist.is_empty() {
                let next = (i + 1) % self.playlist.len();
                self.play_at_index(next);
            }
        }
    }

    fn previous_track(&mut self) {
        if let Some(i) = self.current_index {
            if !self.playlist.is_empty() {
                let prev = if i == 0 {
                    self.playlist.len() - 1
                } else {
                    i - 1
                };
                self.play_at_index(prev);
            }
        }
    }

    fn apply_sort(&mut self) {
        match self.sort_mode {
            SortMode::None => {} // Do nothing
            SortMode::FileName => {
                self.playlist.sort_by_key(|p| {
                    std::path::Path::new(p)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_lowercase())
                        .unwrap_or_default()
                });
            }
            SortMode::Duration => {
                let mut durations: Vec<(usize, u64)> = self
                    .playlist
                    .iter()
                    .enumerate()
                    .map(|(i, file)| {
                        let dur = File::open(file)
                            .ok()
                            .and_then(|f| Decoder::new(BufReader::new(f)).ok())
                            .and_then(|d| d.total_duration())
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0);
                        (i, dur)
                    })
                    .collect();

                durations.sort_by_key(|(_, dur)| *dur);

                let sorted_playlist: Vec<String> = durations
                    .iter()
                    .map(|(i, _)| self.playlist[*i].clone())
                    .collect();
                self.playlist = sorted_playlist;
            }
        }
    }
}

impl eframe::App for AudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("🎶 Simple Rust Audio Player");
            ui.separator();

            ui.horizontal(|ui| {
                if ui.button("⏮ Prev").clicked() {
                    self.previous_track();
                }
                if ui.button("📂 Add File").clicked() {
                    if let Some(path) = FileDialog::new()
                        .add_filter("Audio", &["wav", "mp3", "flac", "ogg"])
                        .pick_file()
                    {
                        let path_str = path.to_str().unwrap().to_string();
                        self.add_to_playlist(&path_str);
                    }
                }
                if ui.button("⏭ Next").clicked() {
                    self.next_track();
                }

                let sort_label = self.sort_mode.label();
                if ui.button(sort_label).clicked() {
                    self.sort_mode = self.sort_mode.next();
                    self.apply_sort();
                }

                let loop_label = self.loop_mode.label();
                if ui.button(loop_label).clicked() {
                    self.loop_mode = self.loop_mode.next();
                }

                if ui.button("⏹ Stop").clicked() {
                    if let Some(sink) = &self.sink {
                        sink.stop();
                    }
                    self.sink = None;
                    self.start_time = None;
                    self.is_paused = false;
                }
            });

            ui.separator();

            ui.horizontal(|ui| {
                if ui.button("▶ Play").clicked() {
                    let file_to_play = self.current_file.clone();

                    if self.sink.is_none()
                        || self.is_finished()
                        || self.loop_mode_of_sink != self.loop_mode
                    {
                        if let Some(file) = file_to_play {
                            if let Err(e) = self.load_and_play(&file) {
                                self.last_error = Some(format!("{e:?}"));
                                eprintln!("Error: {e:?}");
                            }
                        }
                    } else if let Some(sink) = &self.sink {
                        sink.play();
                        self.is_paused = false;
                    }
                }

                if ui.button("⏸ Pause").clicked() {
                    if let Some(sink) = &self.sink {
                        sink.pause();
                        self.is_paused = true;
                    }
                }

                ui.label("🔊 Volume:");
                let mut new_volume = self.volume;
                if ui
                    .add(egui::Slider::new(&mut new_volume, 0.0..=1.0))
                    .changed()
                {
                    self.volume = new_volume;
                    if let Some(sink) = &self.sink {
                        sink.set_volume(self.volume);
                    }
                }
            });

            let status = if self.sink.is_none() {
                "Stopped"
            } else if self.is_paused {
                "Paused"
            } else if self.is_finished() && matches!(self.loop_mode, LoopMode::None) {
                "Finished"
            } else {
                "Playing"
            };

            if let Some(ref file) = self.current_file {
                if let Some(duration) = self.duration {
                    let dura = duration.as_secs_f32();
                    let filename = std::path::Path::new(file)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(file);
                    ui.label(format!("{status}: ({dura:.1} secs) {filename}"));
                }
            } else {
                ui.label("No file loaded");
            }

            if let Some(ref err) = self.last_error {
                ui.colored_label(egui::Color32::RED, format!("⚠️ {err}"));
            }

            ui.separator();
            ui.heading("📜 Playlist");

            if self.playlist.is_empty() {
                ui.label("No tracks loaded.");
            } else {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(ui.available_height() * 0.4)
                    .show(ui, |ui| {
                        ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                            for (i, file) in self.playlist.clone().iter().enumerate() {
                                ui.horizontal(|ui| {
                                    let filename = std::path::Path::new(file)
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or(file);
                                    let is_current = self.current_index == Some(i);

                                    if ui
                                        .selectable_label(
                                            is_current,
                                            format!("{:02}. {}", i + 1, filename),
                                        )
                                        .clicked()
                                    {
                                        self.play_at_index(i);
                                    }

                                    if ui.button("🗑").clicked() {
                                        self.remove_from_playlist(i);
                                    }
                                });
                            }
                        });
                    });
            }

            ui.separator();
        });

        if self.is_finished() && !self.is_paused {
            match self.loop_mode {
                LoopMode::One => {
                    if let Some(ref file) = self.current_file.clone() {
                        if let Err(e) = self.load_and_play(file) {
                            self.last_error = Some(format!("{e:?}"));
                            eprintln!("Error restarting track: {e:?}");
                        }
                    }
                }
                LoopMode::All => {
                    if !self.playlist.is_empty() {
                        self.next_track();
                    }
                }
                LoopMode::None => {
                    self.sink = None;
                    self.start_time = None;
                }
            }
        }

        ctx.request_repaint_after(Duration::from_millis(200));
    }
    /*
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("🎶 Simple Rust Audio Player");
            ui.separator();

            ui.horizontal(|ui| {
                if ui.button("⏮ Prev").clicked() {
                    self.previous_track();
                }
                if ui.button("📂 Add File").clicked() {
                    if let Some(path) = FileDialog::new()
                        .add_filter("Audio", &["wav", "mp3", "flac", "ogg"])
                        .pick_file()
                    {
                        let path_str = path.to_str().unwrap().to_string();
                        self.add_to_playlist(&path_str);
                    }
                }
                if ui.button("⏭ Next").clicked() {
                    self.next_track();
                }

                let sort_label = self.sort_mode.label();
                if ui.button(sort_label).clicked() {
                    self.sort_mode = self.sort_mode.next();
                    self.apply_sort();
                }

                // 🔁 Loop toggle
                let loop_label = self.loop_mode.label();
                if ui.button(loop_label).clicked() {
                    self.loop_mode = self.loop_mode.next();
                }

                // ⏹ Stop button
                if ui.button("⏹ Stop").clicked() {
                    if let Some(sink) = &self.sink {
                        sink.stop();
                    }
                    self.sink = None;
                    self.start_time = None;
                    self.is_paused = false;
                }
            });

            ui.separator();

            ui.horizontal(|ui| {
                // ▶ Play button
                if ui.button("▶ Play").clicked() {
                    let file_to_play = self.current_file.clone();

                    if self.sink.is_none()
                        || self.is_finished()
                        || self.loop_mode_of_sink != self.loop_mode
                    {
                        if let Some(file) = file_to_play {
                            if let Err(e) = self.load_and_play(&file) {
                                self.last_error = Some(format!("{e:?}"));
                                eprintln!("Error: {e:?}");
                            }
                        }
                    } else if let Some(sink) = &self.sink {
                        sink.play();
                        self.is_paused = false;
                    }
                }

                // ⏸ Pause button
                if ui.button("⏸ Pause").clicked() {
                    if let Some(sink) = &self.sink {
                        sink.pause();
                        self.is_paused = true;
                    }
                }

                ui.label("🔊 Volume:");
                let mut new_volume = self.volume;
                if ui
                    .add(egui::Slider::new(&mut new_volume, 0.0..=1.0))
                    .changed()
                {
                    self.volume = new_volume;
                    if let Some(sink) = &self.sink {
                        sink.set_volume(self.volume);
                    }
                }
            });

            // Playback status text
            let status = if self.sink.is_none() {
                "Stopped"
            } else if self.is_paused {
                "Paused"
            } else if self.is_finished() && matches!(self.loop_mode, LoopMode::None) {
                "Finished"
            } else {
                "Playing"
            };

            // Show current track
            if let Some(ref file) = self.current_file {
                if let Some(duration) = self.duration {
                    let dura = duration.as_secs_f32();
                    let filename = std::path::Path::new(file)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(file);
                    ui.label(format!("{status}: ({dura:.1} secs) {filename}"));
                }
            } else {
                ui.label("No file loaded");
            }

            if let Some(ref err) = self.last_error {
                ui.colored_label(egui::Color32::RED, format!("⚠️ {err}"));
            }

            ui.separator();
            ui.heading("📜 Playlist");

            if self.playlist.is_empty() {
                ui.label("No tracks loaded.");
            } else {
                egui::ScrollArea::vertical()
                    .max_height(ui.available_height() * 0.4)
                    .show(ui, |ui| {
                        for (i, file) in self.playlist.clone().iter().enumerate() {
                            ui.horizontal(|ui| {
                                let filename = std::path::Path::new(file)
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or(file);
                                let is_current = self.current_index == Some(i);

                                if ui
                                    .selectable_label(
                                        is_current,
                                        format!("{:02}. {}", i + 1, filename),
                                    )
                                    .clicked()
                                {
                                    self.play_at_index(i);
                                }

                                if ui.button("🗑").clicked() {
                                    self.remove_from_playlist(i);
                                }
                            });
                        }
                    });
            }

            ui.separator();
        });

        // Handle looping behavior
        if self.is_finished() && !self.is_paused {
            match self.loop_mode {
                LoopMode::One => {
                    if let Some(ref file) = self.current_file.clone() {
                        if let Err(e) = self.load_and_play(file) {
                            self.last_error = Some(format!("{e:?}"));
                            eprintln!("Error restarting track: {e:?}");
                        }
                    }
                }
                LoopMode::All => {
                    if !self.playlist.is_empty() {
                        self.next_track();
                    }
                }
                LoopMode::None => {
                    self.sink = None;
                    self.start_time = None;
                }
            }
        }

        ctx.request_repaint_after(Duration::from_millis(200));
    }
    */
}
