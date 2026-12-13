//! Process isolation stage 5 (CWXB-219): each map renderer (MapLibre: the main map, comparison
//! panels, the staged preview) runs in its own map process ("openwx-broadcaster --role=map").
//! A renderer crash, a GPU driver fault or a memory leak ends only that process; its supervisor
//! starts a new one with the same style and camera, and the studio keeps the last picture until
//! frames return. The `MapEngine` the rest of the app uses is unchanged: commands go to the
//! process on its stdin (JSON lines), pictures come back through a shared-memory frame file, and a
//! status line per frame (camera, fps, errors) comes back on its stdout.

use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use anyhow::{anyhow, Context as _, Result};
use serde::{Deserialize, Serialize};

use crate::config::GeoView;
use crate::map::engine::{EngineStatus, MapCommand, MapEngine, MapFrame};

/// A map process using more than this is restarted.
pub const MEMORY_BUDGET_MB: u32 = 3 * 1024;
/// No status line for this long: the process is stuck and is restarted.
const SILENT_AFTER: Duration = Duration::from_secs(20);

#[derive(Serialize, Deserialize)]
struct Line {
    seq: u64,
    view: Option<GeoView>,
    width: u32,
    height: u32,
    serial: u64,
    fps: f32,
    ready: bool,
    error: Option<String>,
    memory_mb: u32,
}

pub fn is_map_role() -> bool {
    std::env::args().any(|a| a == "--role=map")
}

// --------------------------------------------------------------- map process ---

/// Entry point for `--role=map --frames <file> --width W --height H`. The first two stdin lines
/// are the style and the camera; the process ends when stdin closes.
pub fn run_process() -> Result<()> {
    let frames = PathBuf::from(super::data_worker::arg_after("--frames").context("--frames missing")?);
    let width: u32 = super::data_worker::arg_after("--width").context("--width")?.parse()?;
    let height: u32 = super::data_worker::arg_after("--height").context("--height")?.parse()?;
    if let Some(base) = super::data_worker::arg_after("--api-base") {
        crate::net::set_api_base(&base);
    }
    if super::data_worker::arg_after("--snow-radar").as_deref() == Some("1") {
        crate::map::winter_radar::set_enabled(true);
    }
    let mut ring = super::shm::FrameRing::open(&frames)?;
    // Read the first two lines without holding the stdin lock afterwards (the command thread
    // takes it next; stdin's buffer is shared, so nothing read ahead is lost).
    let read_cmd = || -> Result<MapCommand> {
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line)? == 0 {
            return Err(anyhow!("stdin closed"));
        }
        Ok(serde_json::from_str(line.trim_end())?)
    };
    let MapCommand::Style(style) = read_cmd()? else { return Err(anyhow!("first command must be the style")) };
    let MapCommand::Camera(view) = read_cmd()? else { return Err(anyhow!("second command must be the camera")) };
    maplibre::raster::set_tile_filter(crate::map::winter_radar::filter);
    let (tx, rx) = mpsc::channel::<MapCommand>();
    // Commands from the studio; stdin closing ends the renderer (its channel disconnects).
    std::thread::Builder::new().name("map-commands".into()).spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            match serde_json::from_str::<MapCommand>(&line) {
                Ok(cmd) => {
                    if tx.send(cmd).is_err() {
                        break;
                    }
                }
                Err(e) => log::warn!("map process: bad command: {e}"),
            }
        }
        // The studio is gone: end the process.
        std::process::exit(0);
    })?;
    let slot = Arc::new(Mutex::new(None::<MapFrame>));
    let status = Arc::new(Mutex::new(EngineStatus::default()));
    {
        let (slot, status) = (slot.clone(), status.clone());
        std::thread::Builder::new().name("maplibre-engine".into()).spawn(move || {
            crate::map::engine::run(style, view, width, height, rx, slot, status);
            std::process::exit(0);
        })?;
    }
    let mut out = std::io::stdout().lock();
    let mut last_serial = 0u64;
    let mut last_line = Instant::now() - Duration::from_secs(5);
    loop {
        std::thread::sleep(Duration::from_millis(10));
        let frame = slot.lock().ok().and_then(|s| s.clone());
        let fresh = frame.as_ref().filter(|f| f.serial != last_serial);
        if fresh.is_none() && last_line.elapsed() < Duration::from_secs(1) {
            continue;
        }
        if let Some(f) = fresh {
            ring.write(f.width, f.height, &f.rgba)?;
            last_serial = f.serial;
        }
        let st = status.lock().map(|s| s.clone()).unwrap_or_default();
        let line = Line {
            seq: if fresh.is_some() { ring.seq() } else { 0 },
            view: frame.as_ref().map(|f| f.view),
            width: frame.as_ref().map_or(0, |f| f.width),
            height: frame.as_ref().map_or(0, |f| f.height),
            serial: last_serial,
            fps: st.fps,
            ready: st.ready,
            error: st.error,
            memory_mb: super::memory_mb(),
        };
        writeln!(out, "{}", serde_json::to_string(&line)?)?;
        out.flush()?;
        last_line = Instant::now();
    }
}

// ------------------------------------------------------------- studio side ---

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct Proc {
    child: Child,
    stdin: ChildStdin,
    last_heard: Arc<Mutex<Instant>>,
    memory_mb: Arc<std::sync::atomic::AtomicU32>,
}

fn spawn(frames: &PathBuf, width: u32, height: u32, style: &serde_json::Value, view: GeoView, slot: &Arc<Mutex<Option<MapFrame>>>, status: &Arc<Mutex<EngineStatus>>) -> Result<Proc> {
    let exe = std::env::current_exe().context("find the app")?;
    let mut cmd = Command::new(exe);
    cmd.args(["--role=map", "--frames"]).arg(frames).args(["--width", &width.to_string(), "--height", &height.to_string()]);
    cmd.args(["--api-base", &crate::net::current_api_base()]);
    if crate::map::winter_radar::enabled() {
        cmd.args(["--snow-radar", "1"]);
    }
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().context("start the map process")?;
    let mut stdin = child.stdin.take().context("map process stdin")?;
    let stdout = child.stdout.take().context("map process stdout")?;
    writeln!(stdin, "{}", serde_json::to_string(&MapCommand::Style(style.clone()))?)?;
    writeln!(stdin, "{}", serde_json::to_string(&MapCommand::Camera(view))?)?;
    stdin.flush()?;
    let last_heard = Arc::new(Mutex::new(Instant::now()));
    let memory_mb = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let (slot, status, heard, mem, frames) = (slot.clone(), status.clone(), last_heard.clone(), memory_mb.clone(), frames.clone());
    std::thread::Builder::new().name("map-frames".into()).spawn(move || {
        let Ok(ring) = super::shm::FrameRing::open(&frames) else { return };
        let mut last_seq = 0u64;
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let Ok(l) = serde_json::from_str::<Line>(&line) else { continue };
            if let Ok(mut h) = heard.lock() {
                *h = Instant::now();
            }
            mem.store(l.memory_mb, Ordering::Relaxed);
            crate::map::engine::set_status(&status, |s| {
                s.ready = l.ready;
                s.error = l.error.clone();
                s.fps = l.fps;
            });
            if l.seq == 0 || l.seq <= last_seq {
                continue;
            }
            // The picture written just before this line (a newer one may already be there; it
            // is paired with its own line next).
            if let Some((seq, w, h, rgba)) = ring.read_newer(last_seq) {
                last_seq = seq;
                if seq == l.seq && w == l.width && h == l.height {
                    if let (Some(view), Ok(mut s)) = (l.view, slot.lock()) {
                        *s = Some(MapFrame { width: w, height: h, rgba: Arc::new(rgba), view, serial: l.serial });
                    }
                }
            }
        }
    })?;
    Ok(Proc { child, stdin, last_heard, memory_mb })
}

fn end(mut p: Proc) {
    drop(p.stdin);
    let _ = p.child.kill();
    let _ = p.child.wait();
}

/// Starts a map renderer in its own process and returns the engine that talks to it.
pub fn start(style: serde_json::Value, view: GeoView, width: u32, height: u32) -> Result<MapEngine> {
    let frames = super::run_dir().join(format!("map-{}-{}.bin", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
    let slot = Arc::new(Mutex::new(None::<MapFrame>));
    let status = Arc::new(Mutex::new(EngineStatus::default()));
    let first = spawn(&frames, width, height, &style, view, &slot, &status)?;
    let (tx, rx) = mpsc::channel::<MapCommand>();
    let (s2, st2) = (slot.clone(), status.clone());
    std::thread::Builder::new().name("map-supervisor".into()).spawn(move || {
        let (slot, status) = (s2, st2);
        let mut proc = Some(first);
        let mut style = style;
        let mut view = view;
        let mut paused = false;
        let mut restarts = 0u32;
        let mut next_try = Instant::now();
        let mut last_check = Instant::now();
        loop {
            let msg = rx.recv_timeout(Duration::from_millis(500));
            match &msg {
                Err(RecvTimeoutError::Disconnected) => break,
                Ok(MapCommand::Style(s)) => style = s.clone(),
                Ok(MapCommand::Camera(v)) => view = *v,
                Ok(MapCommand::Pause(p)) => paused = *p,
                Ok(MapCommand::Reload) | Err(RecvTimeoutError::Timeout) => {}
            }
            if let (Ok(cmd), Some(p)) = (&msg, proc.as_mut()) {
                let line = serde_json::to_string(cmd).unwrap_or_default();
                if writeln!(p.stdin, "{line}").and_then(|_| p.stdin.flush()).is_err() {
                    log::warn!("map process {}: lost; restarting", p.child.id());
                    if let Some(p) = proc.take() {
                        end(p);
                    }
                }
            }
            if last_check.elapsed() >= Duration::from_secs(2) {
                last_check = Instant::now();
                let problem = proc.as_mut().and_then(|p| {
                    if let Ok(Some(code)) = p.child.try_wait() {
                        return Some(format!("stopped ({code})"));
                    }
                    let mb = p.memory_mb.load(Ordering::Relaxed);
                    if mb > MEMORY_BUDGET_MB {
                        return Some(format!("over its memory budget ({mb} MB > {MEMORY_BUDGET_MB} MB)"));
                    }
                    let quiet = p.last_heard.lock().map(|t| t.elapsed()).unwrap_or_default();
                    (quiet > SILENT_AFTER).then(|| format!("silent for {} s", quiet.as_secs()))
                });
                if let Some(why) = problem {
                    if let Some(p) = proc.take() {
                        log::warn!("map process {} {why}; restarting it", p.child.id());
                        end(p);
                    }
                }
            }
            if proc.is_none() && Instant::now() >= next_try {
                restarts += 1;
                crate::map::engine::set_status(&status, |s| s.error = Some(format!("map renderer restarting ({restarts})")));
                match spawn(&frames, width, height, &style, view, &slot, &status) {
                    Ok(mut p) => {
                        if paused {
                            let _ = writeln!(p.stdin, "{}", serde_json::to_string(&MapCommand::Pause(true)).unwrap_or_default());
                        }
                        log::info!("map process restarted ({restarts} so far)");
                        proc = Some(p);
                        next_try = Instant::now();
                    }
                    Err(e) => {
                        log::warn!("map process: {e:#}");
                        next_try = Instant::now() + Duration::from_secs((2u64 << restarts.min(4)).min(30));
                    }
                }
            }
        }
        // Every copy of the engine is gone: end the process and its frame file.
        if let Some(p) = proc.take() {
            end(p);
        }
        let _ = std::fs::remove_file(&frames);
    })?;
    Ok(MapEngine::from_parts(tx, slot, status, (width, height)))
}

/// Leftover frame files from map processes of studios that are no longer running.
pub fn clean_stale() {
    let Ok(dir) = std::fs::read_dir(super::run_dir()) else { return };
    let me = format!("map-{}-", std::process::id());
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with("map-") && name.ends_with(".bin") && !name.starts_with(&me) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}
