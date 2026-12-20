//! Process isolation stage 2 (CWXB-219): what the studio tells the on-air process so it can draw
//! Program itself. The studio keeps its own compositor (Map Studio, previews, and the fallback);
//! a mirror thread copies every Program change to the on-air process, which runs its own
//! compositor and map renderers from it. If the studio freezes or crashes, Program keeps playing
//! there (clock, wind, graphics, crawl, transitions in progress) and the stream and the Program
//! window carry on.
//!
//! Pieces:
//! - `ProgramWire`: the Program state (scene, source, black, transitions, overlays, captions,
//!   ticker, graphic state). Times cross as Unix milliseconds so both sides agree.
//! - Settings: sent as JSON when the studio's settings change.
//! - Weather data: written to files in the run folder (MessagePack), split so the big model
//!   grids are written only when they change; a small manifest goes over the link.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, OnceLock, Weak},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

use crate::{
    data::WxSnapshot,
    gfx::model::GraphicDoc,
    map::scene::MapScene,
    program::{ActiveTransition, ProgramSource, ProgramState},
    show::Transition,
};

// ------------------------------------------------------------------- clock ---

fn anchor() -> (Instant, i64) {
    static A: OnceLock<(Instant, i64)> = OnceLock::new();
    *A.get_or_init(|| (Instant::now(), SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)))
}

/// An `Instant` as Unix milliseconds (stable for the same instant: no jitter between sends).
pub fn to_ms(t: Instant) -> i64 {
    let (i0, ms0) = anchor();
    if t >= i0 {
        ms0 + t.duration_since(i0).as_millis() as i64
    } else {
        ms0 - i0.duration_since(t).as_millis() as i64
    }
}

/// Unix milliseconds back to this process's `Instant`.
pub fn from_ms(ms: i64) -> Instant {
    let (i0, ms0) = anchor();
    let d = std::time::Duration::from_millis((ms - ms0).unsigned_abs());
    if ms >= ms0 {
        i0 + d
    } else {
        i0.checked_sub(d).unwrap_or(i0)
    }
}

// ------------------------------------------------------------ Program state ---

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SourceWire {
    LiveMap,
    Graphic(GraphicDoc),
    /// Media library filename.
    Clip(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgramWire {
    pub live_map: MapScene,
    pub radar_time: Option<i64>,
    pub refresh_key: i64,
    pub radar_earliest: Option<i64>,
    pub map_overlay: Option<GraphicDoc>,
    pub map_overlay_slots: [Option<(GraphicDoc, i64)>; 2],
    pub map_overlay_started: i64,
    pub map_overlay_out: Option<(GraphicDoc, i64)>,
    pub source: SourceWire,
    pub source_started: i64,
    pub transition: Option<(Transition, i64, f32)>,
    pub black: bool,
    pub black_since: i64,
    pub blip_started: i64,
    pub caption: Option<(String, bool, f32)>,
    pub ticker: Option<String>,
    pub graphic_state: String,
    pub hidden_layers: Vec<String>,
    pub paused_at: Option<f32>,
}

impl ProgramWire {
    pub fn of(p: &ProgramState) -> Self {
        Self {
            live_map: p.live_map.clone(),
            radar_time: p.radar_time,
            refresh_key: p.refresh_key,
            radar_earliest: p.radar_earliest,
            map_overlay: p.map_overlay.clone(),
            map_overlay_slots: p.map_overlay_slots.each_ref().map(|s| s.as_ref().map(|(d, t)| (d.clone(), to_ms(*t)))),
            map_overlay_started: to_ms(p.map_overlay_started),
            map_overlay_out: p.map_overlay_out.as_ref().map(|(d, t)| (d.clone(), to_ms(*t))),
            source: match &p.source {
                ProgramSource::LiveMap => SourceWire::LiveMap,
                ProgramSource::Graphic(d) => SourceWire::Graphic(d.clone()),
                ProgramSource::Clip(c) => SourceWire::Clip(c.name.clone()),
            },
            source_started: to_ms(p.source_started),
            transition: p.transition.as_ref().map(|t| (t.kind, to_ms(t.started), t.seconds)),
            black: p.black,
            black_since: to_ms(p.black_since),
            blip_started: to_ms(p.blip_started),
            caption: p.caption.clone(),
            ticker: p.ticker.clone(),
            graphic_state: p.graphic_state.clone(),
            hidden_layers: p.hidden_layers.clone(),
            paused_at: p.paused_at,
        }
    }

    /// Writes this state into the on-air process's own Program. `clips` keeps loaded clips by name
    /// (loading one takes a moment; a missing clip shows black like in the studio).
    pub fn apply(&self, p: &mut ProgramState, clips: &mut HashMap<String, Arc<crate::clip::Clip>>) {
        p.live_map = self.live_map.clone();
        p.radar_time = self.radar_time;
        p.refresh_key = self.refresh_key;
        p.radar_earliest = self.radar_earliest;
        p.map_overlay = self.map_overlay.clone();
        p.map_overlay_slots = self.map_overlay_slots.each_ref().map(|s| s.as_ref().map(|(d, t)| (d.clone(), from_ms(*t))));
        p.map_overlay_started = from_ms(self.map_overlay_started);
        p.map_overlay_out = self.map_overlay_out.as_ref().map(|(d, t)| (d.clone(), from_ms(*t)));
        p.source = match &self.source {
            SourceWire::LiveMap => ProgramSource::LiveMap,
            SourceWire::Graphic(d) => ProgramSource::Graphic(d.clone()),
            SourceWire::Clip(name) => {
                let clip = clips.get(name).cloned().or_else(|| match crate::clip::Clip::load(name) {
                    Ok(c) => {
                        let c = Arc::new(c);
                        clips.clear();
                        clips.insert(name.clone(), c.clone());
                        Some(c)
                    }
                    Err(e) => {
                        log::warn!("on-air process: clip {name}: {e:#}");
                        None
                    }
                });
                match clip {
                    Some(c) => ProgramSource::Clip(c),
                    None => ProgramSource::LiveMap,
                }
            }
        };
        p.source_started = from_ms(self.source_started);
        p.transition = self.transition.map(|(kind, started, seconds)| ActiveTransition { kind, started: from_ms(started), seconds });
        p.black = self.black;
        p.black_since = from_ms(self.black_since);
        p.blip_started = from_ms(self.blip_started);
        p.caption = self.caption.clone();
        p.ticker = self.ticker.clone();
        p.graphic_state = self.graphic_state.clone();
        p.hidden_layers = self.hidden_layers.clone();
        p.paused_at = self.paused_at;
        p.idle = false;
        p.preview = None;
    }
}

// --------------------------------------------------------------- weather data ---

/// Which data files make up the current snapshot (ids change when a part changes).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DataManifest {
    pub light: u64,
    pub grid: u64,
    pub models: [u64; crate::futurecast::Source::COUNT],
    pub history: u64,
}

fn part_path(dir: &std::path::Path, kind: &str, id: u64) -> PathBuf {
    dir.join(format!("data-{kind}-{id}.mpk"))
}

fn write_part<T: Serialize>(dir: &std::path::Path, kind: &str, id: u64, value: &T) -> Result<()> {
    let bytes = rmp_serde::to_vec_named(value).with_context(|| format!("encode {kind}"))?;
    let path = part_path(dir, kind, id);
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

fn read_part<T: for<'de> Deserialize<'de>>(dir: &std::path::Path, kind: &str, id: u64) -> Result<T> {
    let bytes = std::fs::read(part_path(dir, kind, id)).with_context(|| format!("read {kind} {id}"))?;
    rmp_serde::from_slice(&bytes).with_context(|| format!("decode {kind} {id}"))
}

/// One heavy part (a grid, a model loop, a history event): written once per new value.
struct Part<T> {
    seen: Weak<T>,
    id: u64,
}

impl<T> Default for Part<T> {
    fn default() -> Self {
        Self { seen: Weak::new(), id: 0 }
    }
}

impl<T: Serialize> Part<T> {
    /// The id for `value`, writing it first when it's new. A `Weak` keeps the old allocation's
    /// address from being reused, so "same pointer" really means "same value".
    fn sync(&mut self, dir: &std::path::Path, kind: &str, value: Option<&Arc<T>>, next_id: &mut u64) -> Result<u64> {
        let Some(value) = value else {
            self.seen = Weak::new();
            self.id = 0;
            return Ok(0);
        };
        if self.seen.upgrade().is_some_and(|old| Arc::ptr_eq(&old, value)) {
            return Ok(self.id);
        }
        *next_id += 1;
        let id = *next_id;
        write_part(dir, kind, id, value.as_ref())?;
        let old = self.id;
        self.seen = Arc::downgrade(value);
        self.id = id;
        // The previous file stays until the next change, so the on-air process can finish reading it.
        if old != 0 {
            let _ = std::fs::remove_file(part_path(dir, kind, old));
        }
        Ok(id)
    }
}

/// Studio side: turns snapshots into data files.
pub struct DataWriter {
    dir: PathBuf,
    seen: Weak<WxSnapshot>,
    next_id: u64,
    light_id: u64,
    grid: Part<crate::grid::WxGrid>,
    models: [Part<crate::futurecast::ModelLoop>; crate::futurecast::Source::COUNT],
    history: Part<crate::history::Event>,
    pub manifest: DataManifest,
}

impl DataWriter {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, seen: Weak::new(), next_id: 0, light_id: 0, grid: Part::default(), models: Default::default(), history: Part::default(), manifest: DataManifest::default() }
    }

    /// Writes what changed; Some(manifest) when anything did.
    pub fn sync(&mut self, data: &Arc<WxSnapshot>) -> Result<Option<DataManifest>> {
        if self.seen.upgrade().is_some_and(|old| Arc::ptr_eq(&old, data)) {
            return Ok(None);
        }
        // Start ids after a unique base so files of a restarted studio never collide.
        if self.next_id == 0 {
            self.next_id = (to_ms(Instant::now()) as u64) << 8;
        }
        std::fs::create_dir_all(&self.dir)?;
        let dir = self.dir.clone();
        let grid = self.grid.sync(&dir, "grid", data.grid.as_ref(), &mut self.next_id)?;
        let mut models = [0u64; crate::futurecast::Source::COUNT];
        for (i, part) in self.models.iter_mut().enumerate() {
            models[i] = part.sync(&dir, "model", data.models[i].as_ref(), &mut self.next_id)?;
        }
        let history = self.history.sync(&dir, "history", data.history_event.as_ref(), &mut self.next_id)?;
        let mut light = data.as_ref().clone();
        light.grid = None;
        light.models = Default::default();
        light.history_event = None;
        self.next_id += 1;
        let id = self.next_id;
        write_part(&dir, "light", id, &light)?;
        if self.light_id != 0 {
            let _ = std::fs::remove_file(part_path(&dir, "light", self.light_id));
        }
        self.light_id = id;
        self.seen = Arc::downgrade(data);
        self.manifest = DataManifest { light: id, grid, models, history };
        Ok(Some(self.manifest.clone()))
    }
}

/// On-air side: rebuilds snapshots from the files, keeping heavy parts it already has.
pub struct DataReader {
    dir: PathBuf,
    grid: Option<(u64, Arc<crate::grid::WxGrid>)>,
    models: [Option<(u64, Arc<crate::futurecast::ModelLoop>)>; crate::futurecast::Source::COUNT],
    history: Option<(u64, Arc<crate::history::Event>)>,
}

fn keep<T: for<'de> Deserialize<'de>>(dir: &std::path::Path, slot: &mut Option<(u64, Arc<T>)>, kind: &str, id: u64) -> Result<Option<Arc<T>>> {
    if id == 0 {
        *slot = None;
        return Ok(None);
    }
    if let Some((have, v)) = slot.as_ref() {
        if *have == id {
            return Ok(Some(v.clone()));
        }
    }
    let v = Arc::new(read_part::<T>(dir, kind, id)?);
    *slot = Some((id, v.clone()));
    Ok(Some(v))
}

impl DataReader {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, grid: None, models: Default::default(), history: None }
    }

    pub fn load(&mut self, m: &DataManifest) -> Result<WxSnapshot> {
        let dir = self.dir.clone();
        let mut snap: WxSnapshot = read_part(&dir, "light", m.light)?;
        snap.grid = keep(&dir, &mut self.grid, "grid", m.grid)?;
        for i in 0..crate::futurecast::Source::COUNT {
            snap.models[i] = keep(&dir, &mut self.models[i], "model", m.models[i])?;
        }
        snap.history_event = keep(&dir, &mut self.history, "history", m.history)?;
        Ok(snap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instants_cross_as_the_same_moment() {
        let t = Instant::now() - std::time::Duration::from_millis(1500);
        let back = from_ms(to_ms(t));
        let diff = if back > t { back - t } else { t - back };
        assert!(diff < std::time::Duration::from_millis(2), "{diff:?}");
        assert_eq!(to_ms(t), to_ms(t), "stable between sends");
    }

    #[test]
    fn program_state_round_trips() {
        let settings = Arc::new(crate::config::Settings::default());
        let mut p = ProgramState::new(settings.clone(), MapScene::from_settings(&settings));
        p.black = true;
        p.caption = Some(("Tornado warning".into(), false, 1.2));
        p.ticker = Some("crawl".into());
        p.transition = Some(ActiveTransition { kind: Transition::Fade, started: Instant::now(), seconds: 0.5 });
        let wire = ProgramWire::of(&p);
        let json = serde_json::to_string(&wire).unwrap();
        let back: ProgramWire = serde_json::from_str(&json).unwrap();
        assert_eq!(back, wire);
        let mut q = ProgramState::new(settings, MapScene::default());
        back.apply(&mut q, &mut HashMap::new());
        assert!(q.black);
        assert_eq!(q.caption, p.caption);
        assert_eq!(ProgramWire::of(&q), wire, "applying and reading back gives the same state");
    }

    #[test]
    fn data_parts_write_once_and_reload() {
        let dir = std::env::temp_dir().join(format!("cwx-wire-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut snap = WxSnapshot::default();
        snap.local_alerts.push(crate::data::Alert { event: "Tornado Warning".into(), ..Default::default() });
        snap.climate.models.push(crate::climate::ModelRun { name: "GFS", days: Vec::new() });
        let snap = Arc::new(snap);
        let mut w = DataWriter::new(dir.clone());
        let m = w.sync(&snap).unwrap().expect("first write");
        assert!(w.sync(&snap).unwrap().is_none(), "unchanged snapshot is not written again");
        let mut r = DataReader::new(dir.clone());
        let back = r.load(&m).unwrap();
        assert_eq!(back.local_alerts[0].event, "Tornado Warning");
        assert_eq!(back.climate.models[0].name, "GFS");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
