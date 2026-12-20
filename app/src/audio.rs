//! Audio: graphic soundtracks and alert sounds on chosen outputs (with failover to the default
//! device), ducking, input meters with peak and short-term loudness (LUFS estimate), voice-over
//! recording to WAV, and the sync offset. All playback runs on one audio thread because output
//! streams can't move between threads.

use std::{
    path::PathBuf,
    sync::{
        mpsc::{self, Sender},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};

use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    /// Soundtracks of graphics on Program.
    Graphic,
    /// Warning alert tones.
    Alert,
    /// Scheduled audio cues.
    Cue,
    /// The show soundtrack: one bed looping across every scene of a running show.
    Show,
    /// NOAA Weather Radio (or any internet radio) stream.
    Radio,
    /// Listening to a music track in the library (Media > Music, the music panel). Plays on
    /// the alert/monitor output (the program output when none is set), one track at a time,
    /// and is never recorded.
    Preview,
}

enum AudioInput {
    File(PathBuf),
    Wav(Arc<[u8]>),
    /// An internet audio stream (MP3 / AAC / Ogg over HTTP, e.g. Icecast). `on_air` plays it on
    /// the program output; otherwise it plays on the alert output (falls back to program), so
    /// the studio can listen without putting it on air.
    Stream { source: Box<dyn rodio::Source + Send>, on_air: bool },
}

/// Bumped by every radio play/stop, so a stream that finishes connecting after a newer
/// request is dropped instead of played.
static RADIO_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Read side of an internet audio stream: bytes arrive from a download thread. Reading after
/// the stream stops (or 20 s without data) ends the source.
struct NetReader {
    rx: Mutex<mpsc::Receiver<Vec<u8>>>,
    buf: Vec<u8>,
    pos: usize,
    total: u64,
}

impl std::io::Read for NetReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while self.pos >= self.buf.len() {
            let next = self.rx.lock().map_err(|_| std::io::Error::other("stream lock"))?.recv_timeout(Duration::from_secs(20));
            match next {
                Ok(chunk) => {
                    self.buf = chunk;
                    self.pos = 0;
                }
                Err(_) => return Ok(0),
            }
        }
        let n = out.len().min(self.buf.len() - self.pos);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        self.total += n as u64;
        Ok(n)
    }
}

impl std::io::Seek for NetReader {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        match to {
            std::io::SeekFrom::Current(0) => Ok(self.total),
            _ => Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "live stream")),
        }
    }
}

/// Start downloading `url` on its own thread; the reader ends when the download does.
fn open_net_stream(url: &str) -> NetReader {
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(64);
    let url = url.to_string();
    let _ = std::thread::Builder::new().name("radio-stream".into()).spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        rt.block_on(async move {
            let client = reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).build();
            let Ok(client) = client else { return };
            let Ok(mut resp) = client.get(&url).header("Icy-MetaData", "0").send().await.and_then(|r| r.error_for_status()) else {
                log::warn!("radio stream did not open: {url}");
                return;
            };
            while let Ok(Some(chunk)) = resp.chunk().await {
                // The receiver is gone once the player stops: end the download.
                if tx.send(chunk.to_vec()).is_err() {
                    return;
                }
            }
        });
    });
    // The bounded channel holds the download back when playback falls behind.
    NetReader { rx: Mutex::new(rx), buf: Vec::new(), pos: 0, total: 0 }
}

enum Cmd {
    Play { input: AudioInput, bus: Bus, volume: f32, delay_ms: u64, looped: bool },
    Stop(Bus),
    /// Fade a bus to silence over the given time, then stop it (CWXB-246: show end).
    FadeOut(Bus, Duration),
    /// Everything silent: every bus stopped and later plays muted (closing the app).
    Silence,
    Duck(bool),
    Devices { program: String, alert: String },
    PresentationMix { muted: bool, graphic_gain: f32 },
}

/// Meter readings from the selected input.
#[derive(Clone, Copy, Debug, Default)]
pub struct Meter {
    /// dBFS peak (last ~100 ms).
    pub peak_db: f32,
    /// Short-term loudness estimate (3 s, LUFS-like, without the full K-weighting filter).
    pub short_lufs: f32,
    pub active: bool,
}

fn sender() -> &'static Mutex<Option<Sender<Cmd>>> {
    static S: OnceLock<Mutex<Option<Sender<Cmd>>>> = OnceLock::new();
    S.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Cmd>();
        let _ = std::thread::Builder::new().name("audio".into()).spawn(move || audio_thread(rx));
        Mutex::new(Some(tx))
    })
}

fn send(cmd: Cmd) {
    if let Some(tx) = sender().lock().ok().and_then(|s| s.clone()) {
        let _ = tx.send(cmd);
    }
}

pub fn output_devices() -> Vec<String> {
    rodio::cpal::default_host().output_devices().map(|d| d.filter_map(|x| x.description().ok().map(|d| d.name().to_string())).collect()).unwrap_or_default()
}

pub fn input_devices() -> Vec<String> {
    rodio::cpal::default_host().input_devices().map(|d| d.filter_map(|x| x.description().ok().map(|d| d.name().to_string())).collect()).unwrap_or_default()
}

pub fn play(path: PathBuf, bus: Bus, volume: f32, delay_ms: u64) {
    note_play(ClipSource::File(path.clone()), bus, volume, delay_ms, false);
    send(Cmd::Play { input: AudioInput::File(path), bus, volume, delay_ms, looped: false });
}

/// Play a file on repeat until the bus is stopped (show soundtrack).
pub fn play_loop(path: PathBuf, bus: Bus, volume: f32) {
    note_play(ClipSource::File(path.clone()), bus, volume, 0, true);
    send(Cmd::Play { input: AudioInput::File(path), bus, volume, delay_ms: 0, looped: true });
}

/// Listen to a music file in the library, replacing whatever was being listened to.
pub fn preview_file(path: PathBuf, volume: f32) {
    send(Cmd::Play { input: AudioInput::File(path), bus: Bus::Preview, volume, delay_ms: 0, looped: false });
}

/// Listen to a track built into the app (any format the decoder reads).
pub fn preview_bytes(bytes: Arc<[u8]>, volume: f32) {
    send(Cmd::Play { input: AudioInput::Wav(bytes), bus: Bus::Preview, volume, delay_ms: 0, looped: false });
}

pub fn play_clip(wav: Arc<[u8]>, delay_ms: u64) {
    note_play(ClipSource::Wav(wav.clone()), Bus::Graphic, 1.0, delay_ms, false);
    send(Cmd::Play { input: AudioInput::Wav(wav), bus: Bus::Graphic, volume: 1.0, delay_ms, looped: false });
}

/// Line-up tone: 1 kHz at -20 dBFS (the SMPTE reference level) on the graphic bus, looping until
/// the bus is stopped or another graphic is taken.
pub fn play_reference_tone() {
    const RATE: u32 = 48_000;
    let amp = 10f32.powf(-20.0 / 20.0) * i16::MAX as f32;
    // One second holds exactly 1,000 cycles, so the loop joins without a click.
    let samples: Vec<i16> = (0..RATE)
        .flat_map(|i| {
            let v = ((i as f32 * 1000.0 * std::f32::consts::TAU / RATE as f32).sin() * amp).round() as i16;
            [v, v]
        })
        .collect();
    let wav: Arc<[u8]> = wav_bytes(&samples, 2, RATE).into();
    note_play(ClipSource::Wav(wav.clone()), Bus::Graphic, 1.0, 0, true);
    send(Cmd::Play { input: AudioInput::Wav(wav), bus: Bus::Graphic, volume: 1.0, delay_ms: 0, looped: true });
}

/// Play an internet radio stream (NOAA Weather Radio) on the radio bus, replacing any stream
/// already playing. Not mixed into recordings (the stream has no fixed length).
pub fn play_stream(url: &str, volume: f32, on_air: bool) {
    use std::sync::atomic::Ordering;
    let gen = RADIO_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let url = url.trim().to_string();
    // Connecting and probing the format can take seconds: done off the audio thread.
    let _ = std::thread::Builder::new().name("radio-open".into()).spawn(move || {
        let reader = open_net_stream(&url);
        let path = url.split('?').next().unwrap_or("").to_lowercase();
        let hint = if path.ends_with(".aac") || path.ends_with(".aacp") { "aac" } else if path.ends_with(".ogg") { "ogg" } else { "mp3" };
        let source = match rodio::Decoder::builder().with_data(reader).with_seekable(false).with_hint(hint).build() {
            Ok(source) => source,
            Err(e) => {
                log::warn!("radio stream can't be played: {e}");
                return;
            }
        };
        if RADIO_GEN.load(Ordering::SeqCst) == gen {
            send(Cmd::Play { input: AudioInput::Stream { source: Box::new(source), on_air }, bus: Bus::Radio, volume, delay_ms: 0, looped: false });
        }
    });
}

pub fn stop(bus: Bus) {
    if bus == Bus::Radio {
        RADIO_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    note_stop(bus);
    send(Cmd::Stop(bus));
}

/// Fade a bus out over `ms` milliseconds, then stop it (the end of a show, CWXB-246).
pub fn fade_out(bus: Bus, ms: u64) {
    note_stop(bus);
    send(Cmd::FadeOut(bus, Duration::from_millis(ms)));
}

/// The app is closing: stop every sound now and keep anything played afterwards silent.
pub fn silence_all() {
    RADIO_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    for bus in [Bus::Graphic, Bus::Alert, Bus::Cue, Bus::Show, Bus::Radio, Bus::Preview] {
        note_stop(bus);
    }
    send(Cmd::Silence);
}

/// Gain of a fading sound `elapsed` into a fade of length `len` (1 at the start, 0 at the end).
pub fn fade_gain(elapsed: Duration, len: Duration) -> f32 {
    if len.is_zero() {
        return 0.0;
    }
    (1.0 - elapsed.as_secs_f32() / len.as_secs_f32()).clamp(0.0, 1.0)
}

// ---- Capture: what played while a video was recorded, so it can be mixed into the file ----

/// Where a played sound came from.
#[derive(Clone)]
pub enum ClipSource {
    File(PathBuf),
    Wav(Arc<[u8]>),
}

/// One sound on the recording's timeline (seconds from the start of the video; `start` is
/// negative for a sound that was already playing when the recording began).
#[derive(Clone)]
pub struct CapturedClip {
    pub source: ClipSource,
    pub bus: Bus,
    pub volume: f32,
    pub looped: bool,
    pub start: f64,
    pub stop: Option<f64>,
}

struct Playing {
    source: ClipSource,
    bus: Bus,
    volume: f32,
    looped: bool,
    at: std::time::Instant,
}

#[derive(Default)]
struct CaptureState {
    playing: Vec<Playing>,
    capture: Option<(std::time::Instant, Vec<CapturedClip>)>,
}

fn capture_state() -> &'static Mutex<CaptureState> {
    static S: OnceLock<Mutex<CaptureState>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn note_play(source: ClipSource, bus: Bus, volume: f32, delay_ms: u64, looped: bool) {
    let at = std::time::Instant::now() + Duration::from_millis(delay_ms);
    let Ok(mut s) = capture_state().lock() else { return };
    // Same rule as the audio thread: a new sound replaces the one on its bus (alerts stack).
    if bus != Bus::Alert {
        s.playing.retain(|p| p.bus != bus);
    }
    s.playing.push(Playing { source: source.clone(), bus, volume, looped, at });
    if let Some((started, clips)) = s.capture.as_mut() {
        let now = started.elapsed().as_secs_f64();
        if bus != Bus::Alert {
            for c in clips.iter_mut().filter(|c| c.bus == bus && c.stop.is_none()) {
                c.stop = Some(now);
            }
        }
        let start = at.saturating_duration_since(*started).as_secs_f64();
        clips.push(CapturedClip { source, bus, volume, looped, start, stop: None });
    }
}

fn note_stop(bus: Bus) {
    let Ok(mut s) = capture_state().lock() else { return };
    s.playing.retain(|p| p.bus != bus);
    if let Some((started, clips)) = s.capture.as_mut() {
        let now = started.elapsed().as_secs_f64();
        for c in clips.iter_mut().filter(|c| c.bus == bus && c.stop.is_none()) {
            c.stop = Some(now);
        }
    }
}

/// Start logging every sound played from now on (sounds already playing are included).
pub fn capture_start() {
    let Ok(mut s) = capture_state().lock() else { return };
    let started = std::time::Instant::now();
    let clips = s
        .playing
        .iter()
        .map(|p| CapturedClip {
            source: p.source.clone(),
            bus: p.bus,
            volume: p.volume,
            looped: p.looped,
            // Negative when it started before the recording: the mix starts part-way in.
            start: if p.at <= started { -(started - p.at).as_secs_f64() } else { (p.at - started).as_secs_f64() },
            stop: None,
        })
        .collect();
    s.capture = Some((started, clips));
}

/// Stop logging and return what played during the recording.
pub fn capture_take() -> Vec<CapturedClip> {
    capture_state().lock().ok().and_then(|mut s| s.capture.take()).map(|(_, c)| c).unwrap_or_default()
}

/// Lower the graphic bus (voice-over or an alert is speaking).
pub fn duck(on: bool) {
    send(Cmd::Duck(on));
}

pub fn set_devices(program: &str, alert: &str) {
    send(Cmd::Devices { program: program.to_string(), alert: alert.to_string() });
}

pub fn set_presentation_mix(muted: bool, graphic_gain: f32) {
    send(Cmd::PresentationMix { muted, graphic_gain: graphic_gain.clamp(0.0, 2.0) });
}

/// Output buffer in frames: about 85 ms at 48 kHz. rodio's default (~43 ms) underruns while the
/// map and compositor load the CPU, which is heard as choppy, stuttering music.
const OUTPUT_BUFFER_FRAMES: u32 = 4096;

/// Open `device` with the roomier buffer; if the device refuses that size, with rodio's default.
fn open_device(device: rodio::cpal::Device) -> Result<rodio::MixerDeviceSink, rodio::DeviceSinkError> {
    let roomy = rodio::DeviceSinkBuilder::from_device(device.clone())
        .map(|b| b.with_buffer_size(rodio::cpal::BufferSize::Fixed(OUTPUT_BUFFER_FRAMES)))
        .and_then(|b| b.open_stream());
    roomy.or_else(|e| {
        log::warn!("audio output refused a {OUTPUT_BUFFER_FRAMES}-frame buffer ({e}); using its default");
        rodio::DeviceSinkBuilder::from_device(device).and_then(|b| b.open_stream())
    })
}

fn open_default() -> Option<rodio::MixerDeviceSink> {
    match rodio::cpal::default_host().default_output_device() {
        Some(device) => open_device(device).ok().or_else(|| rodio::DeviceSinkBuilder::open_default_sink().ok()),
        None => rodio::DeviceSinkBuilder::open_default_sink().ok(),
    }
}

/// An opened output: the device, plus the bus every player connects to. The bus runs through a
/// peak limiter before the device, so several buses at once (show bed + scene audio + alert tone)
/// or a volume above 100% never clip, which was heard as harsh, distorted audio.
struct Output {
    _device: rodio::MixerDeviceSink,
    bus: rodio::mixer::Mixer,
}

fn limited(device: rodio::MixerDeviceSink) -> Output {
    use rodio::Source;
    let (channels, rate) = (device.config().channel_count(), device.config().sample_rate());
    let (bus, mix) = rodio::mixer::mixer(channels, rate);
    // A silent source keeps the bus alive between tracks (an empty mixer ends and detaches).
    bus.add(rodio::source::Zero::new(channels, rate));
    device.mixer().add(mix.limit(rodio::source::LimitSettings::broadcast()));
    Output { _device: device, bus }
}

fn open_stream(name: &str) -> Option<Output> {
    open_device_by_name(name).map(limited)
}

fn open_device_by_name(name: &str) -> Option<rodio::MixerDeviceSink> {
    let host = rodio::cpal::default_host();
    let device = if name.is_empty() { None } else { host.output_devices().ok()?.find(|d| d.description().map(|d| d.name() == name).unwrap_or(false)) };
    match device {
        Some(d) => match open_device(d) {
            Ok(s) => Some(s),
            Err(e) => {
                // Output failover: the chosen device is gone or busy; use the default.
                log::warn!("audio device \"{name}\" failed ({e}); using the default output");
                crate::broadcast_ops::log_incident("Audio output failover", &format!("\"{name}\" failed: {e}"));
                open_default()
            }
        },
        None => {
            if !name.is_empty() {
                log::warn!("audio device \"{name}\" not found; using the default output");
                crate::broadcast_ops::log_incident("Audio output failover", &format!("\"{name}\" not found"));
            }
            open_default()
        }
    }
}

/// Decode a track from memory: the whole file is read before playback starts, so the real-time
/// audio callback never waits on the disk (a disk or antivirus stall there is an audible dropout).
fn decode_file(path: &std::path::Path) -> Option<rodio::Decoder<std::io::Cursor<Vec<u8>>>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => {
            log::warn!("audio file missing: {}", path.display());
            return None;
        }
    };
    match rodio::Decoder::try_from(std::io::Cursor::new(bytes)) {
        Ok(source) => Some(source),
        Err(_) => {
            log::warn!("can't decode {}", path.display());
            None
        }
    }
}

fn audio_thread(rx: mpsc::Receiver<Cmd>) {
    let (mut program_name, mut alert_name) = (String::new(), String::new());
    let mut program = open_stream("");
    let mut alert: Option<Output> = None;
    // (bus, player, volume, fade-out started at / lasting)
    let mut sinks: Vec<(Bus, rodio::Player, f32, Option<(std::time::Instant, Duration)>)> = Vec::new();
    let mut silenced = false;
    let mut ducked = false;
    let mut presentation_muted = false;
    let mut graphic_gain = 1.0;
    loop {
        // A fade needs a smooth ramp; otherwise wake twice a second.
        let wait = if sinks.iter().any(|s| s.3.is_some()) { 20 } else { 500 };
        match rx.recv_timeout(Duration::from_millis(wait)) {
            Ok(Cmd::Devices { program: p, alert: a }) => {
                if p != program_name {
                    program_name = p;
                    program = open_stream(&program_name);
                }
                if a != alert_name {
                    alert_name = a;
                    alert = if alert_name.is_empty() { None } else { open_stream(&alert_name) };
                }
            }
            Ok(Cmd::Play { input, bus, volume, delay_ms, looped }) => {
                let monitor = bus == Bus::Alert || bus == Bus::Preview || matches!(&input, AudioInput::Stream { on_air: false, .. });
                let stream = if monitor { alert.as_ref().or(program.as_ref()) } else { program.as_ref() };
                let Some(stream) = stream else { continue };
                let source: Box<dyn rodio::Source + Send> = match input {
                    AudioInput::File(path) => {
                        let Some(source) = decode_file(&path) else { continue };
                        if looped {
                            use rodio::Source;
                            Box::new(source.repeat_infinite())
                        } else {
                            Box::new(source)
                        }
                    }
                    AudioInput::Stream { source, .. } => source,
                    AudioInput::Wav(bytes) => {
                        let Ok(source) = rodio::Decoder::try_from(std::io::Cursor::new(bytes)) else {
                            log::warn!("can't decode MP4 clip audio");
                            continue;
                        };
                        if looped {
                            use rodio::Source;
                            Box::new(source.repeat_infinite())
                        } else {
                            Box::new(source)
                        }
                    }
                };
                if bus != Bus::Alert {
                    sinks.retain(|(b, s, _, _)| {
                        if *b == bus {
                            s.stop();
                        }
                        *b != bus
                    });
                }
                let sink = rodio::Player::connect_new(&stream.bus);
                sink.set_volume(0.0);
                if delay_ms > 0 {
                    use rodio::Source;
                    sink.append(source.delay(Duration::from_millis(delay_ms)));
                } else {
                    sink.append(source);
                }
                sinks.push((bus, sink, volume.clamp(0.0, 2.0), None));
            }
            Ok(Cmd::FadeOut(bus, len)) => {
                for s in sinks.iter_mut().filter(|s| s.0 == bus && s.3.is_none()) {
                    s.3 = Some((std::time::Instant::now(), len));
                }
            }
            Ok(Cmd::Silence) => {
                silenced = true;
                for s in &sinks {
                    s.1.stop();
                }
                sinks.clear();
            }
            Ok(Cmd::Stop(bus)) => sinks.retain(|(b, s, _, _)| {
                if *b == bus {
                    s.stop();
                }
                *b != bus
            }),
            Ok(Cmd::Duck(on)) => ducked = on,
            Ok(Cmd::PresentationMix { muted, graphic_gain: gain }) => {
                presentation_muted = muted;
                graphic_gain = gain;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        // Finished sounds and finished fades go.
        sinks.retain(|(_, player, _, fade)| {
            let done = fade.is_some_and(|(at, len)| at.elapsed() >= len);
            if done {
                player.stop();
            }
            !done && !player.empty()
        });
        let duck_graphics = ducked || sinks.iter().any(|(bus, _, _, _)| *bus == Bus::Alert);
        // A scene's own soundtrack overrides the show bed while it plays.
        let scene_audio = sinks.iter().any(|(bus, _, _, fade)| *bus == Bus::Graphic && fade.is_none());
        for (bus, player, base, fade) in &sinks {
            let volume = match bus {
                Bus::Graphic | Bus::Cue | Bus::Show if presentation_muted => 0.0,
                Bus::Show if scene_audio => 0.0,
                Bus::Show if duck_graphics => base * 0.25,
                Bus::Show => *base,
                Bus::Graphic if duck_graphics => base * graphic_gain * 0.25,
                Bus::Graphic => base * graphic_gain,
                Bus::Alert | Bus::Cue | Bus::Radio | Bus::Preview => *base,
            };
            let gain = fade.map_or(1.0, |(at, len)| fade_gain(at.elapsed(), len));
            player.set_volume(if silenced { 0.0 } else { volume * gain });
        }
    }
}

// ---- Input: meters, loudness, voice-over recording, automatic ducking ----

struct InputState {
    meter: Meter,
    recording: Option<(PathBuf, Vec<i16>, u32, u16)>,
}

fn input_state() -> &'static Arc<Mutex<InputState>> {
    static S: OnceLock<Arc<Mutex<InputState>>> = OnceLock::new();
    S.get_or_init(|| Arc::new(Mutex::new(InputState { meter: Meter::default(), recording: None })))
}

pub fn meter() -> Meter {
    input_state().lock().map(|s| s.meter).unwrap_or_default()
}

/// Start listening to an input device (empty = default) on its own thread. Re-calling with a new
/// name switches devices. `None` = off: any open input is closed and nothing is opened.
/// `duck_db`: duck the soundtrack when the input is louder than this.
pub fn start_input(name: Option<&str>, duck_db: Option<f32>) {
    static CURRENT: OnceLock<Mutex<Option<Sender<()>>>> = OnceLock::new();
    let slot = CURRENT.get_or_init(|| Mutex::new(None));
    if let Ok(mut s) = slot.lock() {
        if let Some(stop) = s.take() {
            let _ = stop.send(());
        }
        let Some(name) = name else {
            if let Ok(mut st) = input_state().lock() {
                st.meter = Meter::default();
            }
            return;
        };
        let (tx, rx) = mpsc::channel::<()>();
        *s = Some(tx);
        let name = name.to_string();
        let _ = std::thread::Builder::new().name("audio-in".into()).spawn(move || {
            let host = rodio::cpal::default_host();
            let device = if name.is_empty() { host.default_input_device() } else { host.input_devices().ok().and_then(|mut d| d.find(|x| x.description().map(|d| d.name() == name).unwrap_or(false))) };
            let Some(device) = device else {
                log::warn!("audio input \"{name}\" not found");
                return;
            };
            let Ok(config) = device.default_input_config() else { return };
            let rate = config.sample_rate();
            let channels = config.channels();
            let state = input_state().clone();
            let window = Arc::new(Mutex::new(Vec::<f32>::new()));
            let w2 = window.clone();
            let mut ducking = false;
            let mut handle = move |data: &[f32]| {
                let peak = data.iter().fold(0.0f32, |a, x| a.max(x.abs()));
                let peak_db = 20.0 * peak.max(1e-6).log10();
                // Short-term loudness: mean square over ~3 s, -0.691 offset as in BS.1770.
                let short = if let Ok(mut w) = w2.lock() {
                    w.extend(data.iter().map(|x| x * x));
                    let keep = (rate as usize * channels as usize * 3).max(1);
                    if w.len() > keep {
                        let cut = w.len() - keep;
                        w.drain(..cut);
                    }
                    let ms = w.iter().sum::<f32>() / w.len().max(1) as f32;
                    -0.691 + 10.0 * ms.max(1e-10).log10()
                } else {
                    -70.0
                };
                if let Ok(mut s) = state.lock() {
                    s.meter = Meter { peak_db, short_lufs: short, active: true };
                    if let Some((_, buf, _, _)) = s.recording.as_mut() {
                        buf.extend(data.iter().map(|x| (x.clamp(-1.0, 1.0) * 32767.0) as i16));
                    }
                }
                if let Some(th) = duck_db {
                    let loud = peak_db > th;
                    if loud != ducking {
                        ducking = loud;
                        duck(loud);
                    }
                }
            };
            let mut last_error = None::<std::time::Instant>;
            let err = move |e: rodio::cpal::Error| {
                let now = std::time::Instant::now();
                // Buffer under/overruns on the input meter are harmless (a missed meter update)
                // and happen whenever the PC is busy: note them quietly. Real errors still warn.
                let xrun = e.to_string().contains("underrun") || e.to_string().contains("overrun");
                if xrun {
                    log::debug!("audio input: {e}");
                } else if last_error.is_none_or(|at| now.duration_since(at) >= Duration::from_secs(60)) {
                    log::warn!("audio input error: {e}");
                    last_error = Some(now);
                }
            };
            let stream = match config.sample_format() {
                rodio::cpal::SampleFormat::F32 => device.build_input_stream(config.into(), move |d: &[f32], _| handle(d), err, None),
                rodio::cpal::SampleFormat::I16 => device.build_input_stream(config.into(), move |d: &[i16], _| handle(&d.iter().map(|x| *x as f32 / 32768.0).collect::<Vec<_>>()), err, None),
                _ => return,
            };
            let Ok(stream) = stream else { return };
            if stream.play().is_err() {
                return;
            }
            if let Ok(mut s) = input_state().lock() {
                if let Some(r) = s.recording.as_mut() {
                    r.2 = rate;
                    r.3 = channels;
                }
            }
            // Keep the stream alive until told to switch.
            let _ = rx.recv();
            drop(stream);
            let _ = window;
        });
    }
}

/// Begin a voice-over recording into the media library.
pub fn start_recording(rate_hint: u32) -> PathBuf {
    let path = crate::config::LibraryPaths::get().media.join(format!("Voice-over {}.wav", chrono::Local::now().format("%Y-%m-%d %H-%M-%S")));
    if let Ok(mut s) = input_state().lock() {
        s.recording = Some((path.clone(), Vec::new(), rate_hint, 1));
    }
    path
}

pub fn recording() -> bool {
    input_state().lock().map(|s| s.recording.is_some()).unwrap_or(false)
}

/// Finish the recording and write a 16-bit PCM WAV.
pub fn stop_recording(rate: u32, channels: u16) -> anyhow::Result<PathBuf> {
    let (path, samples, r, ch) = input_state().lock().ok().and_then(|mut s| s.recording.take()).ok_or_else(|| anyhow::anyhow!("not recording"))?;
    let (rate, channels) = if r > 0 { (r, ch.max(1)) } else { (rate, channels) };
    std::fs::write(&path, wav_bytes(&samples, channels, rate))?;
    Ok(path)
}

/// A 16-bit PCM WAV file in memory.
pub fn wav_bytes(samples: &[i16], channels: u16, rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CWXB-246: a show's music ends only when a running show stops.
    #[test]
    fn music_ends_only_when_a_running_show_stops() {
        use crate::app::show_music_should_end;
        assert!(show_music_should_end(true, false));
        assert!(!show_music_should_end(true, true));
        assert!(!show_music_should_end(false, false));
        assert!(!show_music_should_end(false, true));
    }

    /// CWXB-246: a show's music fades from full to silence over the fade, then stays silent.
    #[test]
    fn fade_runs_from_full_to_silence() {
        let len = Duration::from_millis(1500);
        assert_eq!(fade_gain(Duration::ZERO, len), 1.0);
        assert!((fade_gain(Duration::from_millis(750), len) - 0.5).abs() < 1e-3);
        assert_eq!(fade_gain(Duration::from_millis(1500), len), 0.0);
        assert_eq!(fade_gain(Duration::from_secs(9), len), 0.0);
        assert_eq!(fade_gain(Duration::from_millis(10), Duration::ZERO), 0.0);
    }

    /// Decode every bundled track to the end, the way playback does (from memory), and report
    /// formats. A track that fails part-way or has an odd rate/channel layout is a likely cause
    /// of "choppy and disoriented" playback.
    #[test]
    #[ignore = "reads the full music bundle (~800 MB)"]
    fn every_bundled_track_decodes_cleanly() {
        use rodio::Source;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/music");
        let mut files: Vec<PathBuf> = Vec::new();
        let mut stack = vec![root];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if matches!(path.extension().and_then(|e| e.to_str()), Some("ogg" | "mp3" | "wav")) {
                    files.push(path);
                }
            }
        }
        let mut formats = std::collections::BTreeMap::<(u32, u16), usize>::new();
        let mut failed = Vec::new();
        for path in &files {
            let Some(source) = decode_file(path) else {
                failed.push(format!("{}: can't open or decode", path.display()));
                continue;
            };
            let (rate, channels) = (source.sample_rate().get(), source.channels().get());
            *formats.entry((rate, channels)).or_default() += 1;
            let samples = source.count();
            let seconds = samples as f64 / rate as f64 / channels as f64;
            if seconds < 1.0 {
                failed.push(format!("{}: only {seconds:.2} s decoded", path.display()));
            }
        }
        eprintln!("{} tracks; formats (rate, channels): {formats:?}", files.len());
        assert!(failed.is_empty(), "tracks that don't decode cleanly:\n{}", failed.join("\n"));
    }

    /// Two buses at full level plus 200% volume would peak near 4.0 (hard clipping); the limited
    /// bus keeps every sample at or below full scale.
    #[test]
    fn bus_limiter_prevents_clipping() {
        use rodio::Source;
        let (ch, rate) = (std::num::NonZero::new(2).unwrap(), std::num::NonZero::new(48_000).unwrap());
        let (bus, mix) = rodio::mixer::mixer(ch, rate);
        bus.add(rodio::source::SineWave::new(220.0).amplify(2.0).take_duration(Duration::from_secs(1)));
        bus.add(rodio::source::SineWave::new(330.0).amplify(2.0).take_duration(Duration::from_secs(1)));
        let samples: Vec<f32> = mix.limit(rodio::source::LimitSettings::broadcast()).collect();
        // Skip the 3 ms attack, then everything must sit under 0 dBFS.
        let peak = samples.iter().skip(48_000 * 2 / 50).fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak <= 1.0, "peak {peak}");
    }
}
