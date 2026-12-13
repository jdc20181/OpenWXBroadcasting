//! Go Live: stream the Program output straight to YouTube, Facebook, Twitch, Kick, X, LinkedIn,
//! any custom RTMP / RTMPS server, or several of them at once, without OBS (CWXB-206 / 207).
//!
//! Program is scaled to the output size (Settings > Output size, up to 4K) and encoded ONCE: on
//! the graphics card when it has an H.264 encoder, else on the CPU (`video_encode`). The same
//! packets go to every enabled destination (`stream_out::Hub`), each with its own connection and
//! automatic reconnect (`stream_dest`). Sound: the stream music, or silence (platforms require an
//! audio track); no microphone or computer audio is ever sent. Stream keys are never logged.

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use anyhow::{anyhow, Context as _, Result};

use crate::program::{Compositor, RecordFrame};
use crate::stream_dest::{DestState, DestStatus, Sender};
use crate::stream_out::{EncoderOptions, Hub, StreamInfo};

/// Facebook Live's server address (the Facebook preset).
pub const FACEBOOK_URL: &str = "rtmps://live-api-s.facebook.com:443/rtmp/";

/// Where the whole stream stands (read by the title bar).
#[derive(Clone, Debug, Default)]
pub struct LiveStatus {
    /// At least one destination is live.
    pub live: bool,
    /// Why it stopped, if it stopped on its own.
    pub error: Option<String>,
    /// Nothing is going out any more (the encoder stopped, or every destination failed).
    pub ended: bool,
}

pub struct LiveStream {
    pub started: Instant,
    pub info: StreamInfo,
    /// "Graphics card" or "CPU (OpenH264)".
    pub encoder: &'static str,
    hub: Arc<Hub>,
    senders: Vec<Sender>,
    encoder_error: Arc<Mutex<Option<String>>>,
    encoder_done: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LiveStream {
    /// Start streaming Program to every enabled destination in Settings.
    pub fn start(compositor: &Compositor, settings: &crate::config::Settings) -> Result<Self> {
        let fps = crate::program::output_fps_whole(settings.output_fps);
        let (w, h) = settings.output_dims();
        let mut dests = Vec::new();
        let mut missing = Vec::new();
        for d in settings.stream_destinations.iter().filter(|d| d.enabled) {
            match crate::stream_dest::load_key(d) {
                Some(key) if !d.server.trim().is_empty() => dests.push((d.clone(), key)),
                Some(_) => missing.push(format!("{} has no server address", d.name)),
                None => missing.push(format!("{} has no stream key", d.name)),
            }
        }
        if dests.is_empty() {
            return Err(anyhow!(if missing.is_empty() {
                "add a destination in the Live tab first (YouTube, Facebook, Twitch, …)".to_string()
            } else {
                missing.join("; ")
            }));
        }
        for m in &missing {
            log::warn!("go live: skipped: {m}");
        }
        let (tx, rx) = mpsc::sync_channel::<RecordFrame>(4);
        let opts = EncoderOptions { width: w, height: h, fps, encoder: settings.video_encoder.clone() };
        let stream = Self::start_with(rx, opts, &dests)?;
        compositor.set_streamer(Some(tx));
        Ok(stream)
    }

    /// The encoder and senders, fed by `rx` (Program frames). Waits until the encoder is ready.
    pub fn start_with(rx: Receiver<RecordFrame>, opts: EncoderOptions, dests: &[(crate::config::StreamDestination, String)]) -> Result<Self> {
        let hub = Arc::new(Hub::default());
        let stop = Arc::new(AtomicBool::new(false));
        let started: Arc<Mutex<Option<Result<&'static str, String>>>> = Arc::new(Mutex::new(None));
        let encoder_error = Arc::new(Mutex::new(None));
        let encoder_done = Arc::new(AtomicBool::new(false));
        let handle = {
            let (hub, stop, started, err, done) = (hub.clone(), stop.clone(), started.clone(), encoder_error.clone(), encoder_done.clone());
            std::thread::Builder::new()
                .name("go-live-encoder".into())
                .spawn(move || {
                    if let Err(e) = crate::stream_out::run_encoder(opts, rx, &hub, &stop, &started) {
                        if !stop.load(Ordering::Relaxed) {
                            log::warn!("go live encoder stopped: {e}");
                            if let Ok(mut s) = err.lock() {
                                *s = Some(e.to_string());
                            }
                        }
                    }
                    done.store(true, Ordering::Relaxed);
                })
                .context("start the stream encoder")?
        };
        // The encoder opens in well under a second; a missing graphics card encoder is reported
        // here rather than as a dead stream.
        let deadline = Instant::now() + Duration::from_secs(15);
        let encoder = loop {
            if let Some(r) = started.lock().ok().and_then(|s| s.clone()) {
                break r.map_err(|e| anyhow!(e))?;
            }
            if Instant::now() > deadline || encoder_done.load(Ordering::Relaxed) {
                stop.store(true, Ordering::Relaxed);
                return Err(anyhow!("the video encoder didn't start"));
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut senders = Vec::new();
        for (d, key) in dests {
            match Sender::start(d, key.clone(), hub.clone(), stop.clone()) {
                Ok(s) => senders.push(s),
                Err(e) => log::warn!("go live: {}: {}", d.name, e.to_string().replace(key.as_str(), "<stream key>")),
            }
        }
        if senders.is_empty() {
            stop.store(true, Ordering::Relaxed);
            return Err(anyhow!("none of the destinations has a valid server address (rtmp:// or rtmps://)"));
        }
        let info = hub.info();
        Ok(Self { started: Instant::now(), info, encoder, hub, senders, encoder_error, encoder_done, stop, handle: Some(handle) })
    }

    /// Stop streaming (the platforms end the live video a short while later).
    pub fn stop(mut self, compositor: &Compositor) {
        compositor.set_streamer(None);
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for s in self.senders.drain(..) {
            s.detach();
        }
        if let Some(h) = self.handle.take() {
            // Threads notice within a frame; never hold the UI if the network hangs.
            std::thread::spawn(move || {
                let _ = h.join();
            });
        }
    }

    /// Each destination's state, for the Live tab.
    pub fn destinations(&self) -> Vec<DestStatus> {
        self.senders.iter().map(|s| s.status()).collect()
    }

    /// True when a YouTube destination is live (the app's LIVE card links to YouTube).
    pub fn youtube_live(&self) -> bool {
        self.destinations().iter().any(|d| d.platform == "youtube" && d.state == DestState::Live)
    }

    pub fn status(&self) -> LiveStatus {
        let dests = self.destinations();
        let live = dests.iter().any(|d| d.state == DestState::Live);
        let encoder_error = self.encoder_error.lock().ok().and_then(|e| e.clone());
        let all_failed = !dests.is_empty() && dests.iter().all(|d| d.state == DestState::Failed);
        let ended = self.encoder_done.load(Ordering::Relaxed) || all_failed;
        let error = encoder_error.or_else(|| {
            all_failed.then(|| dests.iter().filter_map(|d| d.error.as_ref().map(|e| format!("{}: {e}", d.name))).collect::<Vec<_>>().join("; "))
        });
        LiveStatus { live, error, ended }
    }

    /// Destinations connected right now.
    pub fn live_count(&self) -> usize {
        self.hub.subscribers()
    }
}

impl Drop for LiveStream {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Settings > Go Live schedule: the local start time, written like "2026-12-06 19:00",
/// "2026-12-06 7:00 PM" or "12/06/2026 19:00". None when empty or not understood.
pub fn parse_schedule(text: &str) -> Option<chrono::DateTime<chrono::Local>> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    const FORMATS: [&str; 8] = ["%Y-%m-%d %H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%d %I:%M %p", "%Y-%m-%d %I:%M%p", "%m/%d/%Y %H:%M", "%m/%d/%Y %I:%M %p", "%m/%d/%Y %I:%M%p"];
    let upper = text.to_ascii_uppercase();
    FORMATS
        .iter()
        .find_map(|f| chrono::NaiveDateTime::parse_from_str(&upper, f).ok())
        .and_then(|n| n.and_local_timezone(chrono::Local).earliest())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        sync::atomic::AtomicU32,
    };

    #[test]
    fn parses_schedule_times() {
        use chrono::Timelike;
        let a = parse_schedule("2026-12-06 19:00").unwrap();
        assert_eq!((a.hour(), a.minute()), (19, 0));
        assert_eq!(parse_schedule("2026-12-06 7:05 pm").unwrap().hour(), 19);
        assert_eq!(parse_schedule("12/06/2026 07:30").unwrap().minute(), 30);
        assert!(parse_schedule("").is_none());
        assert!(parse_schedule("tomorrow").is_none());
    }

    /// What a test RTMP server received from one publisher.
    #[derive(Default)]
    pub(crate) struct Received {
        pub(crate) key_frames: AtomicU32,
        pub(crate) video: AtomicU32,
        pub(crate) audio: AtomicU32,
        pub(crate) stream_key: Mutex<String>,
        pub(crate) metadata_height: AtomicU32,
    }

    /// A tiny local RTMP server (accepts any key) that counts what it gets.
    pub(crate) fn test_server() -> (String, Arc<Received>) {
        use rml_rtmp::{
            handshake::{Handshake, HandshakeProcessResult, PeerType},
            sessions::{ServerSession, ServerSessionConfig, ServerSessionEvent, ServerSessionResult},
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("rtmp://127.0.0.1:{}/live", listener.local_addr().unwrap().port());
        let got = Arc::new(Received::default());
        let g = got.clone();
        std::thread::spawn(move || {
            let Ok((mut tcp, _)) = listener.accept() else { return };
            tcp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            let mut hs = Handshake::new(PeerType::Server);
            let mut buf = vec![0u8; 64 * 1024];
            let leftover = loop {
                let n = tcp.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    return;
                }
                match hs.process_bytes(&buf[..n]).unwrap() {
                    HandshakeProcessResult::InProgress { response_bytes } => tcp.write_all(&response_bytes).unwrap(),
                    HandshakeProcessResult::Completed { response_bytes, remaining_bytes } => {
                        tcp.write_all(&response_bytes).unwrap();
                        break remaining_bytes;
                    }
                }
            };
            let (mut session, initial) = ServerSession::new(ServerSessionConfig::new()).unwrap();
            let handle = |session: &mut ServerSession, tcp: &mut TcpStream, results: Vec<ServerSessionResult>| {
                let mut pending = results;
                while let Some(r) = pending.pop() {
                    match r {
                        ServerSessionResult::OutboundResponse(p) => {
                            let _ = tcp.write_all(&p.bytes);
                        }
                        ServerSessionResult::RaisedEvent(e) => match e {
                            ServerSessionEvent::ConnectionRequested { request_id, .. } => pending.extend(session.accept_request(request_id).unwrap()),
                            ServerSessionEvent::PublishStreamRequested { request_id, stream_key, .. } => {
                                *g.stream_key.lock().unwrap() = stream_key;
                                pending.extend(session.accept_request(request_id).unwrap());
                            }
                            ServerSessionEvent::StreamMetadataChanged { metadata, .. } => {
                                g.metadata_height.store(metadata.video_height.unwrap_or(0), Ordering::Relaxed);
                            }
                            ServerSessionEvent::VideoDataReceived { data, .. } => {
                                g.video.fetch_add(1, Ordering::Relaxed);
                                if data.first() == Some(&0x17) && data.get(1) == Some(&0x01) {
                                    g.key_frames.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                            ServerSessionEvent::AudioDataReceived { .. } => {
                                g.audio.fetch_add(1, Ordering::Relaxed);
                            }
                            _ => {}
                        },
                        _ => {}
                    }
                }
            };
            handle(&mut session, &mut tcp, initial);
            if !leftover.is_empty() {
                let r = session.handle_input(&leftover).unwrap();
                handle(&mut session, &mut tcp, r);
            }
            loop {
                let n = tcp.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    return;
                }
                match session.handle_input(&buf[..n]) {
                    Ok(r) => handle(&mut session, &mut tcp, r),
                    Err(_) => return,
                }
            }
        });
        (url, got)
    }

    fn dest(server: &str, name: &str) -> crate::config::StreamDestination {
        let mut d = crate::stream_dest::new_destination("custom");
        d.server = server.into();
        d.name = name.into();
        d
    }

    /// Encode once, send to two local servers at the same time; a third destination that can't be
    /// reached never stops the other two.
    #[test]
    fn one_encode_reaches_every_destination() {
        let (url_a, got_a) = test_server();
        let (url_b, got_b) = test_server();
        let dead = TcpListener::bind("127.0.0.1:0").unwrap();
        let dead_url = format!("rtmp://127.0.0.1:{}/live", dead.local_addr().unwrap().port());
        drop(dead);
        let (tx, rx) = mpsc::sync_channel::<RecordFrame>(4);
        let opts = EncoderOptions { width: 320, height: 180, fps: 30, encoder: "software".into() };
        let dests = vec![(dest(&url_a, "A"), "key-a".to_string()), (dest(&url_b, "B"), "key-b".to_string()), (dest(&dead_url, "Dead"), "key-c".to_string())];
        let stream = LiveStream::start_with(rx, opts, &dests).expect("start");
        assert_eq!(stream.encoder, "CPU (OpenH264)");
        let feeder = std::thread::spawn(move || {
            for i in 0..120u32 {
                let shade = (i * 2) as u8;
                let rgba: Vec<u8> = (0..640 * 360).flat_map(|_| [shade, 40, 200, 255]).collect();
                if tx.send(RecordFrame { width: 640, height: 360, rgba }).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(33));
            }
        });
        feeder.join().unwrap();
        let s = stream.status();
        assert!(s.live, "live on at least one destination: {s:?}");
        for (name, got, key) in [("A", &got_a, "key-a"), ("B", &got_b, "key-b")] {
            assert_eq!(*got.stream_key.lock().unwrap(), key, "{name} got its own key");
            assert!(got.key_frames.load(Ordering::Relaxed) >= 1, "{name} got a key frame");
            assert!(got.video.load(Ordering::Relaxed) >= 60, "{name} got the picture ({})", got.video.load(Ordering::Relaxed));
            assert!(got.audio.load(Ordering::Relaxed) >= 60, "{name} got sound");
            assert_eq!(got.metadata_height.load(Ordering::Relaxed), 180, "{name} was told the output size");
        }
        let d = stream.destinations();
        let dead = d.iter().find(|d| d.name == "Dead").unwrap();
        assert!(matches!(dead.state, DestState::Reconnecting | DestState::Connecting | DestState::Failed), "{dead:?}");
        assert_eq!(d.iter().filter(|d| d.state == DestState::Live).count(), 2);
        assert!(!format!("{d:?}").contains("key-c"), "keys never show up in status");
        drop(stream);
    }
}
