use alvr_common::{glam::UVec2, parking_lot::Mutex};
use alvr_gui_common::theme;
use alvr_overlay_protocol::{OverlayHostConfig, VoiceLanguage, VoiceModelEngine, VoiceModelId};
use alvr_overlay_server::{
    display_mode::primary_supported_resolutions,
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

pub struct OverlayTab {
    config_dir: PathBuf,
    config: OverlayHostConfig,
    last_mtime: Option<SystemTime>,
    last_reload_check: Instant,
    supported_primary_resolutions: Vec<UVec2>,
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
        let supported_primary_resolutions = primary_supported_resolutions();
        let mic_devices = list_input_devices();
        Self {
            config_dir,
            config,
            last_mtime,
            last_reload_check: Instant::now(),
            supported_primary_resolutions,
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

    fn poll_external_changes(&mut self) {
        if self.last_reload_check.elapsed().as_secs_f32() >= 1.5 {
            self.last_reload_check = Instant::now();
            let mtime = host_config_modified_time(&self.config_dir);
            if mtime != self.last_mtime {
                self.last_mtime = mtime;
                self.config = load_host_config(&self.config_dir);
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
        self.poll_external_changes();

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
                            for (res, label) in [
                                (UVec2::new(1920, 1080), "1080p (1920x1080)"),
                                (UVec2::new(2560, 1440), "1440p (2560x1440)"),
                                (UVec2::new(3840, 2160), "4K (3840x2160)"),
                            ] {
                                changed |= ui
                                    .selectable_value(
                                        &mut self.config.max_atlas_resolution,
                                        res,
                                        label,
                                    )
                                    .changed();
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

                        ui.label("Use Optimal Resolution");
                        changed |= ui
                            .checkbox(
                                &mut self.config.use_optimal_resolution,
                                "Temporarily switch primary monitor resolution while connected (restores on disconnect)",
                            )
                            .changed();
                        ui.end_row();

                        if self.config.use_optimal_resolution {
                            ui.label("Optimal Resolution");
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    for (res, label) in [
                                        (UVec2::new(1920, 1080), "1920x1080 (Quest 2)"),
                                        (UVec2::new(2560, 1440), "2560x1440 (Quest 3)"),
                                    ] {
                                        let supported = self.supported_primary_resolutions.is_empty()
                                            || self.supported_primary_resolutions.contains(&res);
                                        let selected = self.config.optimal_resolution == res;
                                        let resp = ui.add_enabled(
                                            supported,
                                            egui::Button::selectable(selected, label),
                                        );
                                        if resp.clicked() && !selected {
                                            self.config.optimal_resolution = res;
                                            changed = true;
                                        }
                                        if !supported {
                                            resp.on_disabled_hover_text(
                                                "Not supported by current primary monitor (enable NVIDIA DSR or a virtual display to add this resolution).",
                                            );
                                        }
                                    }
                                    if ui.button("Refresh").clicked() {
                                        self.supported_primary_resolutions =
                                            primary_supported_resolutions();
                                    }
                                });
                                if !self.supported_primary_resolutions.is_empty()
                                    && !self
                                        .supported_primary_resolutions
                                        .contains(&self.config.optimal_resolution)
                                {
                                    ui.label(
                                        RichText::new(format!(
                                            "{}x{} is not supported by the current primary monitor.",
                                            self.config.optimal_resolution.x,
                                            self.config.optimal_resolution.y
                                        ))
                                        .size(12.0)
                                        .color(theme::KO_RED),
                                    );
                                }
                            });
                            ui.end_row();
                        }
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
