//! Stage 2 (CWXB-219), inside the on-air process: Program's own compositor and map renderers,
//! driven by the state the studio mirrors over the link. Frames from here feed the stream, the
//! recording and the Program window directly, so a studio that freezes or crashes doesn't stop
//! Program: the clock, wind, crawl, graphics animation and any transition keep running on the
//! last state the studio sent.

use std::{
    collections::HashMap,
    sync::{mpsc, Arc, Mutex, OnceLock},
};

use anyhow::Result;

use super::program_wire::{DataManifest, DataReader, ProgramWire};
use crate::{
    config::{GeoView, Settings},
    data::WxSnapshot,
    map::{engine::MapEngine, style::build_style},
    program::{Compositor, ProgramState, RecordFrame},
};

pub struct ProgramRun {
    pub compositor: Compositor,
    engine: MapEngine,
    panels: Vec<MapEngine>,
    panel_styles: Vec<String>,
    last_style: String,
    last_view: Option<GeoView>,
    settings: Arc<Settings>,
    data: Arc<WxSnapshot>,
    reader: DataReader,
    clips: HashMap<String, Arc<crate::clip::Clip>>,
    wire: Option<ProgramWire>,
}

fn slot() -> &'static Mutex<Option<ProgramRun>> {
    static S: OnceLock<Mutex<Option<ProgramRun>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

/// The on-air compositor, once Program runs here (for the Program window).
pub fn compositor() -> Option<Compositor> {
    slot().lock().ok()?.as_ref().map(|r| r.compositor.clone())
}

/// Program frames are being made here.
pub fn ready() -> bool {
    slot().lock().ok().and_then(|s| s.as_ref().map(|r| r.compositor.program_frame().is_some())).unwrap_or(false)
}

/// The output size from the studio's settings (Program window S key).
pub fn output_dims() -> (u32, u32) {
    slot().lock().ok().and_then(|s| s.as_ref().map(|r| r.settings.output_dims())).unwrap_or_else(|| Settings::load().output_dims())
}

pub fn fps() -> f32 {
    slot().lock().ok().and_then(|s| s.as_ref().map(|r| r.compositor.stats().fps)).unwrap_or(0.0)
}

fn apply_globals(settings: &Settings) {
    crate::gfx::theme::set_active(&settings.graphics_theme, settings.theme_fonts, &settings.graphics_look);
    crate::net::set_api_base(&settings.api_base);
    crate::map::winter_radar::set_enabled(settings.snow_radar_repaint);
    crate::camera::ensure(settings.webcam_on, &settings.webcam_device);
}

/// Starts Program here on the first state from the studio. `feed` receives every Program frame
/// (stream + recording).
fn start(feed: mpsc::SyncSender<RecordFrame>) -> ProgramRun {
    let settings = Arc::new(Settings::load());
    apply_globals(&settings);
    // The studio loads county/state outlines and the town list at start-up (app::init), but this
    // is a separate process: without these, the stream had no county lines or storm-ETA towns
    // while the studio's own view did. Both read the cached files, so this is quick after the
    // first run.
    let _ = crate::net::spawn(async {
        if let Err(e) = crate::map::boundaries::ensure_loaded().await {
            log::warn!("on-air process: county outlines unavailable: {e}");
        }
    });
    let _ = crate::net::spawn(async {
        if let Err(e) = crate::places::ensure_loaded().await {
            log::warn!("on-air process: national place list unavailable: {e}");
        }
    });
    let scene = crate::map::scene::MapScene::from_settings(&settings);
    let style = build_style(&scene, None, None, &settings.api_base, 0);
    let engine = MapEngine::start(style.clone(), scene.view);
    let compositor = Compositor::start(engine.clone(), ProgramState::new(settings.clone(), scene));
    compositor.set_streamer(Some(feed));
    log::info!("on-air process: Program runs here now");
    ProgramRun {
        compositor,
        engine,
        panels: Vec::new(),
        panel_styles: Vec::new(),
        last_style: style.to_string(),
        last_view: None,
        settings,
        data: Arc::new(WxSnapshot::default()),
        reader: DataReader::new(super::run_dir()),
        clips: HashMap::new(),
        wire: None,
    }
}

impl ProgramRun {
    /// Rebuilds the map renderers' styles and pushes the whole state into the compositor.
    fn sync(&mut self) {
        let Some(wire) = self.wire.as_ref() else { return };
        let scene = &wire.live_map;
        let style = build_style(scene, self.data.radar.as_ref(), wire.radar_time, &self.settings.api_base, wire.refresh_key);
        let key = style.to_string();
        if key != self.last_style {
            self.engine.set_style(style);
            self.last_style = key;
        }
        if self.last_view != Some(scene.view) {
            self.engine.set_camera(scene.view);
            for e in &self.panels {
                e.set_camera(scene.view);
            }
            self.last_view = Some(scene.view);
        }
        let ctx = crate::app::PanelCtx { data: &self.data, api_base: &self.settings.api_base, refresh: wire.refresh_key, time: wire.radar_time, earliest: wire.radar_earliest };
        crate::app::sync_panel_set(&ctx, scene, &mut self.panels, &mut self.panel_styles);
        let (settings, data, engine, panels) = (self.settings.clone(), self.data.clone(), self.engine.clone(), self.panels.clone());
        let clips = &mut self.clips;
        self.compositor.update(|p| {
            wire.apply(p, clips);
            p.settings = settings;
            p.data = data;
            p.primary_engine = Some(engine);
            p.panel_engines = panels;
        });
    }
}

/// Handles a Program message from the studio. `feed` is used when Program starts here.
pub fn on_program(wire: ProgramWire, feed: impl FnOnce() -> mpsc::SyncSender<RecordFrame>) {
    let Ok(mut s) = slot().lock() else { return };
    let fresh = s.is_none();
    let run = s.get_or_insert_with(|| start(feed()));
    if fresh {
        // Weather data that arrived before the first Program state.
        if let Some(m) = pending().lock().ok().and_then(|mut p| p.take()) {
            match run.reader.load(&m) {
                Ok(snap) => run.data = Arc::new(snap),
                Err(e) => log::warn!("on-air process: weather data: {e:#}"),
            }
        }
    }
    run.wire = Some(wire);
    run.sync();
}

fn pending() -> &'static Mutex<Option<DataManifest>> {
    static P: OnceLock<Mutex<Option<DataManifest>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(None))
}

pub fn on_settings(json: &str) -> Result<()> {
    let settings: Settings = serde_json::from_str(json)?;
    apply_globals(&settings);
    let Ok(mut s) = slot().lock() else { return Ok(()) };
    if let Some(run) = s.as_mut() {
        run.settings = Arc::new(settings);
        run.sync();
    } else {
        // Remembered for when Program starts (it loads the settings file, which matches).
        drop(s);
    }
    Ok(())
}

pub fn on_data(manifest: &DataManifest) -> Result<()> {
    let Ok(mut s) = slot().lock() else { return Ok(()) };
    let Some(run) = s.as_mut() else {
        if let Ok(mut p) = pending().lock() {
            *p = Some(manifest.clone());
        }
        return Ok(());
    };
    let snap = run.reader.load(manifest)?;
    run.data = Arc::new(snap);
    run.sync();
    Ok(())
}

