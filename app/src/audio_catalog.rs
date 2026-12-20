//! Bundled CC0 music. The catalog is built into the app (no scanning of the install
//! directory) and carries each track's real metadata: title, artist, album, composer, year, genre,
//! mood, energy, tempo, length, broadcast category, season, license and source.
//!
//! The catalog is generated, not hand-written: `cargo test --release build_music_catalog --
//! --ignored` reads the tags inside every file in assets/music (Vorbis comments / ID3) and
//! analyses the audio on this PC (length, loudness, tempo, brightness), then writes
//! assets/music/abstraction/catalog.json. Rerun it when tracks are added; no web lookups.
//!
//! The operator's own choices (favorites, a corrected category or season) live in
//! `music-library.json` in the config folder and override the generated values.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Instant,
};

use anyhow::{anyhow, Context as _, Result};
use serde::{Deserialize, Serialize};

/// Installed music folders sit under here (abstraction/ loop bundle, collection/ CC0 tracks).
const RESOURCE_DIR: &str = "assets/music";
const CATALOG: &str = include_str!("../assets/music/abstraction/catalog.json");

/// Tracks built into the app itself (always available, even without the loop bundle).
const BUILTIN: [(&str, &[u8]); 5] = [
    ("Mellow Cafe Vibe - John Bartmann.mp3", include_bytes!("../assets/music/Mellow Cafe Vibe - John Bartmann.mp3")),
    ("Busted Guitar 2 - HoliznaCC0.mp3", include_bytes!("../assets/music/Busted Guitar 2 - HoliznaCC0.mp3")),
    ("Bossa Nova - Joth.mp3", include_bytes!("../assets/music/Bossa Nova - Joth.mp3")),
    ("Moil - Ruskerdax.mp3", include_bytes!("../assets/music/Moil - Ruskerdax.mp3")),
    ("Catchy Swing - Doge.mp3", include_bytes!("../assets/music/Catchy Swing - Doge.mp3")),
];

/// Broadcast uses, in the order the filters show them.
pub const CATEGORIES: [&str; 6] = ["Calm bed", "Forecast bed", "Upbeat", "Dramatic", "Retro & playful", "Holiday"];
pub const SEASONS: [&str; 5] = ["Any season", "Winter", "Spring", "Summer", "Fall"];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub title: String,
    /// Path under assets/music/<folder>. Built-in: the file name.
    file: String,
    /// "abstraction" (the loop bundle) or "collection" (CC0 tracks, many from chosic.com).
    #[serde(default = "default_folder")]
    folder: String,
    pub builtin: bool,
    pub artist: String,
    pub album: String,
    pub composer: String,
    pub year: u32,
    /// Broad family (Jazz, Electronic, Ambient, Chill, Chiptune, Funk, Game music...).
    pub genre: String,
    /// The genre tag as the artist wrote it ("Doom Jazz", "Liquid DnB").
    pub style: String,
    pub mood: String,
    /// 1 calm, 2 medium, 3 high.
    pub energy: u8,
    pub bpm: u16,
    pub seconds: f32,
    pub category: String,
    pub season: String,
    /// One line about the sound ("Soft guitar, upright bass and brushes").
    pub note: String,
    pub license: String,
    pub source: String,
}

fn default_folder() -> String {
    "abstraction".into()
}

impl Track {
    /// Stable key for favorites and the operator's edits (loop-bundle keys are the bare path,
    /// as before; other folders are prefixed).
    pub fn id(&self) -> String {
        if self.builtin || self.folder == "abstraction" {
            self.file.clone()
        } else {
            format!("{}/{}", self.folder, self.file)
        }
    }

    /// The loop bundle the track came from ("2024-q1"), empty for built-in tracks.
    pub fn bundle(&self) -> &str {
        self.file.split_once('/').map_or("", |(bundle, _)| bundle.trim_start_matches("music-loop-bundle-"))
    }

    pub fn length_text(&self) -> String {
        let s = self.seconds.round() as u32;
        format!("{}:{:02}", s / 60, s % 60)
    }

    /// Where the file is on this PC (loop bundle), or None for built-in tracks.
    pub fn path(&self) -> Option<PathBuf> {
        (!self.builtin).then(|| resource_root().join(&self.folder).join(&self.file))
    }

    fn builtin_bytes(&self) -> Option<&'static [u8]> {
        BUILTIN.iter().find(|(name, _)| *name == self.file).map(|(_, bytes)| *bytes)
    }

    /// Copy the track into the library's Media folder (to use as a soundtrack); returns its name.
    pub fn copy_to_media(&self) -> Result<String> {
        if let Some(bytes) = self.builtin_bytes() {
            return crate::library::import_builtin_track(&self.file, bytes);
        }
        let path = resource_root().join(&self.folder).join(&self.file);
        let filename = path.file_name().and_then(|name| name.to_str()).ok_or_else(|| anyhow!("Invalid bundled track name"))?;
        let bytes = std::fs::read(&path).with_context(|| format!("Bundled track unavailable: {}", self.title))?;
        crate::library::import_builtin_track(filename, &bytes)
    }

    /// The operator's category if they changed it, else the generated one.
    pub fn category_now(&self) -> String {
        user_get(|u| u.category.get(&self.id()).cloned()).unwrap_or_else(|| self.category.clone())
    }

    pub fn season_now(&self) -> String {
        user_get(|u| u.season.get(&self.id()).cloned()).unwrap_or_else(|| self.season.clone())
    }

    pub fn favorite(&self) -> bool {
        user_get(|u| Some(u.favorites.contains(&self.id()))).unwrap_or(false)
    }

    /// Search text: title, artist, album, genre, style, mood, category, season.
    pub fn matches(&self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let hay = format!("{} {} {} {} {} {} {} {} {}", self.title, self.artist, self.album, self.genre, self.style, self.mood, self.category_now(), self.season_now(), self.note).to_lowercase();
        query.split_whitespace().all(|w| hay.contains(w))
    }
}

fn resource_root() -> PathBuf {
    let Ok(exe) = std::env::current_exe() else { return PathBuf::from(RESOURCE_DIR) };
    let install = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    #[allow(unused_mut)]
    let mut root = install.join(RESOURCE_DIR);
    #[cfg(target_os = "linux")]
    if !root.is_dir() && install.ends_with("usr/bin") {
        root = install.join("../lib/openwx-broadcaster").join(RESOURCE_DIR);
    }
    if cfg!(debug_assertions) && !root.is_dir() {
        root = Path::new(env!("CARGO_MANIFEST_DIR")).join(RESOURCE_DIR);
    }
    root
}

pub fn tracks() -> &'static [Track] {
    static TRACKS: OnceLock<Vec<Track>> = OnceLock::new();
    TRACKS.get_or_init(|| {
        let mut all: Vec<Track> = serde_json::from_str(CATALOG).unwrap_or_else(|error| {
            log::error!("Could not read the bundled music catalog: {error}");
            Vec::new()
        });
        // A build without the loop bundle lists only the tracks it has.
        let listed = all.len();
        all.retain(|t| t.path().is_none_or(|p| p.is_file()));
        if all.len() < listed {
            log::info!("music: {} of {listed} catalog tracks are installed", all.len());
        }
        all
    })
}

/// The built-in tracks (always available): the show's "Weather music" list.
pub fn builtin() -> impl Iterator<Item = &'static Track> {
    tracks().iter().filter(|t| t.builtin)
}

/// Genres in the catalog, most common first.
pub fn genres() -> Vec<String> {
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    for t in tracks() {
        *count.entry(t.genre.clone()).or_default() += 1;
    }
    let mut list: Vec<(String, usize)> = count.into_iter().filter(|(g, _)| !g.is_empty()).collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    list.into_iter().map(|(g, _)| g).collect()
}

// ---- The operator's favorites and edits ---------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct UserMusic {
    favorites: BTreeSet<String>,
    category: BTreeMap<String, String>,
    season: BTreeMap<String, String>,
}

fn user_path() -> PathBuf {
    crate::config::config_dir().join("music-library.json")
}

fn user() -> &'static Mutex<UserMusic> {
    static U: OnceLock<Mutex<UserMusic>> = OnceLock::new();
    U.get_or_init(|| Mutex::new(std::fs::read_to_string(user_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()))
}

fn user_get<T>(f: impl FnOnce(&UserMusic) -> Option<T>) -> Option<T> {
    user().lock().ok().and_then(|u| f(&u))
}

/// Change the operator's music choices and save them (off the UI thread).
fn user_update(f: impl FnOnce(&mut UserMusic)) {
    let Ok(mut u) = user().lock() else { return };
    f(&mut u);
    let snapshot = u.clone();
    drop(u);
    crate::jobs::submit(crate::jobs::Priority::Low, "save music library", move || {
        let path = user_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(&snapshot) {
            let _ = std::fs::write(path, json);
        }
    });
}

pub fn toggle_favorite(id: &str) {
    let id = id.to_string();
    user_update(|u| {
        if !u.favorites.remove(&id) {
            u.favorites.insert(id);
        }
    });
}

/// Set the track's category (the generated one again when it matches).
pub fn set_category(track: &Track, value: &str) {
    let (id, generated, value) = (track.id().to_string(), track.category.clone(), value.to_string());
    user_update(|u| {
        if value == generated {
            u.category.remove(&id);
        } else {
            u.category.insert(id, value);
        }
    });
}

pub fn set_season(track: &Track, value: &str) {
    let (id, generated, value) = (track.id().to_string(), track.season.clone(), value.to_string());
    user_update(|u| {
        if value == generated {
            u.season.remove(&id);
        } else {
            u.season.insert(id, value);
        }
    });
}

pub fn favorite_count() -> usize {
    user_get(|u| Some(u.favorites.len())).unwrap_or(0)
}

// ---- Listening (one track at a time) -------------------------------------------------------

fn preview_state() -> &'static Mutex<Option<(String, Instant, f32)>> {
    static P: OnceLock<Mutex<Option<(String, Instant, f32)>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(None))
}

/// Play the track on the monitor output, stopping any other track being listened to.
pub fn preview(track: &Track) {
    if let Some(bytes) = track.builtin_bytes() {
        crate::audio::preview_bytes(Arc::from(bytes), 0.9);
    } else if let Some(path) = track.path() {
        crate::audio::preview_file(path, 0.9);
    }
    if let Ok(mut p) = preview_state().lock() {
        *p = Some((track.id().to_string(), Instant::now(), track.seconds.max(1.0)));
    }
}

/// Listen to any music file (an imported track), with `key` naming it for `previewing`.
pub fn preview_path(key: &str, path: PathBuf) {
    crate::audio::preview_file(path, 0.9);
    if let Ok(mut p) = preview_state().lock() {
        // The length isn't known: treat it as playing until stopped or replaced (30 min cap).
        *p = Some((key.to_string(), Instant::now(), 1800.0));
    }
}

pub fn stop_preview() {
    crate::audio::stop(crate::audio::Bus::Preview);
    if let Ok(mut p) = preview_state().lock() {
        *p = None;
    }
}

/// The track being listened to now and how far in (seconds), if any.
pub fn previewing() -> Option<(String, f32)> {
    let p = preview_state().lock().ok()?;
    let (id, at, len) = p.as_ref()?;
    let pos = at.elapsed().as_secs_f32();
    (pos < *len).then(|| (id.clone(), pos))
}

// ---- Catalog builder (tags + local audio analysis) ----------------------------------------

#[cfg(test)]
mod build {
    use super::*;
    use std::collections::HashMap;

    /// Vorbis comments (OGG) as upper-case keys.
    fn vorbis_tags(bytes: &[u8]) -> HashMap<String, String> {
        let mut out = HashMap::new();
        let head = &bytes[..bytes.len().min(65536)];
        let sig = b"\x03vorbis";
        let Some(i) = head.windows(7).position(|w| w == sig) else { return out };
        let mut p = i + 7;
        let u32_at = |p: usize| head.get(p..p + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
        let Some(vlen) = u32_at(p) else { return out };
        p += 4 + vlen;
        let Some(count) = u32_at(p) else { return out };
        p += 4;
        for _ in 0..count {
            let Some(len) = u32_at(p) else { break };
            p += 4;
            let Some(raw) = head.get(p..p + len) else { break };
            p += len;
            let s = String::from_utf8_lossy(raw);
            if let Some((k, v)) = s.split_once('=') {
                out.entry(k.trim().to_uppercase()).or_insert_with(|| v.trim().to_string());
            }
        }
        out
    }

    /// ID3v2.3/2.4 text frames mapped to the Vorbis names.
    fn id3_tags(bytes: &[u8]) -> HashMap<String, String> {
        let mut out = HashMap::new();
        if bytes.len() < 10 || &bytes[..3] != b"ID3" {
            return out;
        }
        let v4 = bytes[3] == 4;
        let mut p = 10;
        while p + 10 < bytes.len().min(65536) {
            let id = &bytes[p..p + 4];
            if !id.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
                break;
            }
            let b = &bytes[p + 4..p + 8];
            let size = if v4 { ((b[0] as usize) << 21) | ((b[1] as usize) << 14) | ((b[2] as usize) << 7) | b[3] as usize } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize };
            let Some(body) = bytes.get(p + 10..p + 10 + size) else { break };
            p += 10 + size;
            if id[0] != b'T' || body.len() < 2 {
                continue;
            }
            let text = match body[0] {
                1 | 2 => {
                    let u: Vec<u16> = body[1..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    String::from_utf16_lossy(&u)
                }
                _ => String::from_utf8_lossy(&body[1..]).into_owned(),
            };
            let text = text.trim_matches(|c: char| c == '\0' || c == '\u{feff}' || c.is_whitespace()).to_string();
            let key = match id {
                b"TIT2" => "TITLE",
                b"TPE1" => "ARTIST",
                b"TALB" => "ALBUM",
                b"TCOM" => "COMPOSER",
                b"TCON" => "GENRE",
                b"TYER" | b"TDRC" | b"TDRL" => "DATE",
                _ => continue,
            };
            out.entry(key.to_string()).or_insert(text);
        }
        out
    }

    struct Sound {
        seconds: f32,
        rms_db: f32,
        onset: f32,
        zcr: f32,
        bpm: f32,
    }

    /// Length, loudness, rhythm strength, brightness and tempo, from the decoded audio.
    fn analyse(bytes: Vec<u8>) -> Option<Sound> {
        use rodio::Source;
        let dec = rodio::Decoder::try_from(std::io::Cursor::new(bytes)).ok()?;
        let rate = dec.sample_rate().get() as usize;
        let ch = dec.channels().get() as usize;
        let hop = (rate / 100).max(1); // 10 ms
        let (mut acc, mut n_in_hop, mut frame_sum, mut k) = (0f64, 0usize, 0f32, 0usize);
        let (mut energies, mut crossings, mut prev, mut total_sq, mut frames) = (Vec::new(), 0u64, 0f32, 0f64, 0u64);
        for s in dec {
            frame_sum += s;
            k += 1;
            if k < ch {
                continue;
            }
            let m = frame_sum / ch as f32;
            frame_sum = 0.0;
            k = 0;
            frames += 1;
            if (m >= 0.0) != (prev >= 0.0) {
                crossings += 1;
            }
            prev = m;
            acc += (m * m) as f64;
            total_sq += (m * m) as f64;
            n_in_hop += 1;
            if n_in_hop == hop {
                energies.push((acc / hop as f64) as f32);
                acc = 0.0;
                n_in_hop = 0;
            }
        }
        if frames == 0 || energies.len() < 200 {
            return None;
        }
        let seconds = frames as f32 / rate as f32;
        let rms_db = 10.0 * ((total_sq / frames as f64).max(1e-12)).log10() as f32;
        let zcr = crossings as f32 / seconds;
        // Onset strength: rises in log energy (the first 120 s are plenty for the tempo).
        let e = &energies[..energies.len().min(12_000)];
        let onset: Vec<f32> = e.windows(2).map(|w| ((w[1] + 1e-9).ln() - (w[0] + 1e-9).ln()).max(0.0)).collect();
        let mean_onset = onset.iter().sum::<f32>() / onset.len() as f32;
        // Tempo: autocorrelation of the onset curve over 70..180 BPM, nudged towards ~115.
        let mut best = (0f32, 100f32);
        for bpm in 70..=180 {
            let lag = (6000.0 / bpm as f32).round() as usize;
            if lag >= onset.len() {
                continue;
            }
            let n = onset.len() - lag;
            let score = (0..n).map(|t| onset[t] * onset[t + lag]).sum::<f32>() / n as f32;
            let prior = (-((bpm as f32 / 115.0).ln().powi(2)) / (2.0 * 0.4f32.powi(2))).exp();
            if score * prior > best.0 {
                best = (score * prior, bpm as f32);
            }
        }
        Some(Sound { seconds, rms_db, onset: mean_onset, zcr, bpm: best.1 })
    }

    fn family(style: &str, album: &str) -> String {
        let s = style.to_lowercase();
        let has = |w: &str| s.contains(w);
        if has("chiptune") {
            "Chiptune"
        } else if has("classical") {
            "Classical"
        } else if has("soundtrack") {
            "Cinematic"
        } else if has("world") {
            "World"
        } else if has("medieval") || has("folk") || has("fantasy") {
            "Folk"
        } else if has("game music") {
            "Game music"
        } else if has("pop") {
            "Pop"
        } else if has("rock") {
            "Rock"
        } else if has("hip-hop") || has("hip hop") {
            "Hip-hop"
        } else if has("disco") {
            "Funk"
        } else if has("jazz") || has("swing") || has("bossa") || has("ragtime") {
            "Jazz"
        } else if has("funk") {
            "Funk"
        } else if has("chill") || has("downtempo") || has("trip hop") || has("lofi") {
            "Chill"
        } else if has("ambient") || has("new age") || has("experimental") || has("desert") {
            "Ambient"
        } else if has("spook") {
            "Spooky"
        } else if has("electronic") || has("electonic") || has("dance") || has("garage") || has("synthwave") || has("step") || has("dnb") || has("drum and bass") || has("hype") || has("bouncy") {
            "Electronic"
        } else if s.is_empty() && !album.is_empty() {
            "Game music"
        } else if s.is_empty() {
            ""
        } else {
            return style.to_string();
        }
        .to_string()
    }

    /// Words in the title/album that tie a track to a season or a holiday.
    fn season_of(text: &str) -> (&'static str, bool) {
        let words: Vec<String> = text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect();
        let any = |list: &[&str]| words.iter().any(|w| list.iter().any(|k| w == k || (k.len() > 4 && w.starts_with(k))));
        let holiday = any(&["christmas", "xmas", "santa", "sleigh", "jingle", "holiday", "halloween", "spooky", "pumpkin", "carol"]);
        let season = if any(&["winter", "snow", "snowy", "frost", "frozen", "ice", "icy", "cold", "blizzard", "christmas", "xmas", "santa", "sleigh", "jingle", "december"]) {
            "Winter"
        } else if any(&["spring", "bloom", "blossom", "garden", "april", "rain", "rainy", "flowers"]) {
            "Spring"
        } else if any(&["summer", "beach", "sunny", "tropical", "island", "vacation", "surf", "heat", "july", "juillet", "picnic", "seaside"]) {
            "Summer"
        } else if any(&["autumn", "fall", "harvest", "halloween", "spooky", "pumpkin", "leaves", "october", "november"]) {
            "Fall"
        } else {
            "Any season"
        };
        (season, holiday)
    }

    /// "2024-01-24_01" on the Sketchbook album -> "Sketchbook · Jan 24, 2024 (1)"; ALL CAPS
    /// words -> Title case.
    fn nice_title(title: &str, album: &str) -> String {
        let t = title.trim();
        let date = t.get(..10).and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        if let Some(d) = date {
            let rest = t[10..].trim_start_matches(['_', '-', ' ']).trim_start_matches('0');
            let n = if rest.is_empty() { String::new() } else { format!(" ({rest})") };
            let album = if album.is_empty() { "Sketch".to_string() } else { album.to_string() };
            return format!("{album} · {}{n}", d.format("%b %-d, %Y"));
        }
        t.split(' ')
            .map(|w| {
                if w.len() > 3 && w.chars().all(|c| !c.is_lowercase()) && w.chars().any(char::is_alphabetic) {
                    let mut c = w.chars();
                    c.next().map(|f| f.to_string() + &c.as_str().to_lowercase()).unwrap_or_default()
                } else {
                    w.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Facts the files don't carry, for the five built-in tracks (docs/SHOW-AUDIO-SOURCES.md).
    fn builtin_facts(file: &str) -> Option<(&'static str, &'static str, &'static str, &'static str, &'static str)> {
        // (title, artist, album, note, source)
        Some(match file {
            "Mellow Cafe Vibe - John Bartmann.mp3" => ("Mellow Cafe Vibe", "John Bartmann", "Picnic on the Seine", "Soft guitar, upright bass and brushes", "https://freemusicarchive.org/music/John_Bartmann/picnic-on-the-seine-euro-vacation-sounds/mellow-cafe-vibe"),
            "Busted Guitar 2 - HoliznaCC0.mp3" => ("Busted Guitar 2", "HoliznaCC0", "Busted Guitar Jazz", "Relaxed electric jazz guitar", "https://freemusicarchive.org/music/holiznacc0/busted-guitar-jazz/2-jazz/"),
            "Bossa Nova - Joth.mp3" => ("Bossa Nova", "Joth", "", "Light retro bossa", "https://opengameart.org/content/bossa-nova"),
            "Moil - Ruskerdax.mp3" => ("Moil", "Ruskerdax", "", "Slow Rhodes and baritone sax", "https://opengameart.org/content/moil"),
            "Catchy Swing - Doge.mp3" => ("Catchy Swing", "Doge", "", "Brighter sax, bass and drums", "https://opengameart.org/content/catchy-swing"),
            _ => return None,
        })
    }

    #[test]
    #[ignore = "reads and analyses the whole music bundle (~800 MB); writes catalog.json"]
    fn build_music_catalog() {
        let music = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/music");
        let loops = music.join("abstraction");
        let mut files: Vec<(PathBuf, String, bool)> = Vec::new();
        for (name, _) in BUILTIN {
            files.push((music.join(name), name.to_string(), true));
        }
        let mut stack = vec![loops.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else if matches!(p.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref(), Some("ogg" | "mp3" | "flac" | "wav")) {
                    let rel = p.strip_prefix(&loops).unwrap().to_string_lossy().replace('\\', "/");
                    files.push((p, rel, false));
                }
            }
        }
        files[BUILTIN.len()..].sort_by(|a, b| a.1.cmp(&b.1));
        // The CC0 collection (many tracks from chosic.com): clean names and facts are in its
        // tracks.json, written when the tracks were brought in.
        #[derive(Deserialize)]
        struct Sheet {
            file: String,
            title: String,
            artist: String,
            album: String,
            composer: String,
            year: u32,
            style: String,
        }
        let sheet: Vec<Sheet> = serde_json::from_str(&std::fs::read_to_string(music.join("collection/tracks.json")).unwrap_or_else(|_| "[]".into())).unwrap();
        let collection_start = files.len();
        for s in &sheet {
            files.push((music.join("collection").join(&s.file), s.file.clone(), false));
        }

        let mut out: Vec<Track> = Vec::new();
        let mut sounds: Vec<Sound> = Vec::new();
        for (n, (path, file, builtin)) in files.iter().enumerate() {
            let from_sheet = n.checked_sub(collection_start).and_then(|i| sheet.get(i));
            let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{file}: {e}"));
            let tags = if bytes.starts_with(b"OggS") { vorbis_tags(&bytes) } else { id3_tags(&bytes) };
            let get = |k: &str| tags.get(k).cloned().unwrap_or_default();
            let Some(sound) = analyse(bytes) else {
                eprintln!("skipped (can't decode): {file}");
                continue;
            };
            let mut album = get("ALBUM").replace("Skktchbook", "Sketchbook");
            let mut artist = get("ARTIST");
            let mut title = get("TITLE");
            let mut style = get("GENRE");
            let (mut note, mut source) = (String::new(), "https://tallbeard.itch.io/music-loop-bundle".to_string());
            if let Some((t, a, al, n, s)) = builtin.then(|| builtin_facts(file)).flatten() {
                (title, artist, album, note, source) = (t.into(), a.into(), al.into(), n.into(), s.into());
                style = "Jazz".into();
            }
            let mut composer = get("COMPOSER");
            let mut year = get("DATE").get(..4).and_then(|y| y.parse().ok()).unwrap_or(0);
            if let Some(s) = from_sheet {
                (title, artist, album, composer, year, style) = (s.title.clone(), s.artist.clone(), s.album.clone(), s.composer.clone(), s.year, s.style.clone());
                source = "https://www.chosic.com/".into();
            }
            let folder = if *builtin { "" } else if from_sheet.is_some() { "collection" } else { "abstraction" };
            if title.is_empty() {
                title = Path::new(file).file_stem().unwrap().to_string_lossy().into_owned();
            }
            if artist.is_empty() {
                artist = "Abstraction".into();
            }
            let mut genre = family(&style, &album);
            if genre.is_empty() && from_sheet.is_some() {
                genre = "Other".into();
            }
            let (season, holiday) = season_of(&format!("{title} {album}"));
            out.push(Track {
                title: if from_sheet.is_some() { title.clone() } else { nice_title(&title, &album) },
                file: file.clone(),
                folder: folder.into(),
                builtin: *builtin,
                artist,
                album,
                composer,
                year,
                genre,
                style,
                mood: String::new(),
                energy: 0,
                bpm: sound.bpm.round() as u16,
                seconds: (sound.seconds * 10.0).round() / 10.0,
                category: if holiday { "Holiday".into() } else { String::new() },
                season: season.into(),
                note,
                license: "CC0 1.0".into(),
                source,
            });
            sounds.push(sound);
        }

        // Energy: loudness, rhythm strength and tempo, ranked across the catalog into thirds.
        let z = |v: Vec<f32>| {
            let m = v.iter().sum::<f32>() / v.len() as f32;
            let sd = (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt().max(1e-6);
            v.into_iter().map(move |x| (x - m) / sd).collect::<Vec<f32>>()
        };
        let (zr, zo, zb, zz) = (z(sounds.iter().map(|s| s.rms_db).collect()), z(sounds.iter().map(|s| s.onset).collect()), z(sounds.iter().map(|s| s.bpm).collect()), z(sounds.iter().map(|s| s.zcr).collect()));
        let score: Vec<f32> = (0..sounds.len()).map(|i| zr[i] + zo[i] * 1.2 + zb[i] * 0.5).collect();
        let mut sorted = score.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let (lo, hi) = (sorted[sorted.len() / 3], sorted[sorted.len() * 2 / 3]);
        for (i, t) in out.iter_mut().enumerate() {
            t.energy = if score[i] < lo { 1 } else if score[i] < hi { 2 } else { 3 };
            let bright = zz[i] > 0.3;
            let dark = { let s = t.style.to_lowercase(); s.contains("doom") || s.contains("spook") || s.contains("industrial") || s.contains("dark") };
            t.mood = match (dark, t.energy, bright) {
                (true, _, _) => "Dark",
                (_, 1, _) => "Calm",
                (_, 2, true) => "Bright",
                (_, 2, false) => "Easygoing",
                (_, _, true) => "Energetic",
                _ => "Driving",
            }
            .into();
            if t.category.is_empty() {
                t.category = if t.genre == "Chiptune" {
                    "Retro & playful"
                } else if dark {
                    "Dramatic"
                } else {
                    match t.energy {
                        1 => "Calm bed",
                        2 => "Forecast bed",
                        _ => "Upbeat",
                    }
                }
                .into();
            }
        }
        // Every title is unique in the app: a repeat gets its artist, then a number.
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for t in out.iter_mut() {
            if !seen.insert(t.title.to_lowercase()) {
                let with_artist = format!("{} ({})", t.title, t.artist);
                t.title = if seen.insert(with_artist.to_lowercase()) {
                    with_artist
                } else {
                    let mut n = 2;
                    while !seen.insert(format!("{} ({n})", t.title).to_lowercase()) {
                        n += 1;
                    }
                    format!("{} ({n})", t.title)
                };
                println!("renamed a repeated title to: {}", t.title);
            }
        }
        let json = serde_json::to_string_pretty(&out).unwrap();
        std::fs::write(loops.join("catalog.json"), json + "\n").unwrap();
        let mut by: BTreeMap<String, usize> = BTreeMap::new();
        for t in &out {
            *by.entry(format!("category {}", t.category)).or_default() += 1;
            *by.entry(format!("season {}", t.season)).or_default() += 1;
            *by.entry(format!("genre {}", t.genre)).or_default() += 1;
            *by.entry(format!("mood {}", t.mood)).or_default() += 1;
        }
        println!("{} tracks", out.len());
        for (k, v) in by {
            println!("{k}: {v}");
        }
    }

    #[test]
    fn titles_read_well() {
        assert_eq!(nice_title("2024-01-24_01", "Sketchbook"), "Sketchbook · Jan 24, 2024 (1)");
        assert_eq!(nice_title("2023-11-29", "Sketchbook"), "Sketchbook · Nov 29, 2023");
        assert_eq!(nice_title("Vacation Day CHILLOUT", "Sketchbook"), "Vacation Day Chillout");
        assert_eq!(season_of("Frozen Lake Sketchbook").0, "Winter");
        assert_eq!(season_of("Nice Price Voice").0, "Any season");
        assert_eq!(family("Doom Jazz", ""), "Jazz");
        assert_eq!(family("", "VGMA Challenge"), "Game music");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn catalog_reads_and_has_the_builtin_tracks() {
        let tracks = super::tracks();
        assert!(tracks.len() >= 300, "{}", tracks.len());
        assert_eq!(super::builtin().count(), 5);
        assert!(tracks.iter().all(|t| !t.title.is_empty() && !t.license.is_empty()));
        // No two tracks share a title, and the CC0 collection is in.
        let mut titles: Vec<String> = tracks.iter().map(|t| t.title.to_lowercase()).collect();
        titles.sort();
        let before = titles.len();
        titles.dedup();
        assert_eq!(before, titles.len(), "repeated titles");
        assert!(tracks.iter().filter(|t| t.folder == "collection").count() >= 49);
        assert!(tracks.iter().all(|t| !t.title.to_lowercase().contains("chosic")));
    }
}
