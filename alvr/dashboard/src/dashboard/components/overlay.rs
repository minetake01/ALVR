use alvr_common::{glam::UVec2, parking_lot::Mutex};
use alvr_gui_common::theme;
use alvr_overlay_protocol::{
    CUSTOM_PPD_RANGE, OverlayHostConfig, VoiceLanguage, VoiceModelEngine, VoiceModelId,
};
use alvr_overlay_server::{
    display_mode::{
        HigherResolutionAvailability, MonitorDisplayStatus, enumerate_monitor_display_statuses,
        open_nvidia_control_panel,
    },
    host_config::{host_config_modified_time, load_host_config, save_host_config},
    voice::{
        MicRecorder, delete_model, download_model, is_model_installed, list_input_devices,
        models_root, transcribe_wav,
    },
};
use eframe::egui::{self, Color32, ComboBox, Frame, Grid, Margin, ProgressBar, RichText, ScrollArea, Slider, Ui};
use std::{
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Instant, SystemTime},
};

struct DownloadJobState {
    model: VoiceModelId,
    progress: f32,
    stage: String,
    finished: bool,
    error: Option<String>,
}

struct TestVoiceState {
    busy: bool,
    status: String,
    transcript: Option<String>,
    error: Option<String>,
}

const ATLAS_RESOLUTION_PRESETS: [(UVec2, &str); 3] = [
    (UVec2::new(1920, 1080), "1080p (1920x1080)"),
    (UVec2::new(2560, 1440), "1440p (2560x1440)"),
    (UVec2::new(3840, 2160), "4K (3840x2160)"),
];

pub struct OverlayTab {
    config_dir: PathBuf,
    config: OverlayHostConfig,
    last_mtime: Option<SystemTime>,
    last_reload_check: Instant,
    /// Live per-monitor resolution, scale factor, DPI, and upgrade availability.
    monitor_statuses: Vec<MonitorDisplayStatus>,
    mic_devices: Vec<String>,
    download_job: Option<Arc<Mutex<DownloadJobState>>>,
    test_recorder: Option<MicRecorder>,
    test_voice: Arc<Mutex<TestVoiceState>>,
    last_error: Option<String>,
}

impl OverlayTab {
    pub fn new() -> Self {
        let config_dir = crate::get_filesystem_layout().config_dir;
        let config = load_host_config(&config_dir);
        let last_mtime = host_config_modified_time(&config_dir);
        let monitor_statuses =
            enumerate_monitor_display_statuses(&config_dir, config.max_atlas_resolution);
        let mic_devices = list_input_devices();
        Self {
            config_dir,
            config,
            last_mtime,
            last_reload_check: Instant::now(),
            monitor_statuses,
            mic_devices,
            download_job: None,
            test_recorder: None,
            test_voice: Arc::new(Mutex::new(TestVoiceState {
                busy: false,
                status: String::new(),
                transcript: None,
                error: None,
            })),
            last_error: None,
        }
    }

    fn save(&mut self) {
        match save_host_config(&self.config_dir, &self.config) {
            Ok(()) => {
                self.last_mtime = host_config_modified_time(&self.config_dir);
                self.last_error = None;
            }
            Err(e) => {
                self.last_error = Some(format!("Failed to save overlay config: {e:#}"));
            }
        }
    }

    fn nvidia_control_panel_button(&mut self, ui: &mut Ui) {
        if ui
            .button("NVIDIA Control Panel")
            .on_hover_text(
                "Manage 3D settings → DSR - Factors: enable DL 1.78x (2560x1440) or 4.00x \
                 (3840x2160), then click Refresh.",
            )
            .clicked()
            && let Err(e) = open_nvidia_control_panel()
        {
            self.last_error = Some(format!("{e:#}"));
        }
    }

    fn refresh_monitor_statuses(&mut self) {
        self.monitor_statuses = enumerate_monitor_display_statuses(
            &self.config_dir,
            self.config.max_atlas_resolution,
        );
    }

    fn poll_external_changes(&mut self) {
        if self.last_reload_check.elapsed().as_secs_f32() >= 1.5 {
            self.last_reload_check = Instant::now();
            let mtime = host_config_modified_time(&self.config_dir);
            if mtime != self.last_mtime {
                self.last_mtime = mtime;
                self.config = load_host_config(&self.config_dir);
                self.refresh_monitor_statuses();
            }
        }
    }

    fn start_download(&mut self, model: VoiceModelId, ctx: egui::Context) {
        if self.download_job.is_some() {
            return;
        }
        let state = Arc::new(Mutex::new(DownloadJobState {
            model,
            progress: 0.0,
            stage: format!("Starting download for {}...", model.display_name()),
            finished: false,
            error: None,
        }));
        self.download_job = Some(Arc::clone(&state));
        let config_dir = self.config_dir.clone();

        thread::Builder::new()
            .name("alvr-overlay-model-dl".into())
            .spawn(move || {
                let state_cb = Arc::clone(&state);
                let ctx_cb = ctx.clone();
                let res = download_model(&config_dir, model, move |p, stage| {
                    let mut s = state_cb.lock();
                    s.progress = p;
                    s.stage = stage.to_owned();
                    ctx_cb.request_repaint();
                });
                let mut s = state.lock();
                s.finished = true;
                match res {
                    Ok(()) => {
                        s.progress = 1.0;
                        s.stage = "Installed".into();
                    }
                    Err(e) => {
                        s.error = Some(format!("{e:#}"));
                    }
                }
                ctx.request_repaint();
            })
            .ok();
    }

    fn section_frame() -> Frame {
        Frame::new()
            .fill(theme::LIGHTER_BG)
            .corner_radius(8.0)
            .inner_margin(Margin::same(14))
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let atlas_before = self.config.max_atlas_resolution;
        self.poll_external_changes();
        if self.config.max_atlas_resolution != atlas_before {
            self.refresh_monitor_statuses();
        }

        // Handle finished download completion
        if let Some(job_arc) = &self.download_job {
            let done_info = {
                let job = job_arc.lock();
                if job.finished {
                    Some((job.model, job.error.clone()))
                } else {
                    None
                }
            };
            if let Some((model, err)) = done_info {
                self.download_job = None;
                if let Some(msg) = err {
                    self.last_error = Some(msg);
                } else {
                    self.config.voice_model = Some(model);
                    self.save();
                }
            }
        }

        let mut changed = false;

        ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Changes are saved automatically and synced live to connected headsets.")
                        .color(theme::FG),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Reset Defaults").clicked() {
                        self.config = OverlayHostConfig::default();
                        changed = true;
                        self.refresh_monitor_statuses();
                    }
                });
            });

            if let Some(err) = &self.last_error {
                ui.add_space(6.0);
                ui.label(RichText::new(err).color(theme::KO_RED));
            }

            ui.add_space(10.0);

            // 1. Video & Encoding (PC streamer settings)
            Self::section_frame().show(ui, |ui| {
                ui.heading("Video & Encoding");
                ui.add_space(6.0);
                Grid::new("overlay_video_grid")
                    .num_columns(2)
                    .spacing([24.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Overlay Bitrate");
                        changed |= ui
                            .add(
                                Slider::new(&mut self.config.bitrate_mbps, 10..=100)
                                    .suffix(" Mbps"),
                            )
                            .changed();
                        ui.end_row();

                        ui.label("Max Atlas Resolution");
                        ui.horizontal(|ui| {
                            for (res, label) in ATLAS_RESOLUTION_PRESETS {
                                if ui
                                    .selectable_value(
                                        &mut self.config.max_atlas_resolution,
                                        res,
                                        label,
                                    )
                                    .changed()
                                {
                                    changed = true;
                                    self.refresh_monitor_statuses();
                                }
                            }
                        });
                        ui.end_row();

                        ui.label("Max FPS");
                        ui.horizontal(|ui| {
                            for fps in [30u32, 45, 60] {
                                changed |= ui
                                    .selectable_value(
                                        &mut self.config.max_fps,
                                        fps,
                                        format!("{fps} fps"),
                                    )
                                    .changed();
                            }
                        });
                        ui.end_row();

                        ui.label("Pre-Encode Sharpening (CAS)");
                        let mut sharp_pct = (self.config.pre_encode_sharpening * 100.0).round() as u32;
                        if ui
                            .add(Slider::new(&mut sharp_pct, 0..=100).suffix("%"))
                            .changed()
                        {
                            self.config.pre_encode_sharpening = sharp_pct as f32 / 100.0;
                            changed = true;
                        }
                        ui.end_row();

                        let any_available = self
                            .monitor_statuses
                            .iter()
                            .any(|m| m.availability == HigherResolutionAvailability::Available);
                        let smallest_blocked = self
                            .monitor_statuses
                            .iter()
                            .filter_map(|m| match m.availability {
                                HigherResolutionAvailability::BlockedByAtlasLimit(res) => Some(res),
                                _ => None,
                            })
                            .min_by_key(|r| (r.x, r.y));
                        let mut refresh_needed = false;

                        ui.label("Resolution");
                        ui.horizontal_wrapped(|ui| {
                            let mut shown_off = false;
                            let value = if any_available {
                                &mut self.config.auto_apply_optimized_resolution
                            } else {
                                &mut shown_off
                            };
                            let resp = ui.add_enabled(
                                any_available,
                                egui::Checkbox::new(value, "Use Optimized Resolution"),
                            );
                            changed |= resp.changed();
                            if any_available {
                                resp.on_hover_text(
                                    "Re-applies each monitor's optimized resolution when a \
                                     headset connects and restores the original on disconnect. \
                                     Turning this off restores all monitors immediately.",
                                );
                            } else if let Some(needed) = smallest_blocked {
                                resp.on_disabled_hover_text(format!(
                                    "Higher monitor resolutions exist (from {}x{}) but exceed \
                                     the Max Atlas Resolution.",
                                    needed.x, needed.y
                                ));
                                match ATLAS_RESOLUTION_PRESETS
                                    .iter()
                                    .find(|(r, _)| r.x >= needed.x && r.y >= needed.y)
                                {
                                    Some(&(preset, label)) => {
                                        ui.label(
                                            RichText::new("Max Atlas Resolution is too low.")
                                                .size(12.0)
                                                .color(theme::KO_RED),
                                        );
                                        if ui
                                            .button(format!("Set Max Atlas to {label}"))
                                            .clicked()
                                        {
                                            self.config.max_atlas_resolution = preset;
                                            changed = true;
                                            refresh_needed = true;
                                        }
                                    }
                                    None => {
                                        ui.label(
                                            RichText::new(format!(
                                                "Next mode ({}x{}) exceeds Max Atlas Resolution. \
                                                 Choose a smaller DSR factor.",
                                                needed.x, needed.y
                                            ))
                                            .size(12.0)
                                            .color(theme::KO_RED),
                                        );
                                        self.nvidia_control_panel_button(ui);
                                    }
                                }
                            } else {
                                resp.on_disabled_hover_text(
                                    "No connected monitor has a higher resolution to switch \
                                     to. Enable DSR / DLDSR in the NVIDIA Control Panel \
                                     (Manage 3D settings → DSR - Factors), then click \
                                     Refresh.",
                                );
                                self.nvidia_control_panel_button(ui);
                            }
                            if ui
                                .button("Refresh")
                                .on_hover_text("Re-check connected monitors' resolutions.")
                                .clicked()
                            {
                                refresh_needed = true;
                            }
                        });
                        ui.end_row();

                        ui.label("OS Scaling (DPI)");
                        changed |= ui
                            .checkbox(
                                &mut self.config.auto_adjust_dpi_scaling,
                                "Auto-adjust with resolution",
                            )
                            .on_hover_text(
                                "Temporarily scales Windows text/UI size (to the nearest 25% \
                                 step) proportionally when ALVR changes monitor resolution, so \
                                 physical monitors stay readable and multi-monitor scaling \
                                 stays consistent. Restored automatically on disconnect.",
                            )
                            .changed();
                        ui.end_row();

                        if !self.monitor_statuses.is_empty() {
                            ui.label("Monitors");
                            ui.scope(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.vertical(|ui| {
                                    let statuses = self.monitor_statuses.clone();
                                    for m in statuses {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            let label = if m.is_primary {
                                                format!("Display {} (Primary)", m.display_index + 1)
                                            } else {
                                                format!("Display {}", m.display_index + 1)
                                            };
                                            let scale = m.scale_factor();
                                            let mut summary = format!(
                                                "{}×{} ({scale:.2}x)",
                                                m.current_resolution.x, m.current_resolution.y
                                            );
                                            if let Some(dpi) = m.dpi_percent {
                                                summary.push_str(&format!(" • {dpi}%"));
                                            }
                                            ui.label(RichText::new(label).size(12.0).strong());
                                            ui.label(
                                                RichText::new(summary)
                                                    .size(12.0)
                                                    .color(theme::FG),
                                            );

                                            if let Some(saved_res) = self
                                                .config
                                                .optimized_resolutions
                                                .get(&m.device_name)
                                                .copied()
                                            {
                                                if saved_res != m.current_resolution {
                                                    let saved_scale = if m.original_resolution.x > 0
                                                    {
                                                        saved_res.x as f32
                                                            / m.original_resolution.x as f32
                                                    } else {
                                                        1.0
                                                    };
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "→ {}×{} ({saved_scale:.2}x)",
                                                            saved_res.x, saved_res.y
                                                        ))
                                                        .size(11.5)
                                                        .color(theme::FG),
                                                    );
                                                }
                                                if ui
                                                    .small_button("Reset")
                                                    .on_hover_text(
                                                        "Forget this monitor's optimized \
                                                         resolution and restore it immediately \
                                                         if connected.",
                                                    )
                                                    .clicked()
                                                {
                                                    self.config
                                                        .optimized_resolutions
                                                        .remove(&m.device_name);
                                                    changed = true;
                                                    refresh_needed = true;
                                                }
                                            }
                                        });
                                    }
                                });
                            });
                            ui.end_row();
                        }

                        if refresh_needed {
                            self.refresh_monitor_statuses();
                        }
                    });

                ui.add_space(6.0);
                egui::CollapsingHeader::new("Advanced: Headset Pixels Per Degree")
                    .id_salt("overlay_custom_ppd")
                    .default_open(self.config.custom_ppd.is_some())
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(
                                "Used by the VR toolbar's \"optimize resolution\" button to decide \
                                 how many desktop pixels a panel can show. By default it is \
                                 estimated from the headset model (Quest 3: 25, Quest Pro: 22, \
                                 Quest 2 / 3S: 20).",
                            )
                            .size(12.0)
                            .color(theme::FG),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let mut custom = self.config.custom_ppd.is_some();
                            if ui.checkbox(&mut custom, "Use custom PPD").changed() {
                                self.config.custom_ppd = custom.then_some(25.0);
                                changed = true;
                            }
                            if let Some(ppd) = &mut self.config.custom_ppd {
                                changed |= ui
                                    .add(
                                        Slider::new(ppd, CUSTOM_PPD_RANGE)
                                            .step_by(0.5)
                                            .suffix(" px/°"),
                                    )
                                    .changed();
                            }
                        });
                    });
            });

            ui.add_space(12.0);

            // 2. Host Integration
            Self::section_frame().show(ui, |ui| {
                ui.heading("Host Integration");
                ui.add_space(6.0);
                changed |= ui
                    .checkbox(
                        &mut self.config.notifications_enabled,
                        "Forward Windows toast notifications into VR",
                    )
                    .changed();
            });

            ui.add_space(12.0);

            // 3. Opt-In Voice Input (Local Speech-to-Text)
            Self::section_frame().show(ui, |ui| {
                ui.heading("Voice Input (Opt-In Local Speech-to-Text)");
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Strictly opt-in: disabled by default and nothing is downloaded until you explicitly click Download for a model below.",
                    )
                    .size(12.5)
                    .color(Color32::from_rgb(165, 175, 190)),
                );
                ui.add_space(8.0);

                changed |= ui
                    .checkbox(
                        &mut self.config.voice_enabled,
                        "Enable Voice Input button on the VR Keyboard",
                    )
                    .changed();

                if self.config.voice_enabled {
                    ui.add_space(8.0);
                    Grid::new("overlay_voice_cfg_grid")
                        .num_columns(2)
                        .spacing([24.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("Recognition Language");
                            ui.horizontal(|ui| {
                                changed |= ui
                                    .selectable_value(
                                        &mut self.config.voice_language,
                                        VoiceLanguage::Auto,
                                        "Auto",
                                    )
                                    .changed();
                                changed |= ui
                                    .selectable_value(
                                        &mut self.config.voice_language,
                                        VoiceLanguage::Japanese,
                                        "Japanese (ja)",
                                    )
                                    .changed();
                                changed |= ui
                                    .selectable_value(
                                        &mut self.config.voice_language,
                                        VoiceLanguage::English,
                                        "English (en)",
                                    )
                                    .changed();
                            });
                            ui.end_row();

                            ui.label("Microphone Input");
                            ui.horizontal(|ui| {
                                let current_label = self
                                    .config
                                    .voice_mic_device
                                    .as_deref()
                                    .unwrap_or("System Default");
                                ComboBox::from_id_salt("overlay_voice_mic_combo")
                                    .selected_text(current_label)
                                    .width(320.0)
                                    .show_ui(ui, |ui| {
                                        if ui
                                            .selectable_label(
                                                self.config.voice_mic_device.is_none(),
                                                "System Default",
                                            )
                                            .clicked()
                                        {
                                            self.config.voice_mic_device = None;
                                            changed = true;
                                        }
                                        for dev in &self.mic_devices {
                                            let selected =
                                                self.config.voice_mic_device.as_deref() == Some(dev.as_str());
                                            if ui.selectable_label(selected, dev).clicked() {
                                                self.config.voice_mic_device = Some(dev.clone());
                                                changed = true;
                                            }
                                        }
                                    });
                                if ui.button("Refresh").clicked() {
                                    self.mic_devices = list_input_devices();
                                }
                            });
                            ui.end_row();
                        });

                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(format!(
                            "Models directory: {}",
                            models_root(&self.config_dir).display()
                        ))
                        .size(12.0)
                        .color(Color32::from_rgb(150, 160, 175)),
                    );
                    ui.add_space(6.0);

                    if let Some(job_arc) = &self.download_job {
                        let (stage, prog) = {
                            let j = job_arc.lock();
                            (j.stage.clone(), j.progress)
                        };
                        ui.label(RichText::new(stage).color(theme::ACCENT));
                        if prog >= 0.0 {
                            ui.add(ProgressBar::new(prog).show_percentage());
                        } else {
                            ui.spinner();
                        }
                        ui.add_space(8.0);
                    }

                    let busy_downloading = self.download_job.is_some();
                    let mut to_download: Option<VoiceModelId> = None;
                    let mut to_delete: Option<VoiceModelId> = None;

                    Grid::new("overlay_voice_models_grid")
                        .striped(true)
                        .spacing([14.0, 8.0])
                        .show(ui, |ui| {
                            ui.strong("Model");
                            ui.strong("Engine");
                            ui.strong("Languages");
                            ui.strong("Size");
                            ui.strong("Status / Action");
                            ui.end_row();

                            for &model in VoiceModelId::ALL {
                                let installed = is_model_installed(&self.config_dir, model);
                                let active = installed && self.config.voice_model == Some(model);

                                ui.label(model.display_name());
                                ui.label(match model.engine() {
                                    VoiceModelEngine::WhisperCpp => "whisper.cpp",
                                    VoiceModelEngine::Phonon => "Phonon (Python)",
                                });
                                ui.label(model.languages_label());
                                ui.label(model.size_label());

                                ui.horizontal(|ui| {
                                    if active {
                                        ui.label(RichText::new("Active").color(theme::OK_GREEN).strong());
                                    } else if installed {
                                        if ui.button("Use").clicked() {
                                            self.config.voice_model = Some(model);
                                            changed = true;
                                        }
                                    } else if ui
                                        .add_enabled(!busy_downloading, egui::Button::new("Download"))
                                        .clicked()
                                    {
                                        to_download = Some(model);
                                    }

                                    if installed
                                        && ui
                                            .add_enabled(!busy_downloading, egui::Button::new("Delete"))
                                            .clicked()
                                    {
                                        to_delete = Some(model);
                                    }
                                });
                                ui.end_row();
                            }
                        });

                    if let Some(m) = to_download {
                        self.start_download(m, ui.ctx().clone());
                    }
                    if let Some(m) = to_delete {
                        if let Err(e) = delete_model(&self.config_dir, m) {
                            self.last_error = Some(format!("Failed to delete model: {e:#}"));
                        } else {
                            if self.config.voice_model == Some(m) {
                                self.config.voice_model = None;
                            }
                            changed = true;
                        }
                    }

                    // Live Mic & STT Test inside Dashboard
                    ui.add_space(10.0);
                    let active_ready = self
                        .config
                        .voice_model
                        .filter(|&m| is_model_installed(&self.config_dir, m));
                    let (test_busy, test_status, test_transcript, test_err) = {
                        let tv = self.test_voice.lock();
                        (
                            tv.busy,
                            tv.status.clone(),
                            tv.transcript.clone(),
                            tv.error.clone(),
                        )
                    };

                    ui.horizontal(|ui| {
                        if self.test_recorder.is_some() {
                            if ui
                                .button(RichText::new("■ Stop & Transcribe").color(theme::KO_RED))
                                .clicked()
                                && let Some(rec) = self.test_recorder.take()
                                && let Some(model) = active_ready
                            {
                                let wav = std::env::temp_dir().join("alvr_overlay_dash_test.wav");
                                match rec.stop_and_write_wav(&wav) {
                                    Ok(_) => {
                                        let tv = Arc::clone(&self.test_voice);
                                        {
                                            let mut l = tv.lock();
                                            l.busy = true;
                                            l.status = "Transcribing...".into();
                                            l.error = None;
                                        }
                                        let dir = self.config_dir.clone();
                                        let lang = self.config.voice_language;
                                        let ctx = ui.ctx().clone();
                                        thread::spawn(move || {
                                            let res = transcribe_wav(&dir, model, lang, &wav);
                                            let _ = std::fs::remove_file(&wav);
                                            let mut l = tv.lock();
                                            l.busy = false;
                                            match res {
                                                Ok(text) => {
                                                    l.status = "Done".into();
                                                    l.transcript = Some(text);
                                                }
                                                Err(e) => {
                                                    l.status = String::new();
                                                    l.error = Some(format!("{e:#}"));
                                                }
                                            }
                                            ctx.request_repaint();
                                        });
                                    }
                                    Err(e) => {
                                        self.test_voice.lock().error =
                                            Some(format!("Audio write failed: {e:#}"));
                                    }
                                }
                            }
                            ui.label(RichText::new("Listening...").color(theme::ACCENT));
                        } else {
                            let can_test = active_ready.is_some() && !test_busy;
                            if ui
                                .add_enabled(can_test, egui::Button::new("🎤 Test Mic & Transcribe"))
                                .clicked()
                            {
                                match MicRecorder::start(self.config.voice_mic_device.as_deref()) {
                                    Ok(rec) => {
                                        self.test_recorder = Some(rec);
                                        let mut tv = self.test_voice.lock();
                                        tv.error = None;
                                        tv.status = "Recording...".into();
                                    }
                                    Err(e) => {
                                        self.test_voice.lock().error =
                                            Some(format!("Mic open failed: {e:#}"));
                                    }
                                }
                            }
                            if !test_status.is_empty() {
                                ui.label(test_status);
                            }
                        }
                    });

                    if let Some(err) = test_err {
                        ui.label(RichText::new(err).color(theme::KO_RED));
                    }
                    if let Some(text) = test_transcript {
                        ui.label(
                            RichText::new(format!("Result: \"{text}\"")).color(theme::OK_GREEN),
                        );
                    }
                }
            });
        });

        if changed {
            self.save();
        }
    }
}
