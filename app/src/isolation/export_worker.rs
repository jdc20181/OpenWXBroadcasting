//! Process isolation stage 4 (CWXB-219): video renders run in a low-priority export process
//! ("openwx-broadcaster --role=export"), so a long MP4/WebM render can't slow Program or the
//! studio and a crash in an encoder can't take them down. The studio hands over the graphic, the
//! settings and the weather data; the process renders, encodes, adds the soundtrack and exits.
//! Over-budget renders are ended; after a failed process the studio renders it itself.

use std::{path::PathBuf, sync::Arc, time::Duration};

use anyhow::{anyhow, Context as _, Result};
use serde::{Deserialize, Serialize};

use crate::{config::Settings, data::WxSnapshot, gfx::model::GraphicDoc};

/// Renders longer than this are ended (a 60 s 4K graphic takes a few minutes).
const TIME_BUDGET: Duration = Duration::from_secs(45 * 60);
const MEMORY_BUDGET_MB: u32 = 8 * 1024;

#[derive(Clone, Serialize, Deserialize)]
pub struct VideoJob {
    pub doc: GraphicDoc,
    pub settings: Settings,
    /// Weather data for the graphic's bindings (MessagePack file written by the studio).
    pub data_file: PathBuf,
    pub seconds: f32,
    pub webm: bool,
    pub path: PathBuf,
    pub audio: Option<PathBuf>,
}

/// Renders a graphic to MP4 (over black) or WebM (with transparency) and adds its soundtrack.
/// Returns the file and a note about the music.
pub fn render_video(doc: &GraphicDoc, settings: &Settings, data: &Arc<WxSnapshot>, seconds: f32, webm: bool, path: PathBuf, audio: Option<PathBuf>) -> Result<(PathBuf, String)> {
    use crate::program::render_graphic;
    // A graphic with states exports its first state, not every state on top of each other.
    let viewed = doc.default_view();
    let doc = viewed.as_ref().unwrap_or(doc);
    let render = |t: f32| {
        let (w, h) = (doc.width, doc.height);
        if webm {
            render_graphic(doc, settings, data, t, w, h, None)
        } else {
            // MP4 has no transparency: overlays go over black.
            let mut bg = tiny_skia::Pixmap::new(w.max(1), h.max(1)).expect("pixmap");
            bg.fill(tiny_skia::Color::BLACK);
            render_graphic(doc, settings, data, t, w, h, Some(&bg))
        }
    };
    let result = if webm {
        crate::record::export_animation_webm(render, seconds, 30, path)
    } else {
        crate::record::export_animation_mp4(render, seconds, 30, path)
    };
    result.map(|path| {
        let note = audio.map(|a| match crate::record::mux_audio(&path, &a, seconds) {
            Ok(()) => " with its music".to_string(),
            Err(e) => {
                log::warn!("video export music: {e}");
                format!(" without music: {e}")
            }
        });
        (path, note.unwrap_or_default())
    })
}

pub fn is_export_role() -> bool {
    std::env::args().any(|a| a == "--role=export")
}

/// Entry point for `--role=export`.
pub fn run_process() -> Result<()> {
    let job: VideoJob = super::data_worker::read_job()?;
    let data: WxSnapshot = rmp_serde::from_slice(&std::fs::read(&job.data_file).context("read the weather data")?).context("decode the weather data")?;
    log::info!("export process {}: {} ({:.0} s)", std::process::id(), job.doc.name, job.seconds);
    crate::gfx::set_text_scale(job.settings.onair_text_scale);
    let result = render_video(&job.doc, &job.settings, &Arc::new(data), job.seconds, job.webm, job.path, job.audio).map_err(|e| format!("{e:#}"));
    super::data_worker::write_out(&result)
}

/// Graphics Studio video export: in the export process when isolation is on, otherwise (or if
/// that process fails) here. Blocking; call off the UI thread.
/// Video exports running now (CWXB-246: closing asks before dropping one).
static RUNNING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn running() -> usize {
    RUNNING.load(std::sync::atomic::Ordering::SeqCst)
}

struct Counted;

impl Counted {
    fn new() -> Self {
        RUNNING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Counted
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

pub fn export_video(isolate: bool, doc: GraphicDoc, settings: Settings, data: Arc<WxSnapshot>, seconds: f32, webm: bool, path: PathBuf, audio: Option<PathBuf>) -> Result<(PathBuf, String)> {
    let _counted = Counted::new();
    if isolate {
        match export_in_process(&doc, &settings, &data, seconds, webm, &path, &audio) {
            Ok(Ok(done)) => return Ok(done),
            // The render itself failed: the studio would fail the same way.
            Ok(Err(e)) => return Err(anyhow!(e)),
            Err(e) => log::warn!("video export: export process unavailable ({e:#}); rendering in the studio"),
        }
    }
    // In the studio (isolation off, or the export process couldn't start): guarded (CWXB-244).
    super::guard::draw_result("the video", move || render_video(&doc, &settings, &data, seconds, webm, path, audio))
}

fn export_in_process(doc: &GraphicDoc, settings: &Settings, data: &Arc<WxSnapshot>, seconds: f32, webm: bool, path: &PathBuf, audio: &Option<PathBuf>) -> Result<std::result::Result<(PathBuf, String), String>> {
    let dir = super::run_dir().join("export-jobs");
    std::fs::create_dir_all(&dir)?;
    let data_file = dir.join(format!("data-{}.mpk", uuid::Uuid::new_v4().simple()));
    std::fs::write(&data_file, rmp_serde::to_vec_named(data.as_ref())?)?;
    let job = VideoJob { doc: doc.clone(), settings: settings.clone(), data_file: data_file.clone(), seconds, webm, path: path.clone(), audio: audio.clone() };
    let exe = std::env::current_exe().context("find the app")?;
    let out = super::data_worker::run_role(&exe, "export", &serde_json::to_vec(&job)?, &format!("video {}", doc.name), &dir, TIME_BUDGET, MEMORY_BUDGET_MB);
    let _ = std::fs::remove_file(&data_file);
    let bytes = out?;
    Ok(rmp_serde::from_slice(&bytes).context("decode the export result")?)
}
