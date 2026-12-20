//! The on-air process (CWXB-219): runs Go Live (encoder + every destination) and recordings from
//! the Program frames the studio writes to shared memory. No window, no map, no data feeds.
//!
//! The studio connects over loopback (token checked). If the studio goes away while streaming,
//! the stream continues on the last picture for `hold_secs` (the studio reconnects when it comes
//! back and finds it still live); a recording is finished and saved after a minute without the
//! studio. With nothing running and no studio, the process exits after a minute.

use std::{
    io::BufReader,
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        mpsc::{self, SyncSender, TrySendError},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use anyhow::{anyhow, Result};

use super::ipc::{self, DestLite, StreamState, ToChild, ToMain, IPC_VERSION};
use crate::program::RecordFrame;

const IDLE_EXIT: Duration = Duration::from_secs(60);
const RECORDING_HOLD: Duration = Duration::from_secs(60);

/// Without the studio, the on-air process ends itself once nothing is streaming or recording
/// for a minute (CWXB-246). An open Program window no longer keeps it running: with no studio
/// to feed it, it would stay in Task Manager for good. Holding a live stream or a recording
/// after a studio crash is unchanged.
fn idle_exit(streaming: bool, recording: bool, studio_gone_for: Duration) -> bool {
    !streaming && !recording && studio_gone_for >= IDLE_EXIT
}

#[cfg(test)]
mod idle_exit_tests {
    use super::*;

    #[test]
    fn ends_itself_without_the_studio_only_when_idle() {
        let minute = Duration::from_secs(60);
        assert!(idle_exit(false, false, minute));
        assert!(!idle_exit(false, false, Duration::from_secs(59)));
        // A live stream or a recording is held after a studio crash.
        assert!(!idle_exit(true, false, minute * 10));
        assert!(!idle_exit(false, true, minute * 10));
    }
}

struct Rec {
    tx: Option<SyncSender<RecordFrame>>,
    handle: Option<std::thread::JoinHandle<Result<PathBuf>>>,
    path: PathBuf,
}

#[derive(Default)]
struct Outputs {
    stream: Option<(crate::golive::LiveStream, SyncSender<RecordFrame>)>,
    hold: Duration,
    rec: Option<Rec>,
    /// Finished recording waiting to be reported.
    done: Option<(Option<String>, Option<String>)>,
}

impl Outputs {
    fn stream_state(&self) -> Option<StreamState> {
        let (s, _) = self.stream.as_ref()?;
        let st = s.status();
        Some(StreamState {
            live: st.live,
            ended: st.ended,
            error: st.error,
            encoder: s.encoder.to_string(),
            width: s.info.width,
            height: s.info.height,
            fps: s.info.fps,
            video_kbps: s.info.video_kbps,
            dests: s.destinations().iter().map(DestLite::from_status).collect(),
            started_secs_ago: s.started.elapsed().as_secs(),
        })
    }

    fn stop_stream(&mut self) {
        if let Some((s, _)) = self.stream.take() {
            drop(s);
        }
    }

    fn stop_recording(&mut self) {
        let Some(mut rec) = self.rec.take() else { return };
        rec.tx.take();
        let path = rec.path.clone();
        let result = rec.handle.take().map(|h| h.join().map_err(|_| anyhow!("recorder thread panicked")).and_then(|r| r));
        self.done = Some(match result {
            Some(Ok(p)) => (Some(p.display().to_string()), None),
            Some(Err(e)) => (None, Some(e.to_string())),
            None => (Some(path.display().to_string()), None),
        });
    }

    /// Hands a picture to the stream encoder and the recorder (never waits on them).
    fn feed(&mut self, frame: &RecordFrame) {
        if let Some((_, tx)) = &self.stream {
            let _ = tx.try_send(frame.clone());
        }
        if let Some(rec) = &self.rec {
            if let Some(tx) = &rec.tx {
                if let Err(TrySendError::Disconnected(_)) = tx.try_send(frame.clone()) {
                    log::warn!("on-air process: recorder stopped");
                }
            }
        }
    }
}

/// Entry point for `--role=output`. Returns when the process should exit.
pub fn run() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let rv = super::Rendezvous { version: IPC_VERSION, pid: std::process::id(), port: listener.local_addr()?.port(), token: token.clone() };
    std::fs::create_dir_all(super::run_dir())?;
    let tmp = super::rendezvous_path().with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(&rv)?)?;
    std::fs::rename(&tmp, super::rendezvous_path())?;
    log::info!("on-air process {} listening on loopback port {}", rv.pid, rv.port);

    let ring = super::shm::FrameRing::open(&super::frames_path())?;
    let outputs = Arc::new(Mutex::new(Outputs::default()));
    // Frames: the newest picture from shared memory goes to whatever is running.
    {
        let outputs = outputs.clone();
        std::thread::Builder::new().name("onair-frames".into()).spawn(move || {
            let mut last = ring.seq().saturating_sub(1);
            loop {
                match ring.read_newer(last) {
                    // Stage 2: once Program is drawn here, the studio's frames are only a fallback.
                    Some((seq, _, _, _)) if super::program_run::ready() => last = seq,
                    Some((seq, w, h, rgba)) => {
                        last = seq;
                        let frame = RecordFrame { width: w, height: h, rgba };
                        if let Ok(mut o) = outputs.lock() {
                            o.feed(&frame);
                        }
                    }
                    None => std::thread::sleep(Duration::from_millis(4)),
                }
            }
        })?;
    }

    let mut studio_gone_since: Option<Instant> = Some(Instant::now());
    loop {
        match listener.accept() {
            Ok((conn, _)) => {
                studio_gone_since = None;
                if let Err(e) = serve(conn, &token, &outputs) {
                    log::warn!("on-air process: studio connection ended: {e}");
                }
                studio_gone_since = Some(Instant::now());
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(e.into()),
        }
        // Without the studio: hold the stream, save the recording, exit when idle.
        if let Some(since) = studio_gone_since {
            let Ok(mut o) = outputs.lock() else { continue };
            if o.rec.is_some() && since.elapsed() >= RECORDING_HOLD {
                log::warn!("on-air process: the studio has been gone a minute; saving the recording");
                o.stop_recording();
            }
            if o.stream.is_some() && since.elapsed() >= o.hold {
                log::warn!("on-air process: the studio didn't come back; ending the stream");
                o.stop_stream();
            }
            let ended = o.stream.as_ref().is_some_and(|(s, _)| s.status().ended);
            if ended {
                o.stop_stream();
            }
            if idle_exit(o.stream.is_some(), o.rec.is_some(), since.elapsed()) {
                break;
            }
        }
    }
    let _ = std::fs::remove_file(super::rendezvous_path());
    Ok(())
}

fn serve(conn: TcpStream, token: &str, outputs: &Arc<Mutex<Outputs>>) -> Result<()> {
    conn.set_nonblocking(false)?;
    conn.set_read_timeout(Some(Duration::from_millis(500)))?;
    let mut writer = conn.try_clone()?;
    let mut reader = BufReader::new(conn);
    // The first message must be Hello with the right version and token.
    let hello = loop {
        match ipc::recv::<ToChild>(&mut reader) {
            Ok(Some(m)) => break m,
            Ok(None) => return Ok(()),
            Err(e) if is_timeout(&e) => continue,
            Err(e) => return Err(e),
        }
    };
    match hello {
        ToChild::Hello { version, token: t } if version == IPC_VERSION && t == token => {}
        ToChild::Hello { version, .. } if version != IPC_VERSION => return Err(anyhow!("studio speaks version {version}, this process {IPC_VERSION}")),
        _ => return Err(anyhow!("refused a connection without the right token")),
    }
    ipc::send(&mut writer, &ToMain::Welcome { version: IPC_VERSION, pid: std::process::id() })?;
    if let Ok(mut s) = studio().lock() {
        *s = writer.try_clone().ok();
    }
    let mut last_status = Instant::now() - Duration::from_secs(5);
    loop {
        match ipc::recv::<ToChild>(&mut reader) {
            Ok(Some(msg)) => handle(msg, outputs, &mut writer)?,
            Ok(None) => return Ok(()),
            Err(e) if is_timeout(&e) => {}
            Err(e) => return Err(e),
        }
        if last_status.elapsed() >= Duration::from_secs(1) {
            last_status = Instant::now();
            let (stream, recording, done) = {
                let mut o = outputs.lock().map_err(|_| anyhow!("state lock"))?;
                (o.stream_state(), o.rec.as_ref().map(|r| r.path.display().to_string()), o.done.take())
            };
            if let Some((path, error)) = done {
                ipc::send(&mut writer, &ToMain::RecordingDone { path, error })?;
            }
            let music_now = crate::stream_music::control().now_playing;
            ipc::send(&mut writer, &ToMain::Status {
                stream,
                recording,
                music_now,
                program_ready: super::program_run::ready(),
                output_open: super::output_window::is_open(),
                program_fps: super::program_run::fps(),
                memory_mb: super::memory_mb(),
            })?;
        }
    }
}

/// The studio's connection, for messages from the Program window (keys, clicks, closed).
fn studio() -> &'static Mutex<Option<TcpStream>> {
    static S: std::sync::OnceLock<Mutex<Option<TcpStream>>> = std::sync::OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

/// Sends a message to the studio if it's connected.
pub fn tell_studio(msg: &ToMain) {
    if let Ok(mut s) = studio().lock() {
        if let Some(w) = s.as_mut() {
            if ipc::send(w, msg).is_err() {
                *s = None;
            }
        }
    }
}

fn is_timeout(e: &anyhow::Error) -> bool {
    e.downcast_ref::<std::io::Error>().is_some_and(|io| matches!(io.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut))
}

fn handle(msg: ToChild, outputs: &Arc<Mutex<Outputs>>, writer: &mut TcpStream) -> Result<()> {
    match msg {
        ToChild::Ping => ipc::send(writer, &ToMain::Pong)?,
        ToChild::Music { on, playing, volume, folder, shuffle, skip } => crate::stream_music::update(|m| {
            m.on = on;
            m.playing = playing;
            m.volume = volume;
            m.folder = PathBuf::from(&folder);
            m.shuffle = shuffle;
            m.skip = skip;
        }),
        ToChild::Hello { .. } => {}
        ToChild::Program { wire } => {
            let outputs = outputs.clone();
            super::program_run::on_program(*wire, move || {
                let (tx, rx) = mpsc::sync_channel::<RecordFrame>(4);
                let _ = std::thread::Builder::new().name("onair-program-feed".into()).spawn(move || {
                    for frame in rx {
                        if let Ok(mut o) = outputs.lock() {
                            o.feed(&frame);
                        }
                    }
                });
                tx
            });
        }
        ToChild::Settings { json } => {
            if let Err(e) = super::program_run::on_settings(&json) {
                log::warn!("on-air process: settings: {e:#}");
            }
        }
        ToChild::Data { manifest } => {
            if let Err(e) = super::program_run::on_data(&manifest) {
                log::warn!("on-air process: weather data: {e:#}");
            }
        }
        ToChild::OutputWindow { open, on_top } => super::output_window::request(open, on_top),
        ToChild::Shutdown => {
            if let Ok(mut o) = outputs.lock() {
                o.stop_stream();
                o.stop_recording();
            }
            let _ = std::fs::remove_file(super::rendezvous_path());
            std::process::exit(0);
        }
        ToChild::StartStream { width, height, fps, encoder, dests, hold_secs } => {
            let mut o = outputs.lock().map_err(|_| anyhow!("state lock"))?;
            o.stop_stream();
            let (tx, rx) = mpsc::sync_channel::<RecordFrame>(4);
            let opts = crate::stream_out::EncoderOptions { width, height, fps, encoder };
            let list: Vec<_> = dests.into_iter().map(|d| (d.dest, d.key)).collect();
            match crate::golive::LiveStream::start_with(rx, opts, &list) {
                Ok(s) => {
                    o.stream = Some((s, tx));
                    o.hold = Duration::from_secs(hold_secs.max(30));
                }
                Err(e) => ipc::send(writer, &ToMain::StreamFailed { error: e.to_string() })?,
            }
        }
        ToChild::StopStream => {
            if let Ok(mut o) = outputs.lock() {
                o.stop_stream();
            }
        }
        ToChild::StartRecording { path, format, fps, width, height, encoder } => {
            let mut o = outputs.lock().map_err(|_| anyhow!("state lock"))?;
            o.stop_recording();
            let (tx, rx) = mpsc::sync_channel::<RecordFrame>(45);
            let path = PathBuf::from(path);
            let out = Some(crate::record::VideoOut { width, height, encoder });
            let format = if format == "gif" { crate::config::RecordFormat::Gif } else { crate::config::RecordFormat::Mp4 };
            let p = path.clone();
            let handle = std::thread::Builder::new().name("onair-recorder".into()).spawn(move || crate::record::record_to_file(rx, format, fps, p, out))?;
            o.rec = Some(Rec { tx: Some(tx), handle: Some(handle), path });
        }
        ToChild::StopRecording => {
            let done = {
                let mut o = outputs.lock().map_err(|_| anyhow!("state lock"))?;
                o.stop_recording();
                o.done.take()
            };
            if let Some((path, error)) = done {
                ipc::send(writer, &ToMain::RecordingDone { path, error })?;
            }
        }
    }
    Ok(())
}
