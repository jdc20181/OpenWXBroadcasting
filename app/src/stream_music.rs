//! Background music for the built-in Go Live stream. Off by default.
//!
//! Tracks come from a folder (Settings `golive_music_folder`, or the library's Media folder when
//! empty): mp3 / wav / flac / ogg / m4a, looped, optionally shuffled. They are decoded here, in
//! the stream thread (rodio's decoder, pure Rust via symphonia), mixed at the On-Air volume and
//! encoded into the stream's AAC track. Nothing is sent to an audio device, so the music never
//! plays through the PC speakers, and no microphone or system audio is ever captured.
//! The On-Air tab controls (on/off, play/pause, next, volume) write [`control`]; the stream
//! thread reads it every audio block, so changes are heard on the stream at once.

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

pub const RATE: u32 = 48_000;
/// AAC frame: 1024 samples per channel.
pub const FRAME: usize = 1024;

/// Live controls shared by the UI and the stream thread.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub on: bool,
    pub playing: bool,
    pub volume: f32,
    pub folder: PathBuf,
    pub shuffle: bool,
    /// Bumped by "Next"; the stream thread skips when it changes.
    pub skip: u64,
    /// What is playing now (file name), written by the stream thread.
    pub now_playing: String,
}

impl Default for Control {
    fn default() -> Self {
        Self { on: false, playing: true, volume: 0.5, folder: PathBuf::new(), shuffle: true, skip: 0, now_playing: String::new() }
    }
}

fn cell() -> &'static Mutex<Control> {
    static C: OnceLock<Mutex<Control>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(Control::default()))
}

pub fn control() -> Control {
    cell().lock().map(|c| c.clone()).unwrap_or_default()
}

pub fn update(f: impl FnOnce(&mut Control)) {
    if let Ok(mut c) = cell().lock() {
        f(&mut c);
    }
}

/// Copy the saved settings into the live controls (start-up and Settings changes).
pub fn apply_settings(settings: &crate::config::Settings) {
    update(|c| {
        c.on = settings.golive_music;
        c.volume = settings.golive_music_volume.clamp(0.0, 1.0);
        c.shuffle = settings.golive_music_shuffle;
        c.folder = music_folder(&settings.golive_music_folder);
    });
}

pub fn music_folder(setting: &str) -> PathBuf {
    if setting.trim().is_empty() { crate::config::LibraryPaths::get().media.clone() } else { PathBuf::from(setting.trim()) }
}

pub fn is_music(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
        Some("mp3" | "wav" | "flac" | "ogg" | "m4a")
    )
}

/// The tracks in `folder`, sorted by name.
pub fn scan(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file() && is_music(p)).collect();
    files.sort();
    files
}

/// Play order: name order, or a shuffle (Fisher-Yates with a small xorshift, seeded) that never
/// repeats a track within one pass.
pub fn order(count: usize, shuffle: bool, seed: u64) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..count).collect();
    if shuffle && count > 1 {
        let mut s = seed | 1;
        for i in (1..count).rev() {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            idx.swap(i, (s % (i as u64 + 1)) as usize);
        }
    }
    idx
}

/// Scale interleaved samples by the volume (0..1, squared for a natural fader) and clip.
pub fn mix_volume(samples: &mut [f32], volume: f32) {
    let gain = volume.clamp(0.0, 1.0).powi(2);
    for s in samples {
        *s = (*s * gain).clamp(-1.0, 1.0);
    }
}

/// One decoded track, streamed and resampled to 48 kHz stereo on the fly.
struct Track {
    source: Box<dyn Iterator<Item = f32> + Send>,
    channels: usize,
    ratio: f64,
    pos: f64,
    prev: [f32; 2],
    next: [f32; 2],
    ended: bool,
}

impl Track {
    fn open(path: &Path) -> Option<Self> {
        use rodio::Source;
        let file = std::fs::File::open(path).ok()?;
        let decoder = rodio::Decoder::try_from(file).ok()?;
        let channels = usize::from(u16::from(decoder.channels())).max(1);
        let rate = u32::from(decoder.sample_rate()).max(1);
        let mut t = Self { source: Box::new(decoder), channels, ratio: f64::from(rate) / f64::from(RATE), pos: 0.0, prev: [0.0; 2], next: [0.0; 2], ended: false };
        t.prev = t.read_frame()?;
        t.next = t.read_frame().unwrap_or(t.prev);
        Some(t)
    }

    fn read_frame(&mut self) -> Option<[f32; 2]> {
        let first = self.source.next()?;
        let second = if self.channels >= 2 { self.source.next().unwrap_or(first) } else { first };
        for _ in 2..self.channels {
            self.source.next();
        }
        Some([first, second])
    }

    /// Fill `out` (interleaved stereo) and return how many frames were written.
    fn fill(&mut self, out: &mut [f32]) -> usize {
        let frames = out.len() / 2;
        for i in 0..frames {
            if self.ended {
                return i;
            }
            let t = self.pos as f32;
            out[i * 2] = self.prev[0] + (self.next[0] - self.prev[0]) * t;
            out[i * 2 + 1] = self.prev[1] + (self.next[1] - self.prev[1]) * t;
            self.pos += self.ratio;
            while self.pos >= 1.0 {
                self.pos -= 1.0;
                self.prev = self.next;
                match self.read_frame() {
                    Some(f) => self.next = f,
                    None => {
                        self.ended = true;
                        break;
                    }
                }
            }
        }
        frames
    }
}

/// The stream thread's music source: the playlist and the current track.
#[derive(Default)]
pub struct Player {
    tracks: Vec<PathBuf>,
    order: Vec<usize>,
    at: usize,
    current: Option<Track>,
    folder: PathBuf,
    shuffle: bool,
    skip: u64,
    passes: u64,
}

impl Player {
    /// The next AAC frame's worth of PCM (interleaved stereo i16, FRAME frames): music at the
    /// live volume, or silence when the music is off or paused.
    pub fn next_block(&mut self) -> Vec<i16> {
        let c = control();
        let mut block = vec![0f32; FRAME * 2];
        if c.on && c.playing {
            if c.folder != self.folder || c.shuffle != self.shuffle || self.tracks.is_empty() && self.passes % 512 == 0 {
                self.reload(&c);
            }
            if c.skip != self.skip {
                self.skip = c.skip;
                self.current = None;
                self.advance();
            }
            let mut filled = 0;
            let mut tries = 0;
            while filled < FRAME && !self.tracks.is_empty() && tries < self.tracks.len() + 2 {
                if self.current.is_none() && !self.start_track() {
                    tries += 1;
                    self.advance();
                    continue;
                }
                let n = self.current.as_mut().map_or(0, |t| t.fill(&mut block[filled * 2..]));
                filled += n;
                if filled < FRAME {
                    self.current = None;
                    self.advance();
                    tries += 1;
                }
            }
            mix_volume(&mut block, c.volume);
        }
        self.passes += 1;
        block.iter().map(|s| (s * 32767.0) as i16).collect()
    }

    fn reload(&mut self, c: &Control) {
        self.folder = c.folder.clone();
        self.shuffle = c.shuffle;
        self.tracks = scan(&self.folder);
        self.order = order(self.tracks.len(), self.shuffle, seed());
        self.at = 0;
        self.current = None;
    }

    fn advance(&mut self) {
        if self.order.is_empty() {
            return;
        }
        self.at += 1;
        if self.at >= self.order.len() {
            // Loop: a fresh order each pass.
            self.at = 0;
            self.order = order(self.tracks.len(), self.shuffle, seed());
        }
    }

    fn start_track(&mut self) -> bool {
        let Some(path) = self.order.get(self.at).and_then(|&i| self.tracks.get(i)).cloned() else { return false };
        self.current = Track::open(&path);
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        update(|c| c.now_playing = if self.current.is_some() { name.clone() } else { String::new() });
        if self.current.is_none() {
            log::warn!("stream music: can't decode {}", path.display());
        }
        self.current.is_some()
    }
}

fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7)
}

/// AudioSpecificConfig for AAC-LC, 48 kHz, stereo.
pub const AAC_STEREO_CONFIG: [u8; 2] = [0x11, 0x90];

/// Windows' built-in AAC encoder (Media Foundation MFT) fed 1024-frame PCM blocks, giving raw
/// AAC frames for RTMP. Created on the stream thread (COM is initialised there).
#[cfg(windows)]
pub struct AacEncoder {
    mft: windows::Win32::Media::MediaFoundation::IMFTransform,
    out_size: u32,
    frame: i64,
}

#[cfg(windows)]
impl AacEncoder {
    pub fn new() -> anyhow::Result<Self> {
        use windows::Win32::{Media::MediaFoundation::*, System::Com::*};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let mft: IMFTransform = CoCreateInstance(&windows::core::GUID::from_u128(0x93AF0C51_2275_45d2_A35B_F2BA21CAED00), None, CLSCTX_INPROC_SERVER)?;
            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            input.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            input.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            input.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            mft.SetInputType(0, &input, 0)?;
            let output = MFCreateMediaType()?;
            output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            output.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
            output.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            output.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            output.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            // 128 kbit/s; raw AAC frames (payload type 0), as RTMP wants.
            output.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16_000)?;
            output.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
            mft.SetOutputType(0, &output, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            let info = mft.GetOutputStreamInfo(0)?;
            Ok(Self { mft, out_size: info.cbSize.max(8192), frame: 0 })
        }
    }

    /// Encode one block of interleaved stereo PCM; returns the AAC frames ready so far.
    pub fn encode(&mut self, pcm: &[i16]) -> anyhow::Result<Vec<Vec<u8>>> {
        use windows::Win32::Media::MediaFoundation::*;
        let mut frames = Vec::new();
        unsafe {
            let bytes = pcm.len() * 2;
            let buffer = MFCreateMemoryBuffer(bytes as u32)?;
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr() as *const u8, ptr, bytes);
            buffer.Unlock()?;
            buffer.SetCurrentLength(bytes as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            let n = (pcm.len() / 2) as i64;
            sample.SetSampleTime(self.frame * 10_000_000 / i64::from(RATE))?;
            sample.SetSampleDuration(n * 10_000_000 / i64::from(RATE))?;
            self.frame += n;
            self.mft.ProcessInput(0, &sample, 0)?;
            loop {
                let out_buffer = MFCreateMemoryBuffer(self.out_size)?;
                let out_sample = MFCreateSample()?;
                out_sample.AddBuffer(&out_buffer)?;
                let mut data = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, pSample: std::mem::ManuallyDrop::new(Some(out_sample)), dwStatus: 0, pEvents: std::mem::ManuallyDrop::new(None) }];
                let mut status = 0u32;
                let result = self.mft.ProcessOutput(0, &mut data, &mut status);
                let out_sample = std::mem::ManuallyDrop::take(&mut data[0].pSample);
                let _ = std::mem::ManuallyDrop::take(&mut data[0].pEvents);
                match result {
                    Ok(()) => {
                        if let Some(s) = out_sample {
                            let b = s.ConvertToContiguousBuffer()?;
                            let mut p = std::ptr::null_mut();
                            let mut len = 0u32;
                            b.Lock(&mut p, None, Some(&mut len))?;
                            frames.push(std::slice::from_raw_parts(p, len as usize).to_vec());
                            b.Unlock()?;
                        }
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(frames)
    }
}

#[cfg(windows)]
impl Drop for AacEncoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(windows::Win32::Media::MediaFoundation::MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = windows::Win32::Media::MediaFoundation::MFShutdown();
        }
    }
}

#[cfg(not(windows))]
pub struct AacEncoder;

#[cfg(not(windows))]
impl AacEncoder {
    pub fn new() -> anyhow::Result<Self> {
        anyhow::bail!("stream music needs the Windows AAC encoder")
    }
    pub fn encode(&mut self, _pcm: &[i16]) -> anyhow::Result<Vec<Vec<u8>>> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_scales_and_clips() {
        let mut s = [0.5f32, -0.5, 1.0, -1.0];
        mix_volume(&mut s, 1.0);
        assert_eq!(s, [0.5, -0.5, 1.0, -1.0]);
        let mut s = [0.8f32, -0.8];
        mix_volume(&mut s, 0.5);
        assert!((s[0] - 0.2).abs() < 1e-6 && (s[1] + 0.2).abs() < 1e-6);
        let mut s = [0.8f32];
        mix_volume(&mut s, 0.0);
        assert_eq!(s, [0.0]);
        let mut s = [3.0f32];
        mix_volume(&mut s, 1.0);
        assert_eq!(s, [1.0]);
    }

    #[test]
    fn playlist_order_is_a_permutation() {
        assert_eq!(order(4, false, 1), vec![0, 1, 2, 3]);
        for seed in [1u64, 42, 99_999] {
            let mut o = order(10, true, seed);
            o.sort();
            assert_eq!(o, (0..10).collect::<Vec<_>>());
        }
        assert_ne!(order(10, true, 42), (0..10).collect::<Vec<_>>());
        assert_eq!(order(1, true, 5), vec![0]);
        assert!(order(0, true, 5).is_empty());
    }

    #[test]
    fn off_gives_silence() {
        update(|c| c.on = false);
        let mut p = Player::default();
        let block = p.next_block();
        assert_eq!(block.len(), FRAME * 2);
        assert!(block.iter().all(|&s| s == 0));
    }

    #[test]
    fn music_extensions() {
        for name in ["a.mp3", "b.WAV", "c.flac", "d.ogg", "e.m4a"] {
            assert!(is_music(Path::new(name)), "{name}");
        }
        assert!(!is_music(Path::new("x.png")));
    }

    /// Needs Windows' AAC encoder: one second of silence comes out as AAC frames.
    #[cfg(windows)]
    #[test]
    fn windows_aac_encoder_makes_frames() {
        let mut enc = AacEncoder::new().expect("encoder");
        let mut total = 0;
        for _ in 0..47 {
            total += enc.encode(&vec![0i16; FRAME * 2]).expect("encode").len();
        }
        assert!(total >= 40, "got {total} frames");
    }
}
