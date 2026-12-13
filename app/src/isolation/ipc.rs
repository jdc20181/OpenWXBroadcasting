//! Versioned messages between the studio and the on-air process (CWXB-219): one JSON object per
//! line over a loopback TCP connection that only accepts the random token from the rendezvous
//! file. Pictures never go through here (see `shm`). Stream keys do, on this machine only, and
//! are never logged.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};

/// Bumped whenever a message changes shape; both sides must match.
pub const IPC_VERSION: u32 = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DestSpec {
    pub dest: crate::config::StreamDestination,
    /// The stream key (secret).
    pub key: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum ToChild {
    Hello { version: u32, token: String },
    StartStream { width: u32, height: u32, fps: u32, encoder: String, dests: Vec<DestSpec>, hold_secs: u64 },
    StopStream,
    /// `format`: "mp4" or "gif".
    StartRecording { path: String, format: String, fps: u32, width: u32, height: u32, encoder: String },
    StopRecording,
    /// Stream music controls (the music plays inside the stream, so it follows the stream).
    Music { on: bool, playing: bool, volume: f32, folder: String, shuffle: bool, skip: u64 },
    /// Stage 2: the Program state to draw (sent whenever it changes).
    Program { wire: Box<super::program_wire::ProgramWire> },
    /// Stage 2: the studio's settings (JSON), sent when they change.
    Settings { json: String },
    /// Stage 2: new weather data is in the run folder.
    Data { manifest: super::program_wire::DataManifest },
    /// Stage 2: open or close the Program output window (it belongs to the on-air process).
    OutputWindow { open: bool, on_top: bool },
    Ping,
    Shutdown,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct DestLite {
    pub id: String,
    pub name: String,
    pub platform: String,
    /// "Connecting", "Live", "Reconnecting", "Failed", "Stopped".
    pub state: String,
    pub error: Option<String>,
    pub reconnects: u32,
    pub dropped: u64,
    pub sent_bytes: u64,
    pub live_secs: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct StreamState {
    pub live: bool,
    pub ended: bool,
    pub error: Option<String>,
    pub encoder: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_kbps: u32,
    pub dests: Vec<DestLite>,
    pub started_secs_ago: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum ToMain {
    Welcome { version: u32, pid: u32 },
    /// Sent every second, and at once after a change. `music_now`: the track playing.
    Status {
        stream: Option<StreamState>,
        recording: Option<String>,
        #[serde(default)]
        music_now: String,
        /// Stage 2: the on-air process draws Program itself (the studio stops sending frames).
        #[serde(default)]
        program_ready: bool,
        #[serde(default)]
        output_open: bool,
        /// Frames per second the on-air compositor makes, and its working set in MB.
        #[serde(default)]
        program_fps: f32,
        #[serde(default)]
        memory_mb: u32,
    },
    /// A key pressed in the Program window: "next", "prev", "black".
    OutputKey { action: String },
    /// A click on the Program window, in frame pixels (hotspots on the graphic on air).
    OutputClick { x: f32, y: f32 },
    /// The operator closed the Program window.
    OutputClosed,
    StreamFailed { error: String },
    RecordingDone { path: Option<String>, error: Option<String> },
    Pong,
}

pub fn send<T: Serialize>(w: &mut TcpStream, msg: &T) -> Result<()> {
    let mut line = serde_json::to_vec(msg)?;
    line.push(b'\n');
    w.write_all(&line)?;
    w.flush()?;
    Ok(())
}

/// Reads one message; Ok(None) on a clean close.
pub fn recv<T: for<'de> Deserialize<'de>>(r: &mut BufReader<TcpStream>) -> Result<Option<T>> {
    let mut line = String::new();
    if r.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    serde_json::from_str(line.trim_end()).map(Some).map_err(|e| anyhow!("bad message: {e}"))
}

impl DestLite {
    pub fn from_status(s: &crate::stream_dest::DestStatus) -> Self {
        Self {
            id: s.id.clone(),
            name: s.name.clone(),
            platform: s.platform.clone(),
            state: s.label().to_string(),
            error: s.error.clone(),
            reconnects: s.reconnects,
            dropped: s.dropped,
            sent_bytes: s.sent_bytes,
            live_secs: s.live_since.map(|t| t.elapsed().as_secs()).unwrap_or(0),
        }
    }

    /// Back to the studio's status type (for the destinations list).
    pub fn to_status(&self) -> crate::stream_dest::DestStatus {
        use crate::stream_dest::DestState::*;
        let state = match self.state.as_str() {
            "Live" => Live,
            "Reconnecting" => Reconnecting,
            "Failed" => Failed,
            "Stopped" => Stopped,
            _ => Connecting,
        };
        crate::stream_dest::DestStatus {
            id: self.id.clone(),
            name: self.name.clone(),
            platform: self.platform.clone(),
            state,
            error: self.error.clone(),
            reconnects: self.reconnects,
            dropped: self.dropped,
            sent_bytes: self.sent_bytes,
            live_since: (state == Live).then(|| std::time::Instant::now().checked_sub(std::time::Duration::from_secs(self.live_secs)).unwrap_or_else(std::time::Instant::now)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip_as_tagged_json() {
        let m = ToChild::StartRecording { path: "x.mp4".into(), format: "mp4".into(), fps: 30, width: 1920, height: 1080, encoder: "auto".into() };
        let json = serde_json::to_string(&m).unwrap();
        assert!(json.starts_with("{\"t\":\"StartRecording\""), "{json}");
        let back: ToChild = serde_json::from_str(&json).unwrap();
        assert!(matches!(back, ToChild::StartRecording { fps: 30, .. }));
        let s = ToMain::Status { stream: Some(StreamState { live: true, ..Default::default() }), recording: None, music_now: String::new(), program_ready: true, output_open: false, program_fps: 30.0, memory_mb: 300 };
        let back: ToMain = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(matches!(back, ToMain::Status { stream: Some(StreamState { live: true, .. }), .. }));
        let d = DestLite { state: "Live".into(), live_secs: 60, ..Default::default() };
        assert_eq!(d.to_status().state, crate::stream_dest::DestState::Live);
    }
}
