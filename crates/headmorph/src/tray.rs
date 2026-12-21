//! Tray GUI: Start/Stop, unified settings window, state icon and notifications.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::config::AppConfig;
use crate::engine::Engine;
use crate::error::{AppError, AppResult};
use crate::i18n::{Language, fill, tr};
use crate::models::{model_names, resolve_profile};
use crate::settings_window::{SettingsEvent, SettingsWindow};
use crate::state::AppState;

const MENU_ID_START_STOP: &str = "start-stop";
const MENU_ID_SETTINGS: &str = "settings";
const MENU_ID_QUIT: &str = "quit";

struct TrayMenu {
    status: MenuItem,
    start_stop: MenuItem,
    settings: MenuItem,
    quit: MenuItem,
    status_text: String,
    start_label: String,
    settings_label: String,
    quit_label: String,
}

impl TrayMenu {
    fn update(&mut self, state: &AppState, language: Language) {
        let text = tr(language);
        let status = match state {
            AppState::Idle => text.tray_status_idle.to_string(),
            AppState::Running => text.tray_status_running.to_string(),
            AppState::Error(message) => fill(text.tray_status_error, &[("message", message)]),
        };
        if status != self.status_text {
            self.status.set_text(&status);
            self.status_text = status;
        }
        let start_label = if matches!(state, AppState::Running) {
            text.stop
        } else {
            text.start
        };
        if start_label != self.start_label {
            self.start_stop.set_text(start_label);
            self.start_label = start_label.to_string();
        }
        if text.settings_menu != self.settings_label {
            self.settings.set_text(text.settings_menu);
            self.settings_label = text.settings_menu.to_string();
        }
        if text.quit != self.quit_label {
            self.quit.set_text(text.quit);
            self.quit_label = text.quit.to_string();
        }
    }
}

struct TrayApp {
    config_path: PathBuf,
    config: AppConfig,
    engine: Engine,
    tray: TrayIcon,
    menu: TrayMenu,
    last_state_key: String,
    settings: Option<SettingsWindow>,
    settings_tx: Sender<SettingsEvent>,
    settings_rx: Receiver<SettingsEvent>,
    last_output_check: Instant,
    last_menu_refresh: Instant,
    last_stats: Instant,
    last_resume_check: Instant,
    pending_resume: Option<bool>,
}

/// Runs the tray application until the user chooses Quit.
pub fn run_tray(config_path: PathBuf) -> AppResult<()> {
    let config = AppConfig::load_or_default(&config_path)?;
    let engine = Engine::new(&config)?;
    let (menu, tray_menu) = build_menu(&engine, config.language)?;
    let last_state_key = format!("{:?}:{:?}", engine.state(), config.language);
    let tray = TrayIconBuilder::new()
        .with_tooltip(tooltip_for(engine.state(), config.language))
        .with_icon(state_icon(engine.state()))
        .with_menu(Box::new(menu))
        .build()
        .map_err(|error| AppError::new(format!("failed to create tray icon: {error}")))?;
    let (settings_tx, settings_rx) = channel();
    let mut app = TrayApp {
        config_path,
        config,
        engine,
        tray,
        menu: tray_menu,
        last_state_key,
        settings: None,
        settings_tx,
        settings_rx,
        last_output_check: Instant::now(),
        last_menu_refresh: Instant::now(),
        last_stats: Instant::now(),
        last_resume_check: Instant::now(),
        pending_resume: None,
    };

    let receiver = MenuEvent::receiver();
    let terminate = Arc::new(AtomicBool::new(false));
    let _ = signal_hook::flag::register(signal_hook::consts::SIGINT, terminate.clone());
    let _ = signal_hook::flag::register(signal_hook::consts::SIGTERM, terminate.clone());
    loop {
        if terminate.load(Ordering::Relaxed) {
            app.engine.restore_output_volume()?;
            return Ok(());
        }
        if app.settings.is_some() {
            let context = gtk4::glib::MainContext::default();
            for _ in 0..64 {
                if !context.iteration(false) {
                    break;
                }
            }
        }
        app.engine.pump(Duration::from_millis(20));
        while let Ok(event) = app.settings_rx.try_recv() {
            app.handle_settings_event(event)?;
        }
        while let Ok(event) = receiver.try_recv() {
            if app.handle_menu_event(event.id.0.as_str())? {
                return Ok(());
            }
        }
        if app.engine.is_streaming() {
            if app.last_output_check.elapsed() >= Duration::from_millis(250) {
                app.last_output_check = Instant::now();
                if let Some(reason) = app.engine.check_output() {
                    app.fail(&reason, true)?;
                } else if let Some(reason) = app.engine.failure() {
                    app.fail(&reason, false)?;
                }
            }
            if matches!(app.engine.state(), AppState::Running)
                && app.last_stats.elapsed() >= Duration::from_secs(5)
            {
                app.last_stats = Instant::now();
                let stats = app.engine.stats();
                println!(
                    "running: input_frames={} output_frames={} underruns={} dropped={} xruns={}",
                    stats.input_frames,
                    stats.output_frames,
                    stats.underruns,
                    stats.dropped_samples,
                    stats.xruns
                );
            }
        }
        if app.pending_resume.is_some()
            && app.last_resume_check.elapsed() >= Duration::from_millis(500)
        {
            app.last_resume_check = Instant::now();
            app.try_resume()?;
        }
        if app.last_menu_refresh.elapsed() >= Duration::from_secs(2) {
            app.last_menu_refresh = Instant::now();
            app.refresh()?;
        }
    }
}

impl TrayApp {
    fn refresh(&mut self) -> AppResult<()> {
        self.menu.update(self.engine.state(), self.config.language);
        let state_key = format!("{:?}:{:?}", self.engine.state(), self.config.language);
        if state_key != self.last_state_key {
            self.tray
                .set_icon(Some(state_icon(self.engine.state())))
                .map_err(|error| AppError::new(format!("failed to set tray icon: {error}")))?;
            self.tray
                .set_tooltip(Some(tooltip_for(self.engine.state(), self.config.language)))
                .map_err(|error| AppError::new(format!("failed to set tray tooltip: {error}")))?;
            self.last_state_key = state_key;
        }
        self.sync_settings()
    }

    fn sync_settings(&mut self) -> AppResult<()> {
        if self.settings.is_none() {
            return Ok(());
        }
        let models = model_names(&self.config);
        let outputs = self.engine.available_outputs();
        if let (Ok((_, names)), Ok(list)) = (&models, &outputs)
            && let Some(settings) = &self.settings
        {
            settings.sync(self.engine.state(), list, &self.config, names);
        }
        Ok(())
    }

    fn open_settings(&mut self) -> AppResult<()> {
        if self.settings.is_none() {
            self.settings = Some(SettingsWindow::new(
                self.settings_tx.clone(),
                self.config.language,
            )?);
        }
        self.sync_settings()?;
        if let Some(settings) = &self.settings {
            if let Some(volume) = self.engine.output_volume(&self.config.output)? {
                settings.set_volume(volume);
            }
            settings.present();
        }
        Ok(())
    }

    fn handle_menu_event(&mut self, id: &str) -> AppResult<bool> {
        if id == MENU_ID_QUIT {
            self.engine.restore_output_volume()?;
            return Ok(true);
        }
        if id == MENU_ID_SETTINGS {
            if let Err(error) = self.open_settings() {
                let text = tr(self.config.language);
                notify_error(&fill(
                    text.notify_open_settings,
                    &[("error", &error.to_string())],
                ));
            }
            return Ok(false);
        }
        if id == MENU_ID_START_STOP {
            self.pending_resume = None;
            if matches!(self.engine.state(), AppState::Running) {
                self.engine.stop();
                self.refresh()?;
            } else {
                self.start_playback()?;
            }
            return Ok(false);
        }
        Ok(false)
    }

    fn handle_settings_event(&mut self, event: SettingsEvent) -> AppResult<()> {
        match event {
            SettingsEvent::OutputSelected(output) => {
                if self.config.output != output {
                    self.config.output = output;
                    if let Err(error) = self.engine.remember_output_volume(&self.config) {
                        eprintln!("warning: failed to remember output volume: {error}");
                    }
                    self.config_changed()?;
                    if let Some(settings) = &self.settings
                        && let Some(volume) = self.engine.output_volume(&self.config.output)?
                    {
                        settings.set_volume(volume);
                    }
                }
            }
            SettingsEvent::VolumeChanged(percent) => {
                let volume = percent.clamp(0.0, 100.0) / 100.0;
                if let Err(error) = self.engine.set_output_volume(&self.config.output, volume) {
                    eprintln!("warning: failed to set output volume: {error}");
                }
            }
            SettingsEvent::SourceSelected(model) => self.select_model(model, true)?,
            SettingsEvent::TargetSelected(model) => self.select_model(model, false)?,
            SettingsEvent::TapsChanged(taps) => {
                if self.config.fir_taps != taps {
                    self.config.fir_taps = taps;
                    self.config_changed()?;
                }
            }
            SettingsEvent::LanguageChanged(language) => {
                if self.config.language != language {
                    self.config.language = language;
                    if let Err(error) = self.config.save(&self.config_path) {
                        let text = tr(language);
                        notify_error(&fill(
                            text.notify_save_settings,
                            &[("error", &error.to_string())],
                        ));
                    }
                    self.refresh()?;
                }
            }
        }
        Ok(())
    }

    fn select_model(&mut self, model: String, source: bool) -> AppResult<()> {
        let other = if source {
            self.config.target_model.as_str()
        } else {
            self.config.source_model.as_str()
        };
        if other == model {
            let text = tr(self.config.language);
            notify_error(&fill(text.notify_same_model, &[("model", model.as_str())]));
            return Ok(());
        }
        let same = if source {
            self.config.source_model == model
        } else {
            self.config.target_model == model
        };
        if same {
            return Ok(());
        }
        if let Err(error) = crate::catalog::ensure_downloaded(&self.config, &model) {
            let text = tr(self.config.language);
            notify_error(&fill(
                text.notify_load_model,
                &[("model", model.as_str()), ("error", &error.to_string())],
            ));
            self.sync_settings()?;
            return Ok(());
        }
        if source {
            self.config.source_model = model;
        } else {
            self.config.target_model = model;
        }
        self.config_changed()
    }

    fn config_changed(&mut self) -> AppResult<()> {
        self.pending_resume = None;
        let was_running = matches!(self.engine.state(), AppState::Running);
        if was_running {
            self.engine.stop();
        }
        self.engine.clear_error();
        if let Err(error) = self.config.save(&self.config_path) {
            let text = tr(self.config.language);
            notify_error(&fill(
                text.notify_save_settings,
                &[("error", &error.to_string())],
            ));
        }
        if was_running {
            self.start_playback()?;
        } else if let Err(error) = self.engine.start_passthrough(&self.config) {
            let reason = error.to_string();
            self.engine.record_start_failure(&reason);
            let text = tr(self.config.language);
            notify_error(&fill(text.notify_start_bypass, &[("reason", &reason)]));
        }
        self.refresh()
    }

    fn start_playback(&mut self) -> AppResult<()> {
        self.engine.clear_error();
        let prepared = self
            .config
            .validate_for_run()
            .and_then(|_| resolve_profile(&self.config));
        let result = match prepared {
            Ok(profile) => self.engine.start(&self.config, &profile),
            Err(error) => Err(error),
        };
        match result {
            Ok(()) => {
                println!(
                    "HeadMorph correction: {} -> {}; output \"{}\" ({})",
                    self.config.source_model,
                    self.config.target_model,
                    self.engine.output_description(),
                    self.engine.output_id()
                );
                self.refresh()?;
            }
            Err(error) => {
                let reason = error.to_string();
                self.engine.record_start_failure(&reason);
                let text = tr(self.config.language);
                notify_error(&fill(text.notify_start, &[("reason", &reason)]));
                self.refresh()?;
            }
        }
        Ok(())
    }

    fn fail(&mut self, reason: &str, resumable: bool) -> AppResult<()> {
        let was_running = matches!(self.engine.state(), AppState::Running);
        self.engine.stop_with_error(reason);
        self.pending_resume = if resumable { Some(was_running) } else { None };
        notify_error(reason);
        self.refresh()
    }

    fn try_resume(&mut self) -> AppResult<()> {
        let Some(was_running) = self.pending_resume else {
            return Ok(());
        };
        if !matches!(self.engine.state(), AppState::Error(_))
            || self.config.output.trim().is_empty()
        {
            self.pending_resume = None;
            return Ok(());
        }
        match self.engine.output_available(&self.config.output) {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(error) => {
                eprintln!("warning: failed to check output availability: {error}");
                return Ok(());
            }
        }
        self.pending_resume = None;
        self.engine.clear_error();
        if was_running {
            self.start_playback()?;
        } else if let Err(error) = self.engine.start_passthrough(&self.config) {
            let reason = error.to_string();
            self.engine.record_start_failure(&reason);
            let text = tr(self.config.language);
            notify_error(&fill(text.notify_resume, &[("reason", &reason)]));
            self.refresh()?;
        }
        if matches!(self.engine.state(), AppState::Error(_)) {
            self.pending_resume = Some(was_running);
        } else {
            println!("HeadMorph: physical output reconnected; playback resumed");
            notify_info(tr(self.config.language).output_reconnected);
            self.refresh()?;
        }
        Ok(())
    }
}

fn build_menu(engine: &Engine, language: Language) -> AppResult<(Menu, TrayMenu)> {
    let menu = Menu::new();
    let status = MenuItem::with_id("status", "", false, None);
    let start_stop = MenuItem::with_id(MENU_ID_START_STOP, "", true, None);
    let settings = MenuItem::with_id(MENU_ID_SETTINGS, "", true, None);
    menu.append(&status)
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;
    menu.append(&start_stop)
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;
    menu.append(&settings)
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;
    let quit = MenuItem::with_id(MENU_ID_QUIT, "", true, None);
    menu.append(&quit)
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;
    let mut tray_menu = TrayMenu {
        status,
        start_stop,
        settings,
        quit,
        status_text: String::new(),
        start_label: String::new(),
        settings_label: String::new(),
        quit_label: String::new(),
    };
    tray_menu.update(engine.state(), language);
    Ok((menu, tray_menu))
}

fn tooltip_for(state: &AppState, language: Language) -> String {
    let text = tr(language);
    match state {
        AppState::Idle => text.tooltip_idle.to_string(),
        AppState::Running => text.tooltip_running.to_string(),
        AppState::Error(message) => fill(text.tooltip_error, &[("message", message)]),
    }
}

fn state_icon(state: &AppState) -> Icon {
    let (red, green, blue) = match state {
        AppState::Idle => (96, 125, 139),
        AppState::Running => (67, 160, 71),
        AppState::Error(_) => (229, 57, 53),
    };
    let size = 22_u32;
    let center = (size as f32 - 1.0) / 2.0;
    let outer = size as f32 / 2.0 - 1.0;
    let inner = outer - 2.0;
    let mut rgba = vec![0_u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let distance = (dx * dx + dy * dy).sqrt();
            let index = ((y * size + x) * 4) as usize;
            if distance <= outer {
                let (r, g, b) = if distance > inner || distance <= inner / 2.5 {
                    (240, 240, 240)
                } else {
                    (red, green, blue)
                };
                rgba[index] = r;
                rgba[index + 1] = g;
                rgba[index + 2] = b;
                rgba[index + 3] = 255;
            }
        }
    }
    Icon::from_rgba(rgba, size, size).expect("generated RGBA icon is valid")
}

fn notify_info(message: &str) {
    if let Err(error) = notify_rust::Notification::new()
        .summary("HeadMorph")
        .body(message)
        .appname("headmorph")
        .show()
    {
        eprintln!("warning: failed to show notification: {error}");
    }
}

fn notify_error(message: &str) {
    eprintln!("error: {message}");
    if let Err(error) = notify_rust::Notification::new()
        .summary("HeadMorph")
        .body(message)
        .appname("headmorph")
        .show()
    {
        eprintln!("warning: failed to show notification: {error}");
    }
}
