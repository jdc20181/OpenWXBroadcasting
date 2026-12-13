//! Go Live destinations (CWXB-206 / 207): platform presets, stream keys, and one RTMP sender per
//! destination. The picture and sound are encoded once (`stream_out`); every sender gets the same
//! encoded packets, so another destination costs upload bandwidth, not CPU or GPU.
//!
//! Each sender connects, publishes and forwards on its own thread. If it drops it reconnects by
//! itself (with growing waits), and one destination failing never stops the others. Stream keys
//! are secrets: kept in the Windows Credential Manager, never written to logs or messages.

use std::{
    io::{ErrorKind, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::RecvTimeoutError,
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use anyhow::{anyhow, Context as _, Result};
use bytes::Bytes;
use rml_rtmp::{
    handshake::{Handshake, HandshakeProcessResult, PeerType},
    sessions::{ClientSession, ClientSessionConfig, ClientSessionEvent, ClientSessionResult, PublishRequestType, StreamMetadata},
    time::RtmpTimestamp,
};

use crate::config::StreamDestination;
use crate::stream_out::{Hub, Packet};

/// A streaming platform the Live tab offers. `server` is empty where each account gets its own
/// address (copy it from the platform's dashboard).
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub server: &'static str,
    /// Where to find the address and key.
    pub hint: &'static str,
    /// Highest picture height the platform takes (bigger streams are refused or cut down).
    pub max_height: u32,
    /// Highest video bitrate it takes, in kbit/s (0 = no stated limit).
    pub max_kbps: u32,
}

pub const PRESETS: [Preset; 9] = [
    Preset { id: "youtube", name: "YouTube", server: "rtmps://a.rtmps.youtube.com:443/live2", hint: "YouTube Studio > Go live > Stream: copy the stream key.", max_height: 2160, max_kbps: 0 },
    Preset { id: "facebook", name: "Facebook", server: crate::golive::FACEBOOK_URL, hint: "Facebook > Live Producer > Streaming software: copy the stream key.", max_height: 1080, max_kbps: 9_000 },
    Preset { id: "twitch", name: "Twitch", server: "rtmps://live.twitch.tv:443/app", hint: "Twitch Creator Dashboard > Settings > Stream: copy the primary stream key.", max_height: 1080, max_kbps: 6_000 },
    Preset { id: "kick", name: "Kick", server: "", hint: "Kick dashboard > Settings > Stream URL & Key: copy both.", max_height: 1080, max_kbps: 8_000 },
    Preset { id: "x", name: "X (Twitter)", server: "", hint: "X Media Studio > Producer > Sources: create a source and copy its RTMP URL and key.", max_height: 1080, max_kbps: 9_000 },
    Preset { id: "linkedin", name: "LinkedIn", server: "", hint: "LinkedIn > Live event > Streaming software: copy the stream URL and key.", max_height: 1080, max_kbps: 6_000 },
    Preset { id: "trovo", name: "Trovo", server: "", hint: "Trovo Streamer Settings > Stream: copy the server URL and key.", max_height: 1080, max_kbps: 8_000 },
    Preset { id: "rumble", name: "Rumble", server: "", hint: "Rumble > Go Live > Streaming software: copy the URL and key.", max_height: 1080, max_kbps: 8_000 },
    Preset { id: "custom", name: "Custom (RTMP / RTMPS)", server: "", hint: "Any server that takes RTMP or RTMPS: paste its server URL and stream key, like in OBS.", max_height: 4320, max_kbps: 0 },
];

pub fn preset(id: &str) -> &'static Preset {
    PRESETS.iter().find(|p| p.id == id).unwrap_or(&PRESETS[PRESETS.len() - 1])
}

/// Which preset an address belongs to (for the old single-destination settings).
pub fn platform_for(server: &str) -> &'static str {
    let s = server.to_ascii_lowercase();
    if s.contains("youtube.com") {
        "youtube"
    } else if s.contains("facebook.com") || s.contains("fbcdn") {
        "facebook"
    } else if s.contains("twitch.tv") {
        "twitch"
    } else {
        "custom"
    }
}

/// A new destination for a preset (server filled in where the platform has a fixed one).
pub fn new_destination(platform: &str) -> StreamDestination {
    let p = preset(platform);
    StreamDestination {
        id: format!("dest-{}", uuid::Uuid::new_v4().simple()),
        platform: p.id.into(),
        name: p.name.into(),
        server: p.server.into(),
        enabled: true,
        key: String::new(),
    }
}

/// The old single Go Live server + key as the first destination (settings migration).
pub fn from_legacy(server: &str, _key: &str) -> StreamDestination {
    let platform = platform_for(server);
    let mut d = new_destination(platform);
    if !server.trim().is_empty() {
        d.server = server.trim().to_string();
    }
    d
}

fn vault_name(dest: &StreamDestination) -> String {
    format!("OpenWX/Stream/{}", dest.id)
}

/// Saves the stream key in the Credential Manager. False where there is none: the caller then
/// keeps it in `dest.key`.
pub fn store_key(dest: &StreamDestination, key: &str) -> bool {
    let key = key.trim();
    if key.is_empty() {
        crate::dcweather::vault::delete(&vault_name(dest));
        return true;
    }
    crate::dcweather::vault::save(&vault_name(dest), key)
}

/// The stream key: Credential Manager first, then the settings fallback.
pub fn load_key(dest: &StreamDestination) -> Option<String> {
    crate::dcweather::vault::load(&vault_name(dest)).or_else(|| Some(dest.key.clone())).filter(|k| !k.trim().is_empty())
}

pub fn has_key(dest: &StreamDestination) -> bool {
    load_key(dest).is_some()
}

pub fn forget_key(dest: &StreamDestination) {
    crate::dcweather::vault::delete(&vault_name(dest));
}

/// Warnings about a destination with this picture: "Facebook takes up to 1080p", etc.
pub fn limits_warning(dest: &StreamDestination, height: u32, kbps: u32) -> Option<String> {
    let p = preset(&dest.platform);
    if height > p.max_height {
        return Some(format!("{} takes up to {}p; choose a smaller output size for it to accept the stream.", p.name, p.max_height));
    }
    if p.max_kbps > 0 && kbps > p.max_kbps {
        return Some(format!("{} takes up to {:.1} Mbps; this stream is {:.1} Mbps.", p.name, p.max_kbps as f32 / 1000.0, kbps as f32 / 1000.0));
    }
    None
}

// ------------------------------------------------------------------ status ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestState {
    Connecting,
    Live,
    /// Dropped or refused; trying again shortly.
    Reconnecting,
    /// Gave up (refused every time before ever going live) or stopped.
    Failed,
    Stopped,
}

#[derive(Clone, Debug)]
pub struct DestStatus {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub state: DestState,
    /// Why it isn't live (never contains the key).
    pub error: Option<String>,
    pub reconnects: u32,
    /// Packets skipped because this destination's connection couldn't keep up.
    pub dropped: u64,
    pub sent_bytes: u64,
    pub live_since: Option<Instant>,
}

impl DestStatus {
    pub fn label(&self) -> &'static str {
        match self.state {
            DestState::Connecting => "Connecting",
            DestState::Live => "Live",
            DestState::Reconnecting => "Reconnecting",
            DestState::Failed => "Failed",
            DestState::Stopped => "Stopped",
        }
    }
}

// ------------------------------------------------------------------ sender ---

pub struct Sender {
    pub status: Arc<Mutex<DestStatus>>,
    handle: Option<JoinHandle<()>>,
}

impl Sender {
    pub fn start(dest: &StreamDestination, key: String, hub: Arc<Hub>, stop: Arc<AtomicBool>) -> Result<Self> {
        let target = Target::parse(dest.server.trim()).with_context(|| format!("{}", dest.name))?;
        let status = Arc::new(Mutex::new(DestStatus {
            id: dest.id.clone(),
            name: dest.name.clone(),
            platform: dest.platform.clone(),
            state: DestState::Connecting,
            error: None,
            reconnects: 0,
            dropped: 0,
            sent_bytes: 0,
            live_since: None,
        }));
        let st = status.clone();
        let name = dest.name.clone();
        let handle = std::thread::Builder::new()
            .name(format!("go-live-{}", dest.platform))
            .spawn(move || run_sender(&target, &key, &name, &hub, &st, &stop))
            .context("start the stream sender")?;
        Ok(Self { status, handle: Some(handle) })
    }

    pub fn status(&self) -> DestStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_else(|e| e.into_inner().clone())
    }

    /// Lets the thread finish in the background (a hung network never holds the caller).
    pub fn detach(mut self) {
        if let Some(h) = self.handle.take() {
            std::thread::spawn(move || {
                let _ = h.join();
            });
        }
    }
}

/// Waits between reconnect attempts: 2 s, 5 s, 10 s, then 30 s.
pub fn backoff(attempt: u32) -> Duration {
    Duration::from_secs(match attempt {
        0 | 1 => 2,
        2 => 5,
        3 => 10,
        _ => 30,
    })
}

/// Attempts that never reached "live" before a destination is marked Failed.
const GIVE_UP_AFTER: u32 = 4;

fn set(status: &Mutex<DestStatus>, f: impl FnOnce(&mut DestStatus)) {
    if let Ok(mut s) = status.lock() {
        f(&mut s);
    }
}

fn run_sender(t: &Target, key: &str, name: &str, hub: &Hub, status: &Mutex<DestStatus>, stop: &AtomicBool) {
    let mut ever_live = false;
    let mut failures = 0u32;
    while !stop.load(Ordering::Relaxed) {
        let result = publish_once(t, key, hub, status, stop, &mut ever_live);
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let why = match result {
            Ok(()) => "the stream server closed the connection".to_string(),
            // Never show the key, whatever the error text holds.
            Err(e) => e.to_string().replace(key, "<stream key>"),
        };
        failures += 1;
        log::warn!("go live: {name}: {why}");
        if !ever_live && failures >= GIVE_UP_AFTER {
            set(status, |s| {
                s.state = DestState::Failed;
                s.error = Some(why);
                s.live_since = None;
            });
            return;
        }
        let wait = backoff(failures);
        set(status, |s| {
            s.state = DestState::Reconnecting;
            s.error = Some(format!("{why} (trying again in {} s)", wait.as_secs()));
            s.reconnects += 1;
            s.live_since = None;
        });
        let until = Instant::now() + wait;
        while Instant::now() < until && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
        set(status, |s| s.state = DestState::Connecting);
    }
    set(status, |s| {
        s.state = DestState::Stopped;
        s.live_since = None;
    });
}

/// One connection: handshake, publish, then forward packets until it drops or `stop`.
fn publish_once(t: &Target, key: &str, hub: &Hub, status: &Mutex<DestStatus>, stop: &AtomicBool, ever_live: &mut bool) -> Result<()> {
    let (mut conn, mut session, mut events) = connect(t, key, stop)?;
    let (sub, rx, dropped) = hub.subscribe();
    let result = forward(&mut conn, &mut session, &mut events, hub, &rx, &dropped, status, stop, ever_live);
    hub.unsubscribe(sub);
    result
}

#[allow(clippy::too_many_arguments)]
fn forward(
    conn: &mut Conn,
    session: &mut ClientSession,
    events: &mut Vec<ClientSessionEvent>,
    hub: &Hub,
    rx: &std::sync::mpsc::Receiver<Arc<Packet>>,
    dropped: &AtomicU64,
    status: &Mutex<DestStatus>,
    stop: &AtomicBool,
    ever_live: &mut bool,
) -> Result<()> {
    let mut base: Option<u32> = None;
    let mut audio_header = false;
    let mut sent: u64 = 0;
    let mut last_status = Instant::now();
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        // Server traffic (acks, pings): read without waiting.
        let input = conn.poll(Duration::from_millis(1))?;
        if !input.is_empty() {
            let r = session.handle_input(&input).map_err(|e| anyhow!("RTMP: {e:?}"))?;
            send_results(conn, r, events)?;
            events.clear();
        }
        let packet = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(p) => p,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        match &*packet {
            Packet::Video { ts, key, data } => {
                if base.is_none() {
                    // The hub only starts a subscriber on a key frame. Send the stream description
                    // and decoder headers first.
                    if !*key {
                        continue;
                    }
                    let headers = hub.headers();
                    let Some(video_header) = headers.video.clone() else { continue };
                    let r = session.publish_metadata(&metadata(hub)).map_err(|e| anyhow!("RTMP metadata: {e:?}"))?;
                    send_results(conn, vec![r], events)?;
                    let r = session.publish_video_data(video_header, RtmpTimestamp::new(0), false).map_err(|e| anyhow!("RTMP video: {e:?}"))?;
                    send_results(conn, vec![r], events)?;
                    if let Some(a) = headers.audio.clone() {
                        let r = session.publish_audio_data(a, RtmpTimestamp::new(0), false).map_err(|e| anyhow!("RTMP audio: {e:?}"))?;
                        send_results(conn, vec![r], events)?;
                        audio_header = true;
                    }
                    base = Some(*ts);
                    *ever_live = true;
                    set(status, |s| {
                        s.state = DestState::Live;
                        s.error = None;
                        s.live_since = Some(Instant::now());
                    });
                }
                let at = ts.saturating_sub(base.unwrap_or(0));
                let r = session.publish_video_data(data.clone(), RtmpTimestamp::new(at), !*key).map_err(|e| anyhow!("RTMP video: {e:?}"))?;
                send_results(conn, vec![r], events)?;
                sent += data.len() as u64;
            }
            Packet::Audio { ts, data } => {
                let Some(b) = base else { continue };
                if *ts < b {
                    continue;
                }
                if !audio_header {
                    let Some(a) = hub.headers().audio.clone() else { continue };
                    let r = session.publish_audio_data(a, RtmpTimestamp::new(ts - b), false).map_err(|e| anyhow!("RTMP audio: {e:?}"))?;
                    send_results(conn, vec![r], events)?;
                    audio_header = true;
                }
                let r = session.publish_audio_data(data.clone(), RtmpTimestamp::new(ts - b), true).map_err(|e| anyhow!("RTMP audio: {e:?}"))?;
                send_results(conn, vec![r], events)?;
                sent += data.len() as u64;
            }
        }
        if last_status.elapsed() >= Duration::from_millis(500) {
            last_status = Instant::now();
            let d = dropped.load(Ordering::Relaxed);
            set(status, |s| {
                s.sent_bytes = sent;
                s.dropped = d;
            });
        }
    }
}

fn metadata(hub: &Hub) -> StreamMetadata {
    let info = hub.info();
    let mut meta = StreamMetadata::new();
    meta.video_width = Some(info.width);
    meta.video_height = Some(info.height);
    meta.video_codec_id = Some(7);
    meta.video_frame_rate = Some(info.fps as f32);
    meta.video_bitrate_kbps = Some(info.video_kbps);
    meta.audio_codec_id = Some(10);
    meta.audio_bitrate_kbps = Some(info.audio_kbps);
    meta.audio_sample_rate = Some(48_000);
    meta.audio_channels = Some(if info.audio_stereo { 2 } else { 1 });
    meta.audio_is_stereo = Some(info.audio_stereo);
    meta.encoder = Some("OpenWX Broadcaster".into());
    meta
}

// ------------------------------------------------------------------- RTMP ---

pub(crate) struct Target {
    tls: bool,
    host: String,
    port: u16,
    app: String,
    tc_url: String,
}

impl Target {
    /// "rtmps://live-api-s.facebook.com:443/rtmp/" → host, port, app "rtmp".
    pub(crate) fn parse(url: &str) -> Result<Self> {
        let (tls, rest) = if let Some(r) = url.strip_prefix("rtmps://") {
            (true, r)
        } else if let Some(r) = url.strip_prefix("rtmp://") {
            (false, r)
        } else {
            return Err(anyhow!("the stream server URL must start with rtmps:// or rtmp://"));
        };
        let (hostport, path) = rest.split_once('/').unwrap_or((rest, ""));
        let (host, port) = match hostport.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse::<u16>().context("stream server port")?),
            None => (hostport.to_string(), if tls { 443 } else { 1935 }),
        };
        let app = path.trim_matches('/').to_string();
        if host.is_empty() || app.is_empty() {
            return Err(anyhow!("the stream server URL looks incomplete (expected e.g. {})", crate::golive::FACEBOOK_URL));
        }
        Ok(Self { tls, host, port, app, tc_url: url.trim_end_matches('/').to_string() })
    }
}

/// TCP or TLS-over-TCP, both blocking with a short read timeout so the send loop can poll.
enum Conn {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Conn {
    fn open(t: &Target) -> Result<Self> {
        let addr = (t.host.as_str(), t.port).to_socket_addrs()?.next().ok_or_else(|| anyhow!("can't find {}", t.host))?;
        let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(10)).with_context(|| format!("can't reach {}", t.host))?;
        tcp.set_nodelay(true)?;
        tcp.set_write_timeout(Some(Duration::from_secs(10)))?;
        if !t.tls {
            return Ok(Conn::Plain(tcp));
        }
        let mut roots = rustls::RootCertStore::empty();
        for cert in rustls_native_certs::load_native_certs().certs {
            let _ = roots.add(cert);
        }
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let name = rustls::pki_types::ServerName::try_from(t.host.clone())?;
        let conn = rustls::ClientConnection::new(Arc::new(config), name)?;
        Ok(Conn::Tls(Box::new(rustls::StreamOwned::new(conn, tcp))))
    }

    fn tcp(&self) -> &TcpStream {
        match self {
            Conn::Plain(s) => s,
            Conn::Tls(s) => s.get_ref(),
        }
    }

    fn send(&mut self, bytes: &[u8]) -> Result<()> {
        match self {
            Conn::Plain(s) => s.write_all(bytes)?,
            Conn::Tls(s) => {
                s.write_all(bytes)?;
                s.flush()?;
            }
        }
        Ok(())
    }

    /// Whatever the server has sent, waiting at most `wait`.
    fn poll(&mut self, wait: Duration) -> Result<Vec<u8>> {
        self.tcp().set_read_timeout(Some(wait.max(Duration::from_millis(1))))?;
        let mut buf = [0u8; 16 * 1024];
        let n = match self {
            Conn::Plain(s) => s.read(&mut buf),
            Conn::Tls(s) => s.read(&mut buf),
        };
        match n {
            Ok(0) => Err(anyhow!("the stream server closed the connection")),
            Ok(n) => Ok(buf[..n].to_vec()),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        }
    }
}

fn send_results(conn: &mut Conn, results: Vec<ClientSessionResult>, events: &mut Vec<ClientSessionEvent>) -> Result<()> {
    for r in results {
        match r {
            ClientSessionResult::OutboundResponse(p) => conn.send(&p.bytes)?,
            ClientSessionResult::RaisedEvent(e) => events.push(e),
            ClientSessionResult::UnhandleableMessageReceived(_) => {}
        }
    }
    Ok(())
}

/// Handshake, connect to the app and publish with the key.
fn connect(t: &Target, key: &str, stop: &AtomicBool) -> Result<(Conn, ClientSession, Vec<ClientSessionEvent>)> {
    let mut conn = Conn::open(t)?;
    let mut hs = Handshake::new(PeerType::Client);
    conn.send(&hs.generate_outbound_p0_and_p1().map_err(|e| anyhow!("handshake: {e:?}"))?)?;
    let deadline = Instant::now() + Duration::from_secs(15);
    let leftover = loop {
        if Instant::now() > deadline || stop.load(Ordering::Relaxed) {
            return Err(anyhow!("the stream server didn't answer the RTMP handshake"));
        }
        let input = conn.poll(Duration::from_millis(200))?;
        if input.is_empty() {
            continue;
        }
        match hs.process_bytes(&input).map_err(|e| anyhow!("handshake: {e:?}"))? {
            HandshakeProcessResult::InProgress { response_bytes } => conn.send(&response_bytes)?,
            HandshakeProcessResult::Completed { response_bytes, remaining_bytes } => {
                conn.send(&response_bytes)?;
                break remaining_bytes;
            }
        }
    };
    let mut config = ClientSessionConfig::new();
    config.tc_url = Some(t.tc_url.clone());
    let (mut session, initial) = ClientSession::new(config).map_err(|e| anyhow!("RTMP session: {e:?}"))?;
    let mut events = Vec::new();
    send_results(&mut conn, initial, &mut events)?;
    let r = session.request_connection(t.app.clone()).map_err(|e| anyhow!("RTMP connect: {e:?}"))?;
    send_results(&mut conn, vec![r], &mut events)?;
    if !leftover.is_empty() {
        let r = session.handle_input(&leftover).map_err(|e| anyhow!("RTMP: {e:?}"))?;
        send_results(&mut conn, r, &mut events)?;
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if Instant::now() > deadline || stop.load(Ordering::Relaxed) {
            return Err(anyhow!("the stream server didn't accept the stream (check the stream key and server URL)"));
        }
        for e in events.drain(..).collect::<Vec<_>>() {
            match e {
                ClientSessionEvent::ConnectionRequestAccepted => {
                    let r = session.request_publishing(key.to_string(), PublishRequestType::Live).map_err(|e| anyhow!("RTMP publish: {e:?}"))?;
                    send_results(&mut conn, vec![r], &mut events)?;
                }
                ClientSessionEvent::ConnectionRequestRejected { description } => return Err(anyhow!("the stream server refused the connection: {description}")),
                ClientSessionEvent::PublishRequestAccepted => return Ok((conn, session, events)),
                _ => {}
            }
        }
        let input = conn.poll(Duration::from_millis(200))?;
        if !input.is_empty() {
            let r = session.handle_input(&input).map_err(|e| anyhow!("RTMP: {e:?}"))?;
            send_results(&mut conn, r, &mut events)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_legacy_addresses() {
        assert_eq!(platform_for("rtmps://live-api-s.facebook.com:443/rtmp/"), "facebook");
        assert_eq!(platform_for("rtmp://a.rtmp.youtube.com/live2"), "youtube");
        assert_eq!(platform_for("rtmp://my.server/live"), "custom");
        let d = from_legacy("rtmps://live-api-s.facebook.com:443/rtmp/", "secret");
        assert_eq!(d.platform, "facebook");
        assert!(d.key.is_empty(), "the key never goes into settings by default");
        assert!(d.id.starts_with("dest-"));
        assert_eq!(preset("nope").id, "custom");
        for p in PRESETS {
            if !p.server.is_empty() {
                Target::parse(p.server).unwrap_or_else(|e| panic!("{}: {e}", p.id));
            }
        }
    }

    #[test]
    fn limits_warn_for_small_platforms_only() {
        let fb = new_destination("facebook");
        let yt = new_destination("youtube");
        assert!(limits_warning(&fb, 2160, 16_000).is_some());
        assert!(limits_warning(&fb, 1080, 4_500).is_none());
        assert!(limits_warning(&yt, 2160, 16_000).is_none());
        assert!(limits_warning(&new_destination("twitch"), 1080, 9_000).is_some());
    }

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(backoff(1).as_secs(), 2);
        assert_eq!(backoff(2).as_secs(), 5);
        assert_eq!(backoff(3).as_secs(), 10);
        assert_eq!(backoff(9).as_secs(), 30);
    }
}
