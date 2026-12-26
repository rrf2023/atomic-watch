use chrono::{DateTime, Local, Timelike, Utc};
use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use std::io;
#[cfg(target_os = "linux")]
use std::io::Write;
use std::net::{ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
#[cfg(target_os = "android")]
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const BG: Color32 = Color32::from_rgb(12, 19, 30);
const PANEL: Color32 = Color32::from_rgb(20, 30, 45);
const PANEL_LIGHT: Color32 = Color32::from_rgb(27, 40, 58);
const TEXT: Color32 = Color32::from_rgb(235, 242, 250);
const MUTED: Color32 = Color32::from_rgb(142, 160, 181);
const ACCENT: Color32 = Color32::from_rgb(72, 220, 190);
const ERROR: Color32 = Color32::from_rgb(255, 139, 128);
const DEFAULT_SERVERS: [&str; 4] = [
    "pool.ntp.org",
    "time.nist.gov",
    "time.cloudflare.com",
    "time.google.com",
];

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
enum DisplayMode {
    #[default]
    Digital,
    Analog,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
enum TimeBasis {
    #[default]
    Utc,
    System,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    mode: DisplayMode,
    #[serde(default)]
    time_basis: TimeBasis,
    #[serde(default = "default_true")]
    chime_enabled: bool,
    server: String,
    custom_servers: Vec<String>,
    always_on_top: bool,
    width: f32,
    height: f32,
    x: Option<f32>,
    y: Option<f32>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            mode: DisplayMode::Digital,
            time_basis: TimeBasis::Utc,
            chime_enabled: true,
            server: DEFAULT_SERVERS[0].to_owned(),
            custom_servers: Vec::new(),
            always_on_top: false,
            width: 500.0,
            height: 370.0,
            x: None,
            y: None,
        }
    }
}

impl Preferences {
    fn load() -> Self {
        let path = config_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<Self>(&text) {
                Ok(mut prefs) => {
                    // Migrate the original default window size to the compact 0.2.0 layout.
                    if (prefs.width - 540.0).abs() < 1.0 && (prefs.height - 480.0).abs() < 1.0 {
                        prefs.width = 500.0;
                        prefs.height = 370.0;
                    }
                    prefs
                }
                Err(error) => {
                    eprintln!("Could not parse preferences at {}: {error}", path.display());
                    Self::default()
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                eprintln!("Could not read preferences at {}: {error}", path.display());
                Self::default()
            }
        }
    }

    fn save(&self) {
        let path = config_path();
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let parent = path.parent().ok_or("preferences path has no parent")?;
            std::fs::create_dir_all(parent)?;
            let contents = toml::to_string_pretty(self)?;
            std::fs::write(&path, contents)?;
            Ok(())
        })();
        if let Err(error) = result {
            eprintln!("Could not save preferences at {}: {error}", path.display());
        }
    }
}

fn default_true() -> bool { true }

fn config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("atomic-watch")
        .join("preferences.toml")
}

struct SyncResult {
    server: String,
    result: Result<(f64, f64), String>,
}

struct AtomicWatch {
    preferences: Preferences,
    in_settings: bool,
    custom_server_input: String,
    sender: Sender<SyncResult>,
    receiver: Receiver<SyncResult>,
    sync_in_flight: bool,
    last_sync: Option<Instant>,
    next_sync: Instant,
    offset_seconds: Option<f64>,
    round_trip_ms: Option<f64>,
    last_error: Option<String>,
    status: String,
    screenshot_path: Option<PathBuf>,
    screenshot_failed: Arc<AtomicBool>,
    screenshot_frames: u32,
    screenshot_requested: bool,
    save_at: Option<Instant>,
    last_chime_marker: Option<i64>,
}

impl AtomicWatch {
    fn new(screenshot_path: Option<PathBuf>, screenshot_failed: Arc<AtomicBool>) -> Self {
        let preferences = Preferences::load();
        let (sender, receiver) = mpsc::channel();
        let mut app = Self {
            preferences,
            in_settings: false,
            custom_server_input: String::new(),
            sender,
            receiver,
            sync_in_flight: false,
            last_sync: None,
            next_sync: Instant::now(),
            offset_seconds: None,
            round_trip_ms: None,
            last_error: None,
            status: "Connecting to time server…".to_owned(),
            screenshot_path,
            screenshot_failed,
            screenshot_frames: 0,
            screenshot_requested: false,
            save_at: None,
            last_chime_marker: None,
        };
        app.start_sync();
        app
    }

    fn start_sync(&mut self) {
        if self.sync_in_flight {
            return;
        }
        self.sync_in_flight = true;
        self.status = format!("Contacting {}…", self.preferences.server);
        let server = self.preferences.server.clone();
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let result = query_ntp(&server);
            let _ = sender.send(SyncResult { server, result });
        });
    }

    fn receive_sync(&mut self) {
        while let Ok(result) = self.receiver.try_recv() {
            self.sync_in_flight = false;
            if result.server != self.preferences.server {
                self.next_sync = Instant::now();
                continue;
            }
            self.last_sync = Some(Instant::now());
            self.next_sync = Instant::now() + Duration::from_secs(60);
            match result.result {
                Ok((offset_seconds, round_trip_ms)) => {
                    self.offset_seconds = Some(offset_seconds);
                    self.round_trip_ms = Some(round_trip_ms);
                    self.status = format!("Connected · {}", result.server);
                    self.last_error = None;
                }
                Err(error) => {
                    self.status = "Could not reach time server".to_owned();
                    self.last_error = Some(error);
                }
            }
        }
        if !self.sync_in_flight && Instant::now() >= self.next_sync {
            self.start_sync();
        }
    }

    fn current_offset_seconds(&self) -> Option<f64> {
        self.offset_seconds
    }

    fn mark_changed(&mut self) {
        self.save_at = Some(Instant::now() + Duration::from_millis(350));
    }

    fn save_window(&mut self, ctx: &egui::Context) {
        let (outer_rect, inner_rect, minimized) = ctx.input(|input| {
            let viewport = input.viewport();
            (
                viewport.outer_rect,
                viewport.inner_rect,
                viewport.minimized.unwrap_or(false),
            )
        });
        if !minimized {
            if let Some(rect) = inner_rect {
                self.preferences.width = rect.width();
                self.preferences.height = rect.height();
            }
            if let Some(rect) = outer_rect {
                self.preferences.x = Some(rect.min.x);
                self.preferences.y = Some(rect.min.y);
            }
        }
        self.preferences.save();
        self.save_at = None;
    }

    fn show_digital(&self, ui: &mut egui::Ui) {
        let utc_now = atomic_now(self.current_offset_seconds());
        let local_now = utc_now.with_timezone(&Local);
        let (primary, secondary, date, caption) = match self.preferences.time_basis {
            TimeBasis::Utc => (
                utc_now.format("%H:%M:%S").to_string(),
                local_now.format("%H:%M:%S").to_string(),
                utc_now.format("%A, %d %B %Y").to_string(),
                "UTC · Coordinated Universal Time",
            ),
            TimeBasis::System => (
                local_now.format("%H:%M:%S").to_string(),
                utc_now.format("%H:%M:%S").to_string(),
                local_now.format("%A, %d %B %Y").to_string(),
                "SYSTEM · Local computer time",
            ),
        };
        let clock_size = if cfg!(target_os = "android") { 42.0 } else { 68.0 };
        ui.label(
            RichText::new(primary)
                .size(clock_size)
                .monospace()
                .strong()
                .color(TEXT),
        );
        ui.add_space(0.0);
        ui.label(
            RichText::new(secondary)
                .size(19.0)
                .monospace()
                .color(MUTED),
        );
        ui.add_space(5.0);
        ui.label(RichText::new(date).size(14.0).color(MUTED));
        ui.label(RichText::new(caption).size(10.0).color(MUTED));
    }

    fn show_analog(&self, ui: &mut egui::Ui) {
        let utc_now = atomic_now(self.current_offset_seconds());
        let (hour, minute, second, secondary, date, caption) = match self.preferences.time_basis {
            TimeBasis::Utc => {
                let local = utc_now.with_timezone(&Local);
                (utc_now.hour(), utc_now.minute(), utc_now.second(), local.format("%H:%M:%S").to_string(),
                 utc_now.format("%A, %d %B %Y").to_string(), "UTC · Coordinated Universal Time")
            }
            TimeBasis::System => {
                let local = utc_now.with_timezone(&Local);
                (local.hour(), local.minute(), local.second(), utc_now.format("%H:%M:%S").to_string(),
                 local.format("%A, %d %B %Y").to_string(), "SYSTEM · Local computer time")
            }
        };
        let size = Vec2::splat(210.0);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        let center = rect.center();
        let radius = 96.0;
        painter.circle_filled(center, radius, PANEL_LIGHT);
        painter.circle_stroke(
            center,
            radius,
            Stroke::new(1.0_f32, Color32::from_rgb(54, 72, 94)),
        );
        for tick in 0..60 {
            let angle = tick as f32 * std::f32::consts::TAU / 60.0 - std::f32::consts::FRAC_PI_2;
            let major = tick % 5 == 0;
            let outer = radius - 12.0;
            let inner = radius - if major { 24.0 } else { 18.0 };
            let start = center + Vec2::angled(angle) * inner;
            let end = center + Vec2::angled(angle) * outer;
            painter.line_segment(
                [start, end],
                Stroke::new(
                    if major { 2.0_f32 } else { 1.0_f32 },
                    if major { TEXT } else { MUTED },
                ),
            );
        }
        let seconds = second as f32;
        let minutes = minute as f32 + seconds / 60.0;
        let hours = (hour % 12) as f32 + minutes / 60.0;
        draw_hand(&painter, center, hours / 12.0, 52.0, 5.0, TEXT);
        draw_hand(&painter, center, minutes / 60.0, 75.0, 3.2, TEXT);
        draw_hand(&painter, center, seconds / 60.0, 87.0, 1.5, ACCENT);
        painter.circle_filled(center, 5.0, ACCENT);
        ui.add_space(5.0);
        ui.label(RichText::new(secondary).size(19.0).monospace().color(MUTED));
        ui.label(RichText::new(date).size(13.0).color(MUTED));
        ui.label(RichText::new(caption).size(10.0).color(MUTED));
    }

    fn update_minute_signal(&mut self) {
        if !self.preferences.chime_enabled {
            return;
        }

        let utc_now = atomic_now(self.current_offset_seconds());
        let (minute_key, second) = match self.preferences.time_basis {
            TimeBasis::Utc => (utc_now.timestamp() / 60, utc_now.second()),
            TimeBasis::System => {
                let local = utc_now.with_timezone(&Local);
                (local.timestamp() / 60, local.second())
            }
        };

        // BBC-style time signal: five short pips at :55 through :59,
        // followed by the long pip beginning exactly at the next minute.
        // Play the complete sequence as one audio stream so process startup
        // latency cannot distort the spacing between individual pips.
        if second == 55 && self.last_chime_marker != Some(minute_key) {
            self.last_chime_marker = Some(minute_key);
            play_minute_signal();
        }
    }

    fn show_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(RichText::new("Settings").size(24.0).strong().color(TEXT));
        ui.add_space(22.0);

        ui.label(
            RichText::new("DISPLAY MODE")
                .size(11.0)
                .strong()
                .color(MUTED),
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for (mode, label) in [
                (DisplayMode::Digital, "Digital"),
                (DisplayMode::Analog, "Analog"),
            ] {
                let selected = self.preferences.mode == mode;
                if ui
                    .selectable_label(selected, RichText::new(label).size(14.0))
                    .clicked()
                {
                    self.preferences.mode = mode;
                    self.mark_changed();
                }
            }
        });
        ui.add_space(16.0);
        let mut chime_enabled = self.preferences.chime_enabled;
        if ui.checkbox(&mut chime_enabled, "BBC-style minute signal").changed() {
            self.preferences.chime_enabled = chime_enabled;
            self.last_chime_marker = None;
            self.mark_changed();
        }
        ui.add_space(16.0);

        ui.label(
            RichText::new("TIME SERVER")
                .size(11.0)
                .strong()
                .color(MUTED),
        );
        ui.add_space(8.0);
        let mut servers: Vec<String> = DEFAULT_SERVERS.iter().map(|s| (*s).to_owned()).collect();
        servers.extend(self.preferences.custom_servers.iter().cloned());
        egui::ComboBox::from_id_salt("ntp_server")
            .selected_text(&self.preferences.server)
            .width(260.0)
            .show_ui(ui, |ui| {
                for server in &servers {
                    if ui
                        .selectable_label(self.preferences.server == *server, server)
                        .clicked()
                    {
                        self.preferences.server = server.clone();
                        self.last_error = None;
                        self.next_sync = Instant::now();
                        self.start_sync();
                        self.mark_changed();
                    }
                }
            });
        ui.add_space(8.0);
        #[cfg(not(target_os = "android"))]
        {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.custom_server_input)
                    .hint_text("Add a custom host")
                    .desired_width(220.0),
            );
            if ui.button("Add server").clicked() {
                let server = self
                    .custom_server_input
                    .trim()
                    .trim_end_matches('.')
                    .to_owned();
                if !server.is_empty() && !self.preferences.custom_servers.contains(&server) {
                    self.preferences.custom_servers.push(server.clone());
                    self.preferences.server = server;
                    self.custom_server_input.clear();
                    self.last_error = None;
                    self.next_sync = Instant::now();
                    self.start_sync();
                    self.mark_changed();
                }
            }
        });
        }
        #[cfg(target_os = "android")]
        ui.label(RichText::new("Custom server entry is not available in this Android build.").size(11.0).color(MUTED));
        ui.add_space(10.0);
        ui.label(
            RichText::new(&self.status)
                .size(13.0)
                .color(if self.last_error.is_some() {
                    ERROR
                } else {
                    MUTED
                }),
        );
        if let Some(error) = &self.last_error {
            ui.label(RichText::new(error).size(12.0).color(ERROR));
        }
        #[cfg(not(target_os = "android"))]
        {
        ui.add_space(22.0);
        let mut always_on_top = self.preferences.always_on_top;
        if ui.checkbox(&mut always_on_top, "Always on top").changed() {
            self.preferences.always_on_top = always_on_top;
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if always_on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            }));
            self.mark_changed();
        }
        ui.add_space(10.0);
        ui.label(
            RichText::new("Your settings and window size are saved automatically.")
                .size(12.0)
                .color(MUTED),
        );
        }
        #[cfg(target_os = "android")]
        ui.label(RichText::new("Your settings are saved automatically.").size(12.0).color(MUTED));
    }
}

impl eframe::App for AtomicWatch {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive_sync();
        self.update_minute_signal();
        let events = ctx.input(|input| input.events.clone());
        for event in events {
            if let egui::Event::Screenshot { image, .. } = event {
                if let Some(path) = &self.screenshot_path {
                    match save_screenshot(path, &image) {
                        Ok(()) => {
                            eprintln!("Screenshot saved to {}", path.display());
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(error) => {
                            eprintln!("Could not save screenshot to {}: {error}", path.display());
                            self.screenshot_failed.store(true, Ordering::Relaxed);
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                }
            }
        }

        if self.screenshot_path.is_some() && !self.screenshot_requested {
            self.screenshot_frames += 1;
            if self.screenshot_frames >= 120 {
                self.screenshot_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
        }

        #[cfg(not(target_os = "android"))]
        {
        let (outer_rect, inner_rect) = ctx.input(|input| {
            let viewport = input.viewport();
            (viewport.outer_rect, viewport.inner_rect)
        });
        let size_changed = inner_rect.is_some_and(|rect| {
            (rect.width() - self.preferences.width).abs() > 2.0
                || (rect.height() - self.preferences.height).abs() > 2.0
        });
        let position_changed = outer_rect.is_some_and(|rect| {
            self.preferences
                .x
                .is_some_and(|x| (rect.min.x - x).abs() > 2.0)
                || self
                    .preferences
                    .y
                    .is_some_and(|y| (rect.min.y - y).abs() > 2.0)
        });
        if size_changed || position_changed {
            self.mark_changed();
        }
        if let Some(deadline) = self.save_at {
            if Instant::now() >= deadline {
                self.save_window(ctx);
            }
        }
        }

        ctx.style_mut(|style| {
            style.spacing.interact_size = Vec2::new(48.0, 44.0);
        });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("◉").size(20.0).color(ACCENT));
                    ui.label(
                        RichText::new("ATOMIC WATCH")
                            .size(13.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.in_settings {
                            if ui
                                .add_sized(
                                    Vec2::new(48.0, 44.0),
                                    egui::Button::new(
                                        RichText::new("×").size(28.0).strong().color(MUTED),
                                    ),
                                )
                                .on_hover_text("Close settings")
                                .clicked()
                            {
                                self.in_settings = false;
                            }
                        } else if ui.button(RichText::new("Settings").color(MUTED)).clicked() {
                            self.in_settings = true;
                        }
                    });
                });
                ui.add_space(10.0);
                egui::Frame::new()
                    .fill(PANEL)
                    .corner_radius(egui::CornerRadius::same(20))
                    .inner_margin(egui::Margin::same(16))
                    .show(ui, |ui| {
                        if self.in_settings {
                            self.show_settings(ui, ctx);
                        } else {
                            ui.vertical_centered(|ui| {
                                let previous_basis = self.preferences.time_basis;
                                ui.horizontal(|ui| {
                                    ui.selectable_value(
                                        &mut self.preferences.time_basis,
                                        TimeBasis::Utc,
                                        RichText::new("UTC").size(12.0).strong(),
                                    );
                                    ui.selectable_value(
                                        &mut self.preferences.time_basis,
                                        TimeBasis::System,
                                        RichText::new("SYSTEM").size(12.0).strong(),
                                    );
                                });
                                if self.preferences.time_basis != previous_basis {
                                    self.last_chime_marker = None;
                                    self.mark_changed();
                                }
                                match self.preferences.mode {
                                    DisplayMode::Digital => self.show_digital(ui),
                                    DisplayMode::Analog => self.show_analog(ui),
                                }
                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(7.0);
                                ui.horizontal(|ui| {
                                    let offset_ms =
                                        self.current_offset_seconds().map(|s| s * 1000.0);
                                    let offset_text = match offset_ms {
                                        Some(ms) if ms.abs() <= 3.0 => {
                                            format!("Synced (±{:.0} ms)", ms.abs())
                                        }
                                        Some(ms) => format!("{:+.0} ms", ms),
                                        None => "Awaiting sync".to_owned(),
                                    };
                                    ui.label(
                                        RichText::new("NTP − SYSTEM")
                                            .size(10.0)
                                            .strong()
                                            .color(MUTED),
                                    );
                                    ui.label(
                                        RichText::new(offset_text)
                                            .size(14.0)
                                            .strong()
                                            .color(ACCENT),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .button(RichText::new("↻  Sync now").color(TEXT))
                                                .clicked()
                                            {
                                                self.next_sync =
                                                    Instant::now() + Duration::from_secs(60);
                                                self.start_sync();
                                            }
                                        },
                                    );
                                });
                                ui.add_space(3.0);
                                let details = match (self.round_trip_ms, self.last_sync) {
                                    (Some(rtt), Some(synced)) => {
                                        format!(
                                            "{} · round trip {:.0} ms",
                                            self.status,
                                            rtt.max(0.0)
                                        ) + &format!(
                                            " · updated {}s ago",
                                            synced.elapsed().as_secs()
                                        )
                                    }
                                    _ => self.status.clone(),
                                };
                                ui.label(RichText::new(details).size(11.0).color(MUTED));
                                if let Some(error) = &self.last_error {
                                    ui.label(RichText::new(error).size(11.0).color(ERROR));
                                }
                            });
                        }
                    });
                ui.add_space(7.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Time provided by public NTP servers")
                            .size(11.0)
                            .color(MUTED),
                    );
                });
            });

        ctx.request_repaint_after(Duration::from_millis(25));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.preferences.save();
    }
}

#[cfg(target_os = "linux")]
fn play_minute_signal() {
    std::thread::spawn(|| {
        const SAMPLE_RATE: u32 = 44_100;
        const SHORT_PIP_MS: usize = 100;
        const LONG_PIP_MS: usize = 500;
        const SLOT_MS: usize = 1_000;
        const PIP_COUNT: usize = 5;
        const TOTAL_MS: usize = PIP_COUNT * SLOT_MS + LONG_PIP_MS;
        const FADE_IN_SAMPLES: usize = 220; // 5 ms
        const FADE_OUT_SAMPLES: usize = 440; // 10 ms

        let total_samples = SAMPLE_RATE as usize * TOTAL_MS / 1_000;
        let short_samples = SAMPLE_RATE as usize * SHORT_PIP_MS / 1_000;
        let long_samples = SAMPLE_RATE as usize * LONG_PIP_MS / 1_000;
        let slot_samples = SAMPLE_RATE as usize * SLOT_MS / 1_000;
        let mut pcm = Vec::with_capacity(total_samples * 2);

        for sample_index in 0..total_samples {
            let position_in_sequence = sample_index;
            let slot = position_in_sequence / slot_samples;
            let position_in_slot = position_in_sequence % slot_samples;
            let pip_length = if slot < PIP_COUNT { short_samples } else { long_samples };

            let value = if position_in_slot < pip_length {
                let fade_in = (position_in_slot as f32 / FADE_IN_SAMPLES as f32).min(1.0);
                let remaining = pip_length - position_in_slot;
                let fade_out = (remaining as f32 / FADE_OUT_SAMPLES as f32).min(1.0);
                let fade = fade_in.min(fade_out);
                let t = position_in_slot as f32 / SAMPLE_RATE as f32;
                (t * std::f32::consts::TAU * 1_000.0).sin() * 0.22 * fade
            } else {
                0.0
            };

            let sample = (value * i16::MAX as f32) as i16;
            pcm.extend_from_slice(&sample.to_le_bytes());
        }

        let paplay = Command::new("paplay")
            .args(["--raw", "--format=s16le", "--rate=44100", "--channels=1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut child) = paplay {
            if let Some(mut stdin) = child.stdin.take() { let _ = stdin.write_all(&pcm); }
            let _ = child.wait();
            return;
        }
        if let Ok(mut child) = Command::new("aplay")
            .args(["-q", "-t", "raw", "-f", "S16_LE", "-r", "44100", "-c", "1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() { let _ = stdin.write_all(&pcm); }
            let _ = child.wait();
        }
    });
}

// Windows uses the native Beep API. Each short pip starts one second after
// the previous one; the long pip begins at the minute boundary.
#[cfg(target_os = "android")]
static ANDROID_VM: OnceLock<jni::JavaVM> = OnceLock::new();

#[cfg(target_os = "android")]
fn play_minute_signal() {
    std::thread::spawn(|| {
        let Some(vm) = ANDROID_VM.get() else { return; };
        use jni::objects::JValue;
        let Ok(mut env) = vm.attach_current_thread() else { return; };
        let result = (|| -> jni::errors::Result<()> {
            let tone = env.new_object(
                "android/media/ToneGenerator",
                "(II)V",
                &[JValue::Int(4), JValue::Int(100)],
            )?;
            for _ in 0..5 {
                env.call_method(&tone, "startTone", "(I)Z", &[JValue::Int(24)])?;
                std::thread::sleep(Duration::from_millis(100));
                env.call_method(&tone, "stopTone", "()V", &[])?;
                std::thread::sleep(Duration::from_millis(900));
            }
            env.call_method(&tone, "startTone", "(I)Z", &[JValue::Int(24)])?;
            std::thread::sleep(Duration::from_millis(500));
            env.call_method(&tone, "stopTone", "()V", &[])?;
            env.call_method(&tone, "release", "()V", &[])?;
            Ok(())
        })();
        let _ = result;
    });
}

// Windows uses the native Beep API. Each short pip starts one second after
// the previous one; the long pip begins at the minute boundary.
#[cfg(target_os = "windows")]
fn play_minute_signal() {
    std::thread::spawn(|| {
        use std::thread::sleep;
        for _ in 0..5 {
            unsafe {
                windows_sys::Win32::System::Diagnostics::Debug::Beep(1_000, 100);
            }
            sleep(Duration::from_millis(900));
        }
        unsafe {
            windows_sys::Win32::System::Diagnostics::Debug::Beep(1_000, 500);
        }
    });
}

fn draw_hand(
    painter: &egui::Painter,
    center: egui::Pos2,
    fraction: f32,
    length: f32,
    width: f32,
    color: Color32,
) {
    let angle = fraction * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    painter.line_segment(
        [center, center + Vec2::angled(angle) * length],
        Stroke::new(width, color),
    );
}

fn atomic_now(offset_seconds: Option<f64>) -> DateTime<Utc> {
    let system = SystemTime::now();
    let adjusted = offset_seconds
        .map(|offset| apply_clock_offset(system, offset))
        .unwrap_or(system);
    DateTime::<Utc>::from(adjusted)
}

fn save_screenshot(
    path: &Path,
    image: &egui::ColorImage,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    let bytes: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|pixel| pixel.to_array())
        .collect();
    image::save_buffer(
        path,
        &bytes,
        image.size[0] as u32,
        image.size[1] as u32,
        image::ColorType::Rgba8,
    )?;
    Ok(())
}

fn query_ntp(host: &str) -> Result<(f64, f64), String> {
    let addresses: Vec<_> = (host, 123)
        .to_socket_addrs()
        .map_err(|error| format!("Could not resolve {host}: {error}"))?
        .collect();
    if addresses.is_empty() {
        return Err(format!("No addresses found for {host}"));
    }
    let mut last_error = None;
    for address in addresses {
        match query_ntp_address(address) {
            Ok(result) => return Ok(result),
            Err(error) => last_error = Some(error.to_string()),
        }
    }
    Err(last_error.unwrap_or_else(|| format!("No usable address for {host}")))
}

fn query_ntp_address(address: std::net::SocketAddr) -> io::Result<(f64, f64)> {
    let bind = if address.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let socket = UdpSocket::bind(bind)?;
    socket.connect(address)?;
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    let sent_at = SystemTime::now();
    let mut request = [0u8; 48];
    request[0] = 0x23;
    let ntp_seconds = sent_at
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .wrapping_add(2_208_988_800) as u32;
    request[40..44].copy_from_slice(&ntp_seconds.to_be_bytes());
    socket.send(&request)?;
    let mut response = [0u8; 48];
    let received_bytes = socket.recv(&mut response)?;
    let received_at = SystemTime::now();
    let mode = response[0] & 0x07;
    let stratum = response[1];
    if received_bytes < 48 || mode != 4 || !(1..=15).contains(&stratum) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "server returned an invalid NTP response",
        ));
    }
    if response[24..32] != request[40..48] {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "server response did not match the request",
        ));
    }

    let t1 = unix_seconds(sent_at);
    let t2 = timestamp_to_unix(&response[32..40], t1);
    let t3 = timestamp_to_unix(&response[40..48], t2);
    let t4 = unix_seconds(received_at);
    let offset = calculate_ntp_offset(t1, t2, t3, t4);
    let round_trip = ((t4 - t1) - (t3 - t2)).max(0.0) * 1000.0;
    Ok((offset, round_trip))
}

fn calculate_ntp_offset(t1: f64, t2: f64, t3: f64, t4: f64) -> f64 {
    ((t2 - t1) + (t3 - t4)) / 2.0
}

fn apply_clock_offset(system_time: SystemTime, offset_seconds: f64) -> SystemTime {
    if offset_seconds >= 0.0 {
        system_time + Duration::from_secs_f64(offset_seconds)
    } else {
        system_time - Duration::from_secs_f64(-offset_seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_clock_offset, calculate_ntp_offset};
    use std::time::{Duration, SystemTime};

    #[test]
    fn ntp_offset_uses_the_four_timestamp_formula() {
        let offset = calculate_ntp_offset(1000.0, 1000.050, 1000.051, 1000.021);
        assert!((offset - 0.040).abs() < 1e-9);
    }

    #[test]
    fn fixed_clock_offset_does_not_speed_up_elapsed_time() {
        let first = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
        let second = first + Duration::from_secs(3);
        let offset = 0.250;
        let first_adjusted = apply_clock_offset(first, offset);
        let second_adjusted = apply_clock_offset(second, offset);
        let elapsed = second_adjusted.duration_since(first_adjusted).unwrap();
        assert!((elapsed.as_secs_f64() - 3.0).abs() < 1e-9);
    }
}

fn unix_seconds(time: SystemTime) -> f64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

fn timestamp_to_unix(timestamp: &[u8], reference_unix: f64) -> f64 {
    const NTP_UNIX_DELTA: f64 = 2_208_988_800.0;
    const ERA: f64 = 4_294_967_296.0;
    let seconds = u32::from_be_bytes(timestamp[0..4].try_into().expect("NTP seconds field")) as f64;
    let fraction =
        u32::from_be_bytes(timestamp[4..8].try_into().expect("NTP fraction field")) as f64 / ERA;
    let reference_ntp = reference_unix + NTP_UNIX_DELTA;
    let era = ((reference_ntp - seconds) / ERA).round();
    seconds + era * ERA + fraction - NTP_UNIX_DELTA
}

fn screenshot_argument() -> Result<Option<PathBuf>, String> {
    let mut args = std::env::args().skip(1);
    let mut screenshot = None;
    while let Some(argument) = args.next() {
        if argument == "--screenshot" {
            let path = args.next().ok_or("--screenshot requires a file path")?;
            screenshot = Some(PathBuf::from(path));
        } else {
            return Err(format!("Unknown argument: {argument}"));
        }
    }
    Ok(screenshot)
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    if let Ok(vm) = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) } {
        let _ = ANDROID_VM.set(vm);
    }
    if let Some(data_path) = app.internal_data_path() {
        let _ = std::fs::create_dir_all(&data_path);
        std::env::set_var("HOME", data_path);
    }

    let options = eframe::NativeOptions {
        android_app: Some(app),
        ..Default::default()
    };
    let screenshot_failed = Arc::new(AtomicBool::new(false));
    let app_screenshot_failed = Arc::clone(&screenshot_failed);
    eframe::run_native(
        "Atomic Watch",
        options,
        Box::new(move |creation| {
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = BG;
            visuals.window_fill = PANEL;
            visuals.widgets.noninteractive.fg_stroke.color = TEXT;
            visuals.widgets.inactive.bg_fill = PANEL_LIGHT;
            visuals.widgets.hovered.bg_fill = Color32::from_rgb(38, 57, 78);
            visuals.widgets.active.bg_fill = Color32::from_rgb(48, 77, 94);
            creation.egui_ctx.set_visuals(visuals);
            Ok(Box::new(AtomicWatch::new(None, app_screenshot_failed)))
        }),
    )
    .expect("Atomic Watch failed to start on Android");
}

#[cfg(not(target_os = "android"))]
fn main() -> eframe::Result<()> {
    let screenshot_path = match screenshot_argument() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let preferences = Preferences::load();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Atomic Watch")
        .with_inner_size([preferences.width, preferences.height])
        .with_min_inner_size([400.0, 290.0])
        .with_window_level(if preferences.always_on_top {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        });
    if let (Some(x), Some(y)) = (preferences.x, preferences.y) {
        viewport = viewport.with_position([x, y]);
    }
    if screenshot_path.is_some() {
        viewport = viewport.with_active(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let screenshot_failed = Arc::new(AtomicBool::new(false));
    let app_screenshot_failed = Arc::clone(&screenshot_failed);
    eframe::run_native(
        "Atomic Watch",
        options,
        Box::new(move |creation| {
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = BG;
            visuals.window_fill = PANEL;
            visuals.widgets.noninteractive.fg_stroke.color = TEXT;
            visuals.widgets.inactive.bg_fill = PANEL_LIGHT;
            visuals.widgets.hovered.bg_fill = Color32::from_rgb(38, 57, 78);
            visuals.widgets.active.bg_fill = Color32::from_rgb(48, 77, 94);
            creation.egui_ctx.set_visuals(visuals);
            Ok(Box::new(AtomicWatch::new(
                screenshot_path,
                app_screenshot_failed,
            )))
        }),
    )?;
    if screenshot_failed.load(Ordering::Relaxed) {
        std::process::exit(1);
    }
    Ok(())
}
