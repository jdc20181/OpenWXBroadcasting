//! Go Live: stream the Program output straight to Facebook Live (or any RTMP/RTMPS server, e.g.
//! YouTube) with a stream key, without OBS.
//!
//! Picture: the Program bus, H.264 (OpenH264, as recordings use), 1080p, about 4.5 Mbps, a
//! keyframe every 2 seconds. Sound: a silent AAC track only, so no microphone or computer audio
//! is ever sent (platforms require an audio track). Sent with an RTMP client (rml_rtmp) over
//! TLS (rustls) for rtmps:// addresses. The stream key is never written to logs or messages.

use std::{
    io::{ErrorKind, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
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

use crate::program::{Compositor, RecordFrame};

/// Facebook Live's server address (Settings > Output > Stream server URL default).
pub const FACEBOOK_URL: &str = "rtmps://live-api-s.facebook.com:443/rtmp/";
const VIDEO_BPS: u32 = 4_500_000;

/// Where a stream stands (read by the title bar).
#[derive(Clone, Debug, Default)]
pub struct LiveStatus {
    /// Publishing accepted by the server: frames are going out.
    pub live: bool,
    /// Why it stopped, if it stopped on its own.
    pub error: Option<String>,
    pub ended: bool,
}

pub struct LiveStream {
    pub started: Instant,
    pub status: Arc<Mutex<LiveStatus>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LiveStream {
    /// Connect and start sending Program to `url` + `key`.
    pub fn start(compositor: &Compositor, url: &str, key: &str, fps: u32) -> Result<Self> {
        let key = key.trim().to_string();
        if key.is_empty() {
            return Err(anyhow!("add your stream key in Settings > Output first"));
        }
        let target = Target::parse(url.trim())?;
        let (tx, rx) = mpsc::sync_channel::<RecordFrame>(4);
        let status = Arc::new(Mutex::new(LiveStatus::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (st, sp) = (status.clone(), stop.clone());
        let fps = fps.clamp(15, 60);
        let handle = std::thread::Builder::new()
            .name("go-live".into())
            .spawn(move || {
                let result = run(&target, &key, fps, rx, &st, &sp);
                if let Ok(mut s) = st.lock() {
                    s.live = false;
                    s.ended = true;
                    if let Err(e) = result {
                        if !sp.load(Ordering::Relaxed) {
                            // Never show the key, whatever the error text holds.
                            s.error = Some(e.to_string().replace(&key, "<stream key>"));
                        }
                    }
                }
            })
            .context("start the stream")?;
        compositor.set_streamer(Some(tx));
        Ok(Self { started: Instant::now(), status, stop, handle: Some(handle) })
    }

    /// Stop streaming (the server ends the live video a short while later).
    pub fn stop(mut self, compositor: &Compositor) {
        self.stop.store(true, Ordering::Relaxed);
        compositor.set_streamer(None);
        if let Some(h) = self.handle.take() {
            // The sender thread notices within a frame; don't hold the UI if the network hangs.
            std::thread::spawn(move || {
                let _ = h.join();
            });
        }
    }

    pub fn status(&self) -> LiveStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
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

struct Target {
    tls: bool,
    host: String,
    port: u16,
    app: String,
    tc_url: String,
}

impl Target {
    /// "rtmps://live-api-s.facebook.com:443/rtmp/" → host, port, app "rtmp".
    fn parse(url: &str) -> Result<Self> {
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
            return Err(anyhow!("the stream server URL looks incomplete (expected e.g. {FACEBOOK_URL})"));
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

fn run(t: &Target, key: &str, fps: u32, rx: Receiver<RecordFrame>, status: &Mutex<LiveStatus>, stop: &AtomicBool) -> Result<()> {
    let mut conn = Conn::open(t)?;

    // RTMP handshake.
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

    // Connect to the app, then ask to publish with the key.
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
    let mut publishing = false;
    while !publishing {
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
                ClientSessionEvent::PublishRequestAccepted => publishing = true,
                _ => {}
            }
        }
        if publishing {
            break;
        }
        let input = conn.poll(Duration::from_millis(200))?;
        if !input.is_empty() {
            let r = session.handle_input(&input).map_err(|e| anyhow!("RTMP: {e:?}"))?;
            send_results(&mut conn, r, &mut events)?;
        }
    }

    // Stream music: Windows' AAC encoder (stereo) carries the music, or silence while the music
    // is off, so the On-Air controls can switch it any time. Without the encoder: the silent
    // mono track as before.
    let mut music = match crate::stream_music::AacEncoder::new() {
        Ok(enc) => Some((enc, crate::stream_music::Player::default())),
        Err(e) => {
            log::warn!("go live: AAC encoder unavailable, silent audio only ({e})");
            None
        }
    };
    let mut meta = StreamMetadata::new();
    meta.video_width = Some(crate::config::FRAME_W);
    meta.video_height = Some(crate::config::FRAME_H);
    meta.video_codec_id = Some(7);
    meta.video_frame_rate = Some(fps as f32);
    meta.video_bitrate_kbps = Some(VIDEO_BPS / 1000);
    meta.audio_codec_id = Some(10);
    meta.audio_bitrate_kbps = Some(if music.is_some() { 128 } else { 32 });
    meta.audio_sample_rate = Some(48_000);
    meta.audio_channels = Some(if music.is_some() { 2 } else { 1 });
    meta.audio_is_stereo = Some(music.is_some());
    meta.encoder = Some("OpenWX Broadcasting".into());
    let r = session.publish_metadata(&meta).map_err(|e| anyhow!("RTMP metadata: {e:?}"))?;
    send_results(&mut conn, vec![r], &mut events)?;
    if let Ok(mut s) = status.lock() {
        s.live = true;
    }
    log::info!("go live: publishing to {} ({}x{} @ {fps} fps, silent audio)", t.tc_url, crate::config::FRAME_W, crate::config::FRAME_H);

    // Encoder.
    use openh264::{
        encoder::{BitRate, Encoder, EncoderConfig, FrameRate},
        formats::{RgbaSliceU8, YUVBuffer},
        OpenH264API,
    };
    let enc_config = EncoderConfig::new().bitrate(BitRate::from_bps(VIDEO_BPS)).max_frame_rate(FrameRate::from_hz(fps as f32));
    let mut encoder = Encoder::with_api_config(OpenH264API::from_source(), enc_config).map_err(|e| anyhow!("H.264 encoder: {e}"))?;

    // Silent mono AAC-LC, 48 kHz: AudioSpecificConfig and one silent raw frame (1024 samples).
    const AAC_CONFIG: [u8; 2] = [0x11, 0x88];
    const AAC_SILENT: [u8; 6] = [0x21, 0x10, 0x04, 0x60, 0x8C, 0x1C];
    let audio_frame_ms = 1024.0 * 1000.0 / 48_000.0;

    let started = Instant::now();
    let frame_time = Duration::from_secs_f64(1.0 / fps as f64);
    let mut next = Instant::now();
    let mut latest: Option<RecordFrame> = None;
    let mut sent_header = false;
    let mut audio_header = false;
    let mut audio_ms = 0.0f64;
    let mut audio_out_ms = 0.0f64;
    let mut last_key = Instant::now() - Duration::from_secs(10);

    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        // Newest Program picture (Program only sends changes; a still picture repeats here).
        let wait = next.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(f) => {
                latest = Some(f);
                while let Ok(f) = rx.try_recv() {
                    latest = Some(f);
                }
                if Instant::now() < next {
                    continue;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        next += frame_time;
        if Instant::now() > next + frame_time * 4 {
            // Fell behind (slow PC): skip ahead instead of bursting.
            next = Instant::now() + frame_time;
        }
        let Some(frame) = latest.as_ref() else { continue };
        let ts = started.elapsed().as_millis() as u32;

        // Server traffic (acks, pings): read without waiting.
        let input = conn.poll(Duration::from_millis(1))?;
        if !input.is_empty() {
            let r = session.handle_input(&input).map_err(|e| anyhow!("RTMP: {e:?}"))?;
            send_results(&mut conn, r, &mut events)?;
            events.clear();
        }

        if last_key.elapsed() >= Duration::from_secs(2) {
            encoder.force_intra_frame();
            last_key = Instant::now();
        }
        let yuv = YUVBuffer::from_rgb8_source(RgbaSliceU8::new(&frame.rgba, (frame.width as usize, frame.height as usize)));
        let annex_b = encoder.encode(&yuv).map_err(|e| anyhow!("encode frame: {e}"))?.to_vec();
        let (mut sps, mut pps, mut nalus, mut key_frame) = (None, None, Vec::new(), false);
        for nal in openh264::nal_units(&annex_b) {
            let nal = strip_start_code(nal);
            if nal.is_empty() {
                continue;
            }
            match nal[0] & 0x1F {
                7 => sps = Some(nal.to_vec()),
                8 => pps = Some(nal.to_vec()),
                kind => {
                    key_frame |= kind == 5;
                    nalus.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                    nalus.extend_from_slice(nal);
                }
            }
        }
        if let (Some(sps), Some(pps)) = (&sps, &pps) {
            if !sent_header && sps.len() >= 4 {
                // AVCDecoderConfigurationRecord.
                let mut body = vec![0x17, 0x00, 0, 0, 0, 0x01, sps[1], sps[2], sps[3], 0xFF, 0xE1];
                body.extend_from_slice(&(sps.len() as u16).to_be_bytes());
                body.extend_from_slice(sps);
                body.push(0x01);
                body.extend_from_slice(&(pps.len() as u16).to_be_bytes());
                body.extend_from_slice(pps);
                let r = session.publish_video_data(Bytes::from(body), RtmpTimestamp::new(ts), false).map_err(|e| anyhow!("RTMP video: {e:?}"))?;
                send_results(&mut conn, vec![r], &mut events)?;
                sent_header = true;
            }
        }
        if !sent_header || nalus.is_empty() {
            continue;
        }
        let mut body = vec![if key_frame { 0x17 } else { 0x27 }, 0x01, 0, 0, 0];
        body.extend_from_slice(&nalus);
        let r = session.publish_video_data(Bytes::from(body), RtmpTimestamp::new(ts), !key_frame).map_err(|e| anyhow!("RTMP video: {e:?}"))?;
        send_results(&mut conn, vec![r], &mut events)?;

        // Audio up to the video's time: music (or silence) through the encoder, else the silent
        // mono track.
        let config = if music.is_some() { crate::stream_music::AAC_STEREO_CONFIG } else { AAC_CONFIG };
        if !audio_header {
            let r = session.publish_audio_data(Bytes::from(vec![0xAF, 0x00, config[0], config[1]]), RtmpTimestamp::new(ts), false).map_err(|e| anyhow!("RTMP audio: {e:?}"))?;
            send_results(&mut conn, vec![r], &mut events)?;
            audio_header = true;
            audio_ms = ts as f64;
            audio_out_ms = audio_ms;
        }
        if let Some((enc, player)) = music.as_mut() {
            while audio_ms <= ts as f64 {
                let frames = enc.encode(&player.next_block()).map_err(|e| anyhow!("AAC encoder: {e}"))?;
                for frame in frames {
                    let mut body = vec![0xAF, 0x01];
                    body.extend_from_slice(&frame);
                    let r = session.publish_audio_data(Bytes::from(body), RtmpTimestamp::new(audio_out_ms as u32), true).map_err(|e| anyhow!("RTMP audio: {e:?}"))?;
                    send_results(&mut conn, vec![r], &mut events)?;
                    audio_out_ms += audio_frame_ms;
                }
                audio_ms += audio_frame_ms;
            }
            continue;
        }
        while audio_ms <= ts as f64 {
            let mut body = vec![0xAF, 0x01];
            body.extend_from_slice(&AAC_SILENT);
            let r = session.publish_audio_data(Bytes::from(body), RtmpTimestamp::new(audio_ms as u32), true).map_err(|e| anyhow!("RTMP audio: {e:?}"))?;
            send_results(&mut conn, vec![r], &mut events)?;
            audio_ms += audio_frame_ms;
        }
    }
}

fn strip_start_code(nal: &[u8]) -> &[u8] {
    if nal.starts_with(&[0, 0, 0, 1]) {
        &nal[4..]
    } else if nal.starts_with(&[0, 0, 1]) {
        &nal[3..]
    } else {
        nal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn parses_facebook_and_youtube_addresses() {
        let fb = Target::parse(FACEBOOK_URL).unwrap();
        assert!(fb.tls);
        assert_eq!((fb.host.as_str(), fb.port, fb.app.as_str()), ("live-api-s.facebook.com", 443, "rtmp"));
        assert_eq!(fb.tc_url, "rtmps://live-api-s.facebook.com:443/rtmp");
        let yt = Target::parse("rtmp://a.rtmp.youtube.com/live2").unwrap();
        assert!(!yt.tls);
        assert_eq!((yt.port, yt.app.as_str()), (1935, "live2"));
        assert!(Target::parse("https://example.com/x").is_err());
    }

    /// Live check (run with --ignored): TLS, RTMP handshake and connect against Facebook's ingest
    /// with a fake key. Facebook must refuse the key; nothing goes live.
    #[test]
    #[ignore]
    fn facebook_ingest_handshake_with_fake_key() {
        let t = Target::parse(FACEBOOK_URL).unwrap();
        let (_tx, rx) = mpsc::sync_channel::<RecordFrame>(1);
        let status = Mutex::new(LiveStatus::default());
        let stop = AtomicBool::new(false);
        let r = run(&t, "FB-0000000000000000-0-INVALIDTESTKEY", 30, rx, &status, &stop);
        let msg = format!("{r:?}");
        println!("result: {msg}");
        // Reached the RTMP layer (not a DNS/TLS/handshake failure).
        assert!(!msg.contains("can't reach") && !msg.contains("handshake") && !msg.contains("certificate"), "{msg}");
    }
}
