//! The Go Live encoder and its hub (CWXB-206): Program is scaled to the output size and encoded
//! ONCE (picture + sound), and every destination's sender gets the same packets.
//!
//! A sender that can't keep up (slow upload to one platform) has packets skipped for it only, and
//! picks up again at the next key frame, so the others never wait for it. A sender that joins or
//! reconnects starts at a key frame too.

use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use anyhow::{anyhow, Result};
use bytes::Bytes;

use crate::program::RecordFrame;
use crate::video_encode::{avc_config, scale_rgba, video_bps, VideoEncoder};

/// One encoded piece of the stream, timed in ms from the encoder's start.
#[derive(Debug)]
pub enum Packet {
    /// FLV video tag body (frame type + AVC NALU packet).
    Video { ts: u32, key: bool, data: Bytes },
    /// FLV audio tag body (AAC raw frame).
    Audio { ts: u32, data: Bytes },
}

/// What the stream is, for the metadata each destination gets.
#[derive(Clone, Copy, Debug, Default)]
pub struct StreamInfo {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_kbps: u32,
    pub audio_kbps: u32,
    pub audio_stereo: bool,
}

/// Decoder headers (FLV sequence headers), sent first on every new connection.
#[derive(Clone, Debug, Default)]
pub struct Headers {
    pub video: Option<Bytes>,
    pub audio: Option<Bytes>,
}

struct Sub {
    id: u64,
    tx: SyncSender<Arc<Packet>>,
    /// Skip everything until the next key frame (new, or fell behind).
    waiting_key: bool,
    dropped: Arc<AtomicU64>,
}

/// Packets queued per destination before it counts as falling behind (about 4 s at 30 fps).
const QUEUE: usize = 240;

pub struct Hub {
    info: Mutex<StreamInfo>,
    headers: Mutex<Headers>,
    subs: Mutex<Vec<Sub>>,
    next_id: AtomicU64,
    /// A sender is waiting for a key frame: the encoder makes one soon.
    want_key: AtomicBool,
}

impl Default for Hub {
    fn default() -> Self {
        Self {
            info: Mutex::new(StreamInfo::default()),
            headers: Mutex::new(Headers::default()),
            subs: Mutex::new(Vec::new()),
            next_id: AtomicU64::new(1),
            want_key: AtomicBool::new(false),
        }
    }
}

impl Hub {
    pub fn info(&self) -> StreamInfo {
        self.info.lock().map(|i| *i).unwrap_or_default()
    }

    pub fn set_info(&self, info: StreamInfo) {
        if let Ok(mut i) = self.info.lock() {
            *i = info;
        }
    }

    pub fn headers(&self) -> Headers {
        self.headers.lock().map(|h| h.clone()).unwrap_or_default()
    }

    pub fn set_video_header(&self, body: Bytes) {
        if let Ok(mut h) = self.headers.lock() {
            h.video = Some(body);
        }
    }

    pub fn set_audio_header(&self, body: Bytes) {
        if let Ok(mut h) = self.headers.lock() {
            h.audio = Some(body);
        }
    }

    /// A new receiver; it starts at the next key frame. Returns its id and drop counter.
    pub fn subscribe(&self) -> (u64, Receiver<Arc<Packet>>, Arc<AtomicU64>) {
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let dropped = Arc::new(AtomicU64::new(0));
        if let Ok(mut subs) = self.subs.lock() {
            subs.push(Sub { id, tx, waiting_key: true, dropped: dropped.clone() });
        }
        self.want_key.store(true, Ordering::Relaxed);
        (id, rx, dropped)
    }

    pub fn unsubscribe(&self, id: u64) {
        if let Ok(mut subs) = self.subs.lock() {
            subs.retain(|s| s.id != id);
        }
    }

    pub fn subscribers(&self) -> usize {
        self.subs.lock().map(|s| s.len()).unwrap_or(0)
    }

    /// True once (then false) when a subscriber asked for a key frame.
    pub fn take_key_request(&self) -> bool {
        self.want_key.swap(false, Ordering::Relaxed)
    }

    /// Hands one packet to every subscriber without ever waiting on any of them.
    pub fn publish(&self, packet: Packet) {
        let key = matches!(packet, Packet::Video { key: true, .. });
        let packet = Arc::new(packet);
        let Ok(mut subs) = self.subs.lock() else { return };
        let mut ask_key = false;
        subs.retain_mut(|s| {
            if s.waiting_key {
                if !key {
                    ask_key = true;
                    return true;
                }
                s.waiting_key = false;
            }
            match s.tx.try_send(packet.clone()) {
                Ok(()) => true,
                Err(TrySendError::Full(_)) => {
                    // This destination's upload is behind: skip to the next key frame for it.
                    s.waiting_key = true;
                    s.dropped.fetch_add(1, Ordering::Relaxed);
                    ask_key = true;
                    true
                }
                Err(TrySendError::Disconnected(_)) => false,
            }
        });
        if ask_key {
            self.want_key.store(true, Ordering::Relaxed);
        }
    }
}

// --------------------------------------------------------------- encoder ---

/// Silent mono AAC-LC, 48 kHz: AudioSpecificConfig and one silent raw frame (1024 samples).
const AAC_MONO_CONFIG: [u8; 2] = [0x11, 0x88];
const AAC_SILENT: [u8; 6] = [0x21, 0x10, 0x04, 0x60, 0x8C, 0x1C];

pub struct EncoderOptions {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// "auto", "hardware" or "software".
    pub encoder: String,
}

/// Runs on its own thread until `stop` or until Program stops sending frames. Returns the
/// encoder's name when it started ("Graphics card" / "CPU (OpenH264)") through `started`.
pub fn run_encoder(opts: EncoderOptions, rx: Receiver<RecordFrame>, hub: &Hub, stop: &AtomicBool, started: &Mutex<Option<Result<&'static str, String>>>) -> Result<()> {
    let (w, h, fps) = (opts.width, opts.height, opts.fps.clamp(15, 60));
    let bps = video_bps(w, h, fps);
    let mut encoder = match VideoEncoder::new(&opts.encoder, w, h, fps, bps) {
        Ok(e) => e,
        Err(e) => {
            if let Ok(mut s) = started.lock() {
                *s = Some(Err(e.to_string()));
            }
            return Err(e);
        }
    };
    // Stream music: Windows' AAC encoder (stereo) carries the music, or silence while the music
    // is off. Without the encoder: a silent mono track (platforms require audio).
    let mut music = match crate::stream_music::AacEncoder::new() {
        Ok(enc) => Some((enc, crate::stream_music::Player::default())),
        Err(e) => {
            log::warn!("go live: AAC encoder unavailable, silent audio only ({e})");
            None
        }
    };
    hub.set_info(crate::stream_out::StreamInfo { width: w, height: h, fps, video_kbps: bps / 1000, audio_kbps: if music.is_some() { 128 } else { 32 }, audio_stereo: music.is_some() });
    let config = if music.is_some() { crate::stream_music::AAC_STEREO_CONFIG } else { AAC_MONO_CONFIG };
    hub.set_audio_header(Bytes::from(vec![0xAF, 0x00, config[0], config[1]]));
    let label = encoder.label();
    if let Ok(mut s) = started.lock() {
        *s = Some(Ok(label));
    }
    log::info!("go live: encoding {w}x{h} @ {fps} fps, {:.1} Mbps, {label}", bps as f32 / 1e6);

    let audio_frame_ms = 1024.0 * 1000.0 / 48_000.0;
    let t0 = Instant::now();
    let frame_time = Duration::from_secs_f64(1.0 / fps as f64);
    let mut next = Instant::now();
    let mut latest: Option<RecordFrame> = None;
    let mut audio_ms = 0.0f64;
    let mut audio_out_ms = 0.0f64;
    let mut last_key = Instant::now() - Duration::from_secs(10);
    let mut last_forced = Instant::now() - Duration::from_secs(10);
    let mut have_header = false;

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
        let ts = t0.elapsed().as_millis() as u32;

        // A key frame every 2 s, and sooner when a destination (re)joins (at most once a second).
        let mut force_key = last_key.elapsed() >= Duration::from_secs(2);
        if hub.take_key_request() && last_forced.elapsed() >= Duration::from_secs(1) {
            force_key = true;
            last_forced = Instant::now();
        }
        let picture = scale_rgba(&frame.rgba, frame.width, frame.height, w, h)?;
        for f in encoder.encode(&picture, w, h, force_key)? {
            if let (Some(sps), Some(pps)) = (&f.sps, &f.pps) {
                if sps.len() >= 4 && !have_header {
                    let mut body = vec![0x17, 0x00, 0, 0, 0];
                    body.extend_from_slice(&avc_config(sps, pps));
                    hub.set_video_header(Bytes::from(body));
                    have_header = true;
                }
            }
            if !have_header || f.avcc.is_empty() {
                continue;
            }
            if f.key {
                last_key = Instant::now();
            }
            let mut body = vec![if f.key { 0x17 } else { 0x27 }, 0x01, 0, 0, 0];
            body.extend_from_slice(&f.avcc);
            hub.publish(Packet::Video { ts, key: f.key, data: Bytes::from(body) });
        }

        // Audio up to the video's time: music (or silence) through the encoder, else the silent
        // mono track.
        if let Some((enc, player)) = music.as_mut() {
            while audio_ms <= ts as f64 {
                let frames = enc.encode(&player.next_block()).map_err(|e| anyhow!("AAC encoder: {e}"))?;
                for aac in frames {
                    let mut body = vec![0xAF, 0x01];
                    body.extend_from_slice(&aac);
                    hub.publish(Packet::Audio { ts: audio_out_ms as u32, data: Bytes::from(body) });
                    audio_out_ms += audio_frame_ms;
                }
                audio_ms += audio_frame_ms;
            }
        } else {
            while audio_ms <= ts as f64 {
                let mut body = vec![0xAF, 0x01];
                body.extend_from_slice(&AAC_SILENT);
                hub.publish(Packet::Audio { ts: audio_ms as u32, data: Bytes::from(body) });
                audio_ms += audio_frame_ms;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(ts: u32, key: bool) -> Packet {
        Packet::Video { ts, key, data: Bytes::from_static(&[1, 2, 3]) }
    }

    #[test]
    fn new_subscribers_start_at_a_key_frame() {
        let hub = Hub::default();
        let (_, rx, _) = hub.subscribe();
        assert!(hub.take_key_request(), "joining asks for a key frame");
        hub.publish(video(0, false));
        hub.publish(Packet::Audio { ts: 0, data: Bytes::new() });
        assert!(rx.try_recv().is_err(), "nothing before the first key frame");
        hub.publish(video(33, true));
        hub.publish(video(66, false));
        assert!(matches!(&*rx.try_recv().unwrap(), Packet::Video { key: true, .. }));
        assert!(matches!(&*rx.try_recv().unwrap(), Packet::Video { key: false, .. }));
    }

    #[test]
    fn a_slow_destination_never_holds_up_the_others() {
        let hub = Hub::default();
        let (_, slow, slow_dropped) = hub.subscribe();
        let (_, fast, _) = hub.subscribe();
        hub.publish(video(0, true));
        let mut got_fast = 0;
        for i in 1..(QUEUE as u32 * 2) {
            hub.publish(video(i, false));
            while fast.try_recv().is_ok() {
                got_fast += 1;
            }
        }
        assert!(got_fast >= QUEUE * 2 - 2, "the fast destination got everything ({got_fast})");
        assert!(slow_dropped.load(Ordering::Relaxed) > 0, "the slow one skipped");
        // The slow one drains, then resumes at the next key frame only.
        while slow.try_recv().is_ok() {}
        hub.publish(video(9_000, false));
        assert!(slow.try_recv().is_err());
        hub.publish(video(9_033, true));
        assert!(matches!(&*slow.try_recv().unwrap(), Packet::Video { key: true, .. }));
    }

    #[test]
    fn gone_subscribers_are_removed() {
        let hub = Hub::default();
        let (_, rx, _) = hub.subscribe();
        drop(rx);
        hub.publish(video(0, true));
        assert_eq!(hub.subscribers(), 0);
    }
}
