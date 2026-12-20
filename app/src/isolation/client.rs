//! The studio side of process isolation (CWXB-219): finds or starts the on-air process, feeds it
//! Program frames through shared memory, sends it commands, and supervises it. It pings every 2 s;
//! if the process stops answering it is ended and started again, and a stream that was running is
//! started again on it. If the studio itself restarts, it reconnects to a process that is still
//! streaming and carries on (`adopt`).

use std::{
    io::BufReader,
    net::TcpStream,
    path::PathBuf,
    sync::{
        mpsc::{self, Receiver, Sender},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

use anyhow::{anyhow, Context as _, Result};

use super::ipc::{self, DestSpec, StreamState, ToChild, ToMain, IPC_VERSION};
use crate::golive::{LiveStatus, LiveStream};
use crate::program::{Compositor, RecordFrame};
use crate::stream_dest::{DestState, DestStatus};
use crate::stream_out::StreamInfo;

/// How long the on-air process keeps a stream up on the last picture without the studio.
const HOLD_SECS: u64 = 15 * 60;
const PING_EVERY: Duration = Duration::from_secs(2);
const HUNG_AFTER: Duration = Duration::from_secs(8);

struct Link {
    writer: TcpStream,
    pid: u32,
    last_heard: Instant,
}

#[derive(Default)]
struct State {
    link: Option<Link>,
    stream: Option<StreamState>,
    stream_failed: Option<String>,
    recording: Option<String>,
    rec_done: Option<Sender<Result<PathBuf>>>,
    /// What should be running, so a restarted process gets it back.
    want_stream: Option<ToChild>,
    restarts: u32,
    last_error: Option<String>,
    next_try: Option<Instant>,
    /// Music controls last sent (sent again when they change or the link is new).
    music_sent: Option<ToChildMusic>,
    last_ping: Option<Instant>,
    feeding: bool,
    /// Stage 2: bumped on every new link, so the mirror sends everything again.
    generation: u64,
    /// The on-air process draws Program itself.
    program_ready: bool,
    program_fps: f32,
    memory_mb: u32,
    /// The Program window (in the on-air process) should be open.
    want_output: Option<bool>,
    output_open: bool,
    /// Keys, clicks and "closed" from the Program window, for the app tick.
    events: Vec<OutputEvent>,
}

/// Something the operator did in the Program window of the on-air process.
#[derive(Clone, Debug, PartialEq)]
pub enum OutputEvent {
    Key(String),
    Click(f32, f32),
    Closed,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(State::default()))
}

/// Restarts so far and the last problem (for the Live tab / Readiness).
pub fn health() -> (bool, u32, Option<String>) {
    // UI callers never wait on the lock (a mirror thread may hold it while writing).
    static LAST: Mutex<(bool, u32, Option<String>)> = Mutex::new((false, 0, None));
    match state().try_lock() {
        Ok(s) => {
            let h = (s.link.is_some(), s.restarts, s.last_error.clone());
            if let Ok(mut l) = LAST.lock() {
                *l = h.clone();
            }
            h
        }
        Err(_) => LAST.lock().map(|l| l.clone()).unwrap_or((false, 0, None)),
    }
}

fn send(msg: &ToChild) -> Result<()> {
    let mut s = state().lock().map_err(|_| anyhow!("link lock"))?;
    let link = s.link.as_mut().ok_or_else(|| anyhow!("the on-air process isn't connected"))?;
    let r = ipc::send(&mut link.writer, msg);
    if r.is_err() {
        s.link = None;
    }
    r
}

/// The studio is closing normally (CWXB-246). A normal close is not a crash: the on-air process
/// is told to stop (it ends any stream and saves any recording, then exits), and nothing restarts
/// it. If the studio crashes instead, this never runs and the on-air process holds as before.
pub fn shutdown() {
    if let Ok(mut s) = state().lock() {
        s.want_stream = None;
        s.want_output = None;
        s.recording = None;
        s.next_try = Some(Instant::now() + Duration::from_secs(3600));
    }
    let pid = state().lock().ok().and_then(|s| s.link.as_ref().map(|l| l.pid));
    if send(&ToChild::Shutdown).is_ok() {
        log::info!("closing: told the on-air process to stop");
        return;
    }
    // Our link broke while sending: end the process we were linked to. A process we never linked
    // to (say, one still holding a stream after an earlier crash) is left alone; it ends itself.
    if let Some(pid) = pid.filter(|p| *p != std::process::id()) {
        log::info!("closing: ending the on-air process {pid}");
        kill(pid);
    }
}

/// End a helper process this studio started (by its process id).
pub fn end_process(pid: u32) {
    kill(pid);
}

/// Connects to the running on-air process, or starts one and connects.
fn connect_or_spawn() -> Result<()> {
    if state().lock().map(|s| s.link.is_some()).unwrap_or(false) {
        return Ok(());
    }
    if let Some(rv) = super::read_rendezvous() {
        if connect(&rv).is_ok() {
            return Ok(());
        }
    }
    let _ = std::fs::remove_file(super::rendezvous_path());
    let exe = std::env::current_exe().context("find the app")?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--role=output");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window, and not ended with the studio's console group.
        cmd.creation_flags(0x0800_0000 | 0x0000_0200);
    }
    let child = cmd.spawn().context("start the on-air process")?;
    let pid = child.id();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Some(rv) = super::read_rendezvous().filter(|r| r.pid == pid) {
            return connect(&rv);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(anyhow!("the on-air process didn't start"))
}

fn connect(rv: &super::Rendezvous) -> Result<()> {
    if rv.version != IPC_VERSION {
        return Err(anyhow!("the running on-air process is another version"));
    }
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], rv.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_nodelay(true)?;
    // A write that can't finish in 2 s drops the link (the supervisor then reconnects to the same
    // process) instead of holding the shared lock and freezing the studio.
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    ipc::send(&mut stream, &ToChild::Hello { version: IPC_VERSION, token: rv.token.clone() })?;
    let mut reader = BufReader::new(stream.try_clone()?);
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    match ipc::recv::<ToMain>(&mut reader)? {
        Some(ToMain::Welcome { version, pid }) if version == IPC_VERSION => {
            stream.set_read_timeout(None)?;
            let gen = if let Ok(mut s) = state().lock() {
                s.link = Some(Link { writer: stream, pid, last_heard: Instant::now() });
                s.music_sent = None;
                s.generation += 1;
                s.program_ready = false;
                s.generation
            } else {
                0
            };
            std::thread::Builder::new().name("onair-link".into()).spawn(move || read_loop(reader, gen))?;
            log::info!("connected to the on-air process {pid}");
            Ok(())
        }
        _ => Err(anyhow!("the on-air process didn't answer")),
    }
}

fn read_loop(mut reader: BufReader<TcpStream>, gen: u64) {
    loop {
        let msg = match ipc::recv::<ToMain>(&mut reader) {
            Ok(Some(m)) => m,
            Ok(None) | Err(_) => break,
        };
        let Ok(mut s) = state().lock() else { break };
        // A reader for an older link (replaced by a reconnect) just finishes.
        if s.generation != gen {
            break;
        }
        if let Some(l) = s.link.as_mut() {
            l.last_heard = Instant::now();
        }
        match msg {
            ToMain::Status { stream, recording, music_now, program_ready, output_open, program_fps, memory_mb } => {
                s.stream = stream;
                s.recording = recording;
                s.program_ready = program_ready;
                s.output_open = output_open;
                s.program_fps = program_fps;
                s.memory_mb = memory_mb;
                if s.stream.is_some() {
                    crate::stream_music::update(|m| m.now_playing = music_now.clone());
                }
            }
            ToMain::StreamFailed { error } => {
                s.stream_failed = Some(error);
                s.want_stream = None;
            }
            ToMain::RecordingDone { path, error } => {
                if let Some(tx) = s.rec_done.take() {
                    let _ = tx.send(match (path, error) {
                        (_, Some(e)) => Err(anyhow!(e)),
                        (Some(p), None) => Ok(PathBuf::from(p)),
                        (None, None) => Err(anyhow!("no recording was saved")),
                    });
                }
            }
            ToMain::OutputKey { action } => s.events.push(OutputEvent::Key(action)),
            ToMain::OutputClick { x, y } => s.events.push(OutputEvent::Click(x, y)),
            ToMain::OutputClosed => {
                s.want_output = None;
                s.output_open = false;
                s.events.push(OutputEvent::Closed);
            }
            ToMain::Pong | ToMain::Welcome { .. } => {}
        }
    }
    if let Ok(mut s) = state().lock() {
        if s.generation != gen {
            return;
        }
        s.link = None;
        s.program_ready = false;
    }
    log::warn!("lost the connection to the on-air process");
}

/// Program frames to shared memory (one writer thread while anything runs remotely).
fn ensure_feed(compositor: &Compositor) -> Result<()> {
    let mut s = state().lock().map_err(|_| anyhow!("link lock"))?;
    if s.feeding {
        return Ok(());
    }
    let mut ring = super::shm::FrameRing::open(&super::frames_path())?;
    let (tx, rx) = mpsc::sync_channel::<RecordFrame>(2);
    std::thread::Builder::new().name("onair-feed".into()).spawn(move || {
        for f in rx {
            if let Err(e) = ring.write(f.width, f.height, &f.rgba) {
                log::warn!("on-air frames: {e}");
            }
        }
        if let Ok(mut s) = state().lock() {
            s.feeding = false;
        }
    })?;
    compositor.set_streamer(Some(tx));
    s.feeding = true;
    Ok(())
}

fn maybe_stop_feed(compositor: &Compositor) {
    // Stage 2: when the on-air process draws Program itself, the studio's frames aren't needed.
    let idle = state().lock().map(|s| s.program_ready || (s.want_stream.is_none() && s.rec_done.is_none() && s.recording.is_none())).unwrap_or(true);
    if idle {
        compositor.set_streamer(None);
    }
}

// ------------------------------------------------------------------ Go Live ---

enum Inner {
    Local(LiveStream),
    Remote,
}

/// Go Live, running in the on-air process (normally) or in the studio (fallback).
pub struct GoLive {
    pub started: Instant,
    pub info: StreamInfo,
    pub encoder: String,
    inner: Inner,
}

impl GoLive {
    pub fn start(compositor: &Compositor, settings: &crate::config::Settings) -> Result<Self> {
        if settings.process_isolation {
            match start_remote(compositor, settings) {
                Ok(g) => return Ok(g),
                Err(e) if e.to_string().starts_with("go live: ") => return Err(anyhow!(e.to_string().trim_start_matches("go live: ").to_string())),
                Err(e) => {
                    log::warn!("on-air process unavailable ({e}); streaming from the studio");
                    if let Ok(mut s) = state().lock() {
                        s.last_error = Some(e.to_string());
                    }
                }
            }
        }
        let s = LiveStream::start(compositor, settings)?;
        Ok(Self { started: s.started, info: s.info, encoder: s.encoder.to_string(), inner: Inner::Local(s) })
    }

    pub fn is_remote(&self) -> bool {
        matches!(self.inner, Inner::Remote)
    }

    pub fn stop(self, compositor: &Compositor) {
        match self.inner {
            Inner::Local(s) => s.stop(compositor),
            Inner::Remote => {
                if let Ok(mut s) = state().lock() {
                    s.want_stream = None;
                    s.stream = None;
                }
                let _ = send(&ToChild::StopStream);
                maybe_stop_feed(compositor);
            }
        }
    }

    pub fn destinations(&self) -> Vec<DestStatus> {
        match &self.inner {
            Inner::Local(s) => s.destinations(),
            Inner::Remote => state().lock().ok().and_then(|s| s.stream.clone()).map(|st| st.dests.iter().map(|d| d.to_status()).collect()).unwrap_or_default(),
        }
    }

    pub fn youtube_live(&self) -> bool {
        self.destinations().iter().any(|d| d.platform == "youtube" && d.state == DestState::Live)
    }

    pub fn status(&self) -> LiveStatus {
        match &self.inner {
            Inner::Local(s) => s.status(),
            Inner::Remote => {
                let Ok(s) = state().lock() else { return LiveStatus::default() };
                if let Some(e) = &s.stream_failed {
                    return LiveStatus { live: false, error: Some(e.clone()), ended: true };
                }
                // While the process restarts, the stream counts as still on (it comes back).
                match &s.stream {
                    Some(st) => LiveStatus { live: st.live, error: st.error.clone(), ended: st.ended },
                    None => LiveStatus { live: false, error: None, ended: s.want_stream.is_none() },
                }
            }
        }
    }
}

fn dest_specs(settings: &crate::config::Settings) -> Result<Vec<DestSpec>> {
    let mut out = Vec::new();
    let mut missing = Vec::new();
    for d in settings.stream_destinations.iter().filter(|d| d.enabled) {
        match crate::stream_dest::load_key(d) {
            Some(key) if !d.server.trim().is_empty() => out.push(DestSpec { dest: d.clone(), key }),
            Some(_) => missing.push(format!("{} has no server address", d.name)),
            None => missing.push(format!("{} has no stream key", d.name)),
        }
    }
    if out.is_empty() {
        return Err(anyhow!("go live: {}", if missing.is_empty() { "add a destination in the Live tab first (YouTube, Facebook, Twitch, …)".to_string() } else { missing.join("; ") }));
    }
    Ok(out)
}

fn start_remote(compositor: &Compositor, settings: &crate::config::Settings) -> Result<GoLive> {
    let dests = dest_specs(settings)?;
    connect_or_spawn()?;
    ensure_feed(compositor)?;
    let (width, height) = settings.output_dims();
    let fps = crate::program::output_fps_whole(settings.output_fps);
    let cmd = ToChild::StartStream { width, height, fps, encoder: settings.video_encoder.clone(), dests, hold_secs: HOLD_SECS };
    if let Ok(mut s) = state().lock() {
        s.stream = None;
        s.stream_failed = None;
        s.want_stream = Some(cmd.clone());
    }
    sync_music();
    send(&cmd)?;
    // The process reports the started stream within a second or two.
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        {
            let s = state().lock().map_err(|_| anyhow!("link lock"))?;
            if let Some(e) = &s.stream_failed {
                return Err(anyhow!("go live: {e}"));
            }
            if let Some(st) = &s.stream {
                let info = StreamInfo { width: st.width, height: st.height, fps: st.fps, video_kbps: st.video_kbps, ..Default::default() };
                return Ok(GoLive { started: Instant::now(), info, encoder: st.encoder.clone(), inner: Inner::Remote });
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(anyhow!("the on-air process didn't start the stream"))
}

/// At studio start-up: a still-running on-air process that is streaming is picked up again.
pub fn adopt(compositor: &Compositor) -> Option<GoLive> {
    let rv = super::read_rendezvous()?;
    connect(&rv).ok()?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(st) = state().lock().ok().and_then(|s| s.stream.clone()) {
            if st.ended {
                return None;
            }
            ensure_feed(compositor).ok()?;
            log::info!("picked up the stream still running in the on-air process");
            let info = StreamInfo { width: st.width, height: st.height, fps: st.fps, video_kbps: st.video_kbps, ..Default::default() };
            let started = Instant::now().checked_sub(Duration::from_secs(st.started_secs_ago)).unwrap_or_else(Instant::now);
            return Some(GoLive { started, info, encoder: st.encoder, inner: Inner::Remote });
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

// ---------------------------------------------------------------- recording ---

/// Starts an MP4 / GIF recording in the on-air process.
pub fn start_recording(compositor: &Compositor, path: &std::path::Path, format: crate::config::RecordFormat, fps: u32, out: &crate::record::VideoOut) -> Result<()> {
    connect_or_spawn()?;
    ensure_feed(compositor)?;
    let format = match format {
        crate::config::RecordFormat::Gif => "gif",
        crate::config::RecordFormat::Mp4 => "mp4",
    };
    send(&ToChild::StartRecording { path: path.display().to_string(), format: format.into(), fps, width: out.width, height: out.height, encoder: out.encoder.clone() })?;
    if let Ok(mut s) = state().lock() {
        s.recording = Some(path.display().to_string());
    }
    Ok(())
}

/// Stops the remote recording; the result (the saved file) arrives on the channel.
pub fn stop_recording(compositor: &Compositor) -> Receiver<Result<PathBuf>> {
    let (tx, rx) = mpsc::channel();
    if let Ok(mut s) = state().lock() {
        s.rec_done = Some(tx);
        s.recording = None;
    }
    if let Err(e) = send(&ToChild::StopRecording) {
        if let Some(tx) = state().lock().ok().and_then(|mut s| s.rec_done.take()) {
            let _ = tx.send(Err(anyhow!("the on-air process wasn't reachable to save the recording: {e}")));
        }
    }
    let c = compositor.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        maybe_stop_feed(&c);
    });
    rx
}

// ----------------------------------------------------- stage 2: Program mirror ---

/// Process information for the Live tab and the developer log: (Program drawn there, its fps,
/// its memory in MB, Program window open).
pub fn program_health() -> (bool, f32, u32, bool) {
    // Never wait on the lock from the UI; a busy lock reads as the last known values.
    static LAST: Mutex<(bool, f32, u32, bool)> = Mutex::new((false, 0.0, 0, false));
    match state().try_lock() {
        Ok(s) => {
            let h = (s.program_ready, s.program_fps, s.memory_mb, s.output_open);
            if let Ok(mut l) = LAST.lock() {
                *l = h;
            }
            h
        }
        Err(_) => LAST.lock().map(|l| *l).unwrap_or_default(),
    }
}

/// Keys, clicks and closes from the Program window since the last call (a busy lock = next tick).
pub fn take_events() -> Vec<OutputEvent> {
    state().try_lock().map(|mut s| std::mem::take(&mut s.events)).unwrap_or_default()
}

/// Opens the Program window in the on-air process (starting the process if needed).
pub fn open_output(on_top: bool) -> Result<()> {
    connect_or_spawn()?;
    if let Ok(mut s) = state().lock() {
        s.want_output = Some(on_top);
    }
    send(&ToChild::OutputWindow { open: true, on_top })
}

pub fn close_output() {
    if let Ok(mut s) = state().lock() {
        s.want_output = None;
        s.output_open = false;
    }
    let _ = send(&ToChild::OutputWindow { open: false, on_top: false });
}

fn generation() -> Option<u64> {
    state().lock().ok().and_then(|s| s.link.as_ref().map(|_| s.generation))
}

/// Starts the threads that copy Program state, settings and weather data to the on-air process
/// whenever it's connected (once per studio run).
pub fn start_mirror(compositor: Compositor) {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    // Program state and settings: checked 30 times a second, sent when they change.
    let c = compositor.clone();
    let _ = std::thread::Builder::new().name("onair-mirror".into()).spawn(move || {
        let mut sent_gen = 0u64;
        let mut last_wire: Option<super::program_wire::ProgramWire> = None;
        let mut last_settings: std::sync::Weak<crate::config::Settings> = std::sync::Weak::new();
        loop {
            std::thread::sleep(Duration::from_millis(33));
            let Some(gen) = generation() else { continue };
            let Some((wire, settings)) = c.read(|p| (super::program_wire::ProgramWire::of(p), p.settings.clone())) else { continue };
            if !settings.process_isolation {
                continue;
            }
            if gen != sent_gen {
                last_wire = None;
                last_settings = std::sync::Weak::new();
            }
            if last_wire.as_ref() != Some(&wire) {
                if send(&ToChild::Program { wire: Box::new(wire.clone()) }).is_err() {
                    continue;
                }
                last_wire = Some(wire);
            }
            if !last_settings.upgrade().is_some_and(|old| std::sync::Arc::ptr_eq(&old, &settings)) {
                if let Ok(json) = serde_json::to_string(settings.as_ref()) {
                    if send(&ToChild::Settings { json }).is_err() {
                        continue;
                    }
                }
                last_settings = std::sync::Arc::downgrade(&settings);
            }
            sent_gen = gen;
        }
    });
    // Weather data: written to files at most once a second (big grids only when they change).
    let _ = std::thread::Builder::new().name("onair-data".into()).spawn(move || {
        let mut writer = super::program_wire::DataWriter::new(super::run_dir());
        let mut sent_gen = 0u64;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let Some(gen) = generation() else { continue };
            let Some((data, on)) = compositor.read(|p| (p.data.clone(), p.settings.process_isolation)) else { continue };
            if !on {
                continue;
            }
            match writer.sync(&data) {
                Ok(Some(manifest)) => {
                    if send(&ToChild::Data { manifest }).is_ok() {
                        sent_gen = gen;
                    }
                }
                Ok(None) if gen != sent_gen => {
                    if send(&ToChild::Data { manifest: writer.manifest.clone() }).is_ok() {
                        sent_gen = gen;
                    }
                }
                Ok(None) => {}
                Err(e) => log::warn!("on-air process: writing weather data: {e:#}"),
            }
        }
    });
}

// --------------------------------------------------------------- supervisor ---

type ToChildMusic = (bool, bool, u32, String, bool, u64);

/// Sends the studio's stream music controls to the on-air process when they change.
fn sync_music() {
    let c = crate::stream_music::control();
    let now: ToChildMusic = (c.on, c.playing, (c.volume * 100.0).round() as u32, c.folder.display().to_string(), c.shuffle, c.skip);
    let changed = state().lock().map(|s| s.link.is_some() && s.music_sent.as_ref() != Some(&now)).unwrap_or(false);
    if changed && send(&ToChild::Music { on: c.on, playing: c.playing, volume: c.volume, folder: now.3.clone(), shuffle: c.shuffle, skip: c.skip }).is_ok() {
        if let Ok(mut s) = state().lock() {
            s.music_sent = Some(now);
        }
    }
}

/// Called from the app tick (about once a second): pings, and restarts a process that stopped
/// answering or went away while something should be running.
/// The on-air process may use this much memory; over it, and with nothing on air, it is restarted
/// (while streaming or recording it is only reported: ending it would end the stream).
const ONAIR_MEMORY_BUDGET_MB: u32 = 6 * 1024;

pub fn supervise(compositor: &Compositor) {
    // Runs on the UI thread. If a mirror thread holds the lock (writing to a slow on-air
    // process), skip this tick instead of freezing the studio; the next tick tries again.
    if state().try_lock().is_err() {
        return;
    }
    sync_music();
    report_and_budget();
    // Frames through shared memory only while the on-air process can't draw Program itself.
    let (feeding, ready, busy) = state().lock().map(|s| (s.feeding, s.program_ready, s.want_stream.is_some() || s.recording.is_some())).unwrap_or((false, false, false));
    if feeding && ready {
        maybe_stop_feed(compositor);
        if let Ok(mut s) = state().lock() {
            s.feeding = false;
        }
    } else if !feeding && !ready && busy && state().lock().map(|s| s.link.is_some()).unwrap_or(false) {
        let _ = ensure_feed(compositor);
    }
    let (needed, link_up, last_heard, pid) = {
        let Ok(s) = state().lock() else { return };
        (s.want_stream.is_some() || s.recording.is_some() || s.want_output.is_some(), s.link.is_some(), s.link.as_ref().map(|l| l.last_heard), s.link.as_ref().map(|l| l.pid))
    };
    if link_up {
        let due = state().lock().map(|s| s.last_ping.is_none_or(|t| t.elapsed() >= PING_EVERY)).unwrap_or(false);
        if due {
            if let Ok(mut s) = state().lock() {
                s.last_ping = Some(Instant::now());
            }
            let _ = send(&ToChild::Ping);
        }
        if last_heard.is_some_and(|t| t.elapsed() >= HUNG_AFTER) {
            log::warn!("the on-air process stopped answering; restarting it");
            if let Some(pid) = pid {
                // taskkill waits; never on the UI thread.
                std::thread::spawn(move || kill(pid));
            }
            if let Ok(mut s) = state().lock() {
                s.link = None;
                s.last_error = Some("the on-air process stopped answering and was restarted".into());
            }
        }
        return;
    }
    if !needed {
        return;
    }
    let now = Instant::now();
    if state().lock().map(|s| s.next_try.is_some_and(|t| now < t)).unwrap_or(true) {
        return;
    }
    // Starting / reconnecting the on-air process can wait seconds (process start up to 10 s,
    // connect 2 s, hello 3 s); one background attempt at a time, never on the UI thread.
    static RECONNECTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if RECONNECTING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new().name("onair-reconnect".into()).spawn(move || {
        reconnect_now(now);
        RECONNECTING.store(false, std::sync::atomic::Ordering::SeqCst);
    });
    if spawned.is_err() {
        RECONNECTING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// One reconnect attempt (background thread; see `supervise`).
fn reconnect_now(now: Instant) {
    match connect_or_spawn() {
        Ok(()) => {
            let (resend, output) = state().lock().ok().map(|mut s| {
                s.restarts += 1;
                s.next_try = None;
                (s.want_stream.clone(), s.want_output)
            }).unwrap_or((None, None));
            if let Some(on_top) = output {
                let _ = send(&ToChild::OutputWindow { open: true, on_top });
            }
            // A new process has no stream: start it again with the same destinations.
            if let Some(cmd) = resend {
                let fresh = state().lock().map(|s| s.stream.is_none()).unwrap_or(true);
                if fresh {
                    let _ = send(&cmd);
                }
            }
        }
        Err(e) => {
            if let Ok(mut s) = state().lock() {
                s.last_error = Some(e.to_string());
                s.next_try = Some(now + Duration::from_secs(5));
            }
        }
    }
}

/// Once a minute: one developer-log line per helper process; enforces the on-air budget.
fn report_and_budget() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let due = LAST.lock().map(|mut l| {
        let due = l.is_none_or(|t| t.elapsed() >= Duration::from_secs(60));
        if due {
            *l = Some(Instant::now());
        }
        due
    }).unwrap_or(false);
    if !due {
        return;
    }
    let Ok(s) = state().lock() else { return };
    let Some(link) = s.link.as_ref() else { return };
    let busy = s.want_stream.is_some() || s.recording.is_some();
    log::info!(
        "supervisor: on-air process {} up, Program {} ({:.0} fps), {} MB, stream {}, recording {}, Program window {}, {} restarts",
        link.pid,
        if s.program_ready { "drawn there" } else { "from the studio" },
        s.program_fps,
        s.memory_mb,
        if s.want_stream.is_some() { "on" } else { "off" },
        if s.recording.is_some() { "on" } else { "off" },
        if s.output_open { "open" } else { "closed" },
        s.restarts
    );
    if s.memory_mb > ONAIR_MEMORY_BUDGET_MB {
        if busy {
            log::warn!("supervisor: on-air process over its memory budget ({} MB > {ONAIR_MEMORY_BUDGET_MB} MB); left running because it is on air", s.memory_mb);
        } else {
            let pid = link.pid;
            drop(s);
            log::warn!("supervisor: on-air process over its memory budget; restarting it");
            std::thread::spawn(move || kill(pid));
            if let Ok(mut s) = state().lock() {
                s.link = None;
                s.last_error = Some("the on-air process used too much memory and was restarted".into());
            }
        }
    }
}

fn kill(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill").args(["/PID", &pid.to_string(), "/F"]).creation_flags(0x0800_0000).status();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    /// The on-air process end to end, in one test binary: the process loop runs on a thread with
    /// its own folder; the "studio" connects, writes Program frames to shared memory, starts a
    /// stream to a local RTMP test server and an MP4 recording, then drops its connection: the
    /// stream keeps going and the recording is saved.
    #[test]
    fn onair_process_streams_records_and_holds_without_the_studio() {
        let dir = std::env::temp_dir().join(format!("cwx-onair-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("CWX_RUN_DIR", &dir);
        std::thread::spawn(|| super::super::child::run().expect("on-air process"));
        let deadline = Instant::now() + Duration::from_secs(10);
        let rv = loop {
            if let Some(rv) = super::super::read_rendezvous() {
                break rv;
            }
            assert!(Instant::now() < deadline, "the on-air process wrote its rendezvous file");
            std::thread::sleep(Duration::from_millis(20));
        };
        connect(&rv).expect("connect with the token");

        // Program frames into shared memory, 30 a second, as the studio's feed does.
        let feeding = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let f = feeding.clone();
        std::thread::spawn(move || {
            let mut ring = super::super::shm::FrameRing::open(&super::super::frames_path()).unwrap();
            let mut i = 0u8;
            while f.load(Ordering::Relaxed) {
                i = i.wrapping_add(3);
                let rgba: Vec<u8> = (0..640 * 360).flat_map(|_| [i, 90, 200, 255]).collect();
                ring.write(640, 360, &rgba).unwrap();
                std::thread::sleep(Duration::from_millis(33));
            }
        });

        let (url, got) = crate::golive::tests::test_server();
        let mut dest = crate::stream_dest::new_destination("custom");
        dest.server = url;
        dest.name = "Test server".into();
        let cmd = ToChild::StartStream { width: 320, height: 180, fps: 30, encoder: "software".into(), dests: vec![DestSpec { dest, key: "test-key".into() }], hold_secs: 600 };
        state().lock().unwrap().want_stream = Some(cmd.clone());
        send(&cmd).unwrap();

        let rec_path = dir.join("test-recording.mp4");
        let out = crate::record::VideoOut { width: 320, height: 180, encoder: "software".into() };
        send(&ToChild::StartRecording { path: rec_path.display().to_string(), format: "mp4".into(), fps: 30, width: out.width, height: out.height, encoder: out.encoder }).unwrap();

        // Live within a few seconds, reported back over the link.
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let live = state().lock().unwrap().stream.as_ref().is_some_and(|s| s.live && s.dests.iter().any(|d| d.state == "Live"));
            if live && got.key_frames.load(Ordering::Relaxed) > 0 {
                break;
            }
            assert!(Instant::now() < deadline, "stream went live through the on-air process");
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(*got.stream_key.lock().unwrap(), "test-key");
        assert_eq!(got.metadata_height.load(Ordering::Relaxed), 180);

        // Save the recording.
        std::thread::sleep(Duration::from_secs(2));
        let (tx, rx) = mpsc::channel();
        state().lock().unwrap().rec_done = Some(tx);
        send(&ToChild::StopRecording).unwrap();
        let saved = rx.recv_timeout(Duration::from_secs(20)).expect("recording reported").expect("recording saved");
        assert!(std::fs::metadata(&saved).map(|m| m.len() > 1000).unwrap_or(false), "MP4 written: {}", saved.display());

        // The studio goes away: the stream carries on.
        if let Some(link) = state().lock().unwrap().link.take() {
            let _ = link.writer.shutdown(std::net::Shutdown::Both);
        }
        let before = got.video.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_secs(3));
        let after = got.video.load(Ordering::Relaxed);
        assert!(after > before + 30, "still streaming without the studio ({before} -> {after})");

        // The studio comes back and finds the stream still running.
        let rv = super::super::read_rendezvous().unwrap();
        connect(&rv).expect("reconnect");
        let deadline = Instant::now() + Duration::from_secs(5);
        while state().lock().unwrap().stream.is_none() {
            assert!(Instant::now() < deadline, "status after reconnecting");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(state().lock().unwrap().stream.as_ref().unwrap().live);

        // Stage 2: Program moves into the on-air process. The studio stops writing frames; the
        // process draws Program from the mirrored state and the stream keeps getting pictures.
        feeding.store(false, Ordering::Relaxed);
        let settings = crate::config::Settings::default();
        send(&ToChild::Settings { json: serde_json::to_string(&settings).unwrap() }).unwrap();
        let mut program = crate::program::ProgramState::new(std::sync::Arc::new(settings.clone()), crate::map::scene::MapScene::from_settings(&settings));
        program.black = true;
        program.caption = Some(("Stage 2".into(), false, 1.0));
        send(&ToChild::Program { wire: Box::new(super::super::program_wire::ProgramWire::of(&program)) }).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while !state().lock().unwrap().program_ready {
            assert!(Instant::now() < deadline, "the on-air process draws Program itself");
            std::thread::sleep(Duration::from_millis(100));
        }
        let before = got.video.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_secs(3));
        let after = got.video.load(Ordering::Relaxed);
        assert!(after > before + 2, "stream fed by the on-air compositor ({before} -> {after})");
        let (ready, _fps, mem, _) = program_health();
        assert!(ready && mem > 0, "health reported (memory {mem} MB)");
        send(&ToChild::StopStream).unwrap();
    }
}
