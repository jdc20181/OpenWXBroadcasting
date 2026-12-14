//! Smooth radar loops (CWXB-175): while the loop plays, the map engine blends from the radar
//! frame on screen to the next one instead of cutting. Only a step of the loop blends (the same
//! map with a different radar frame visible). Panning, zooming and any other map change cut, as
//! before. With the switch off nothing here runs.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Style key that turns blending on. It is the app's own, so it is removed before the style
/// reaches the renderer.
pub const KEY: &str = "cwx-smooth-loop";

/// The blend takes this share of the time between loop steps, so each frame is still seen whole.
const SHARE: f32 = 0.6;
const LONGEST: Duration = Duration::from_millis(400);
const SHORTEST: Duration = Duration::from_millis(80);

#[derive(Default)]
pub struct LoopFade {
    on: bool,
    last_step: Option<Instant>,
    from: Option<Arc<Vec<u8>>>,
    started: Option<Instant>,
    length: Duration,
}

impl LoopFade {
    /// Reads and removes the app's switch from a style.
    pub fn take_flag(&mut self, mut style: Value) -> Value {
        self.on = style.as_object_mut().and_then(|o| o.remove(KEY)).is_some_and(|v| v == Value::Bool(true));
        if !self.on {
            self.cancel();
        }
        style
    }

    /// The map got a new style; `shown` is the picture on screen for the same camera. Starts a
    /// blend when the change is one step of the radar loop, otherwise stops any blend.
    pub fn style_changed(&mut self, old: &Value, new: &Value, shown: Option<Arc<Vec<u8>>>) {
        self.cancel();
        if !self.on || !is_loop_step(old, new) {
            return;
        }
        let now = Instant::now();
        let gap = self.last_step.replace(now).map_or(Duration::from_millis(450), |t| now - t);
        self.length = gap.mul_f32(SHARE).clamp(SHORTEST, LONGEST);
        self.from = shown;
    }

    pub fn cancel(&mut self) {
        self.from = None;
        self.started = None;
    }

    pub fn running(&self) -> bool {
        self.from.is_some()
    }

    /// Blends the last picture into the newly drawn one. The clock starts with the first picture
    /// drawn after the step.
    pub fn apply(&mut self, pixels: &mut [u8]) {
        let Some(from) = self.from.as_ref().filter(|f| f.len() == pixels.len()) else {
            self.cancel();
            return;
        };
        // Half a frame in, so the first picture already moves.
        let elapsed = self.started.get_or_insert_with(Instant::now).elapsed() + Duration::from_millis(16);
        if elapsed >= self.length {
            self.cancel();
            return;
        }
        let t = elapsed.as_secs_f32() / self.length.as_secs_f32();
        mix(from, pixels, (t * 256.0) as u16);
    }
}

/// `to` becomes `from` + (to - from) * k / 256.
fn mix(from: &[u8], to: &mut [u8], k: u16) {
    let k = k.min(256);
    for (b, a) in to.iter_mut().zip(from) {
        *b = ((*a as u16 * (256 - k) + *b as u16 * k) >> 8) as u8;
    }
}

/// Whether two styles are the same map with a different radar frame visible: the same sources
/// and layers, where only the opacity of `radar-` layers differs.
fn is_loop_step(old: &Value, new: &Value) -> bool {
    if old["sources"] != new["sources"] {
        return false;
    }
    let (Some(a), Some(b)) = (old["layers"].as_array(), new["layers"].as_array()) else { return false };
    if a.len() != b.len() {
        return false;
    }
    let mut moved = false;
    for (x, y) in a.iter().zip(b) {
        if x == y {
            continue;
        }
        if x["id"] != y["id"] || !x["id"].as_str().is_some_and(|id| id.starts_with("radar-")) {
            return false;
        }
        // One of the two is hidden; a change of the radar's own opacity isn't a step.
        let opacity = |l: &Value| l["paint"]["raster-opacity"].as_f64().unwrap_or(0.0);
        if opacity(x) > 0.0 && opacity(y) > 0.0 {
            return false;
        }
        moved = true;
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::RadarIndex;
    use crate::map::scene::MapScene;
    use crate::map::style::build_style;

    fn index() -> RadarIndex {
        let mut index = RadarIndex::default();
        index.radar.past = [600, 1200, 1800].map(|time| crate::data::RadarFrame { time, ..Default::default() }).to_vec();
        index
    }

    fn style(scene: &MapScene, time: i64) -> Value {
        build_style(scene, Some(&index()), Some(time), "https://example.test", 0)
    }

    #[test]
    fn only_a_loop_step_blends() {
        let mut scene = MapScene::default();
        assert!(style(&scene, 600).get(KEY).is_none());
        scene.radar.smooth_loop = true;
        let mut fade = LoopFade::default();
        let one = fade.take_flag(style(&scene, 600));
        let two = fade.take_flag(style(&scene, 1200));
        assert!(fade.on && one.get(KEY).is_none());
        assert!(is_loop_step(&one, &two));
        assert!(!is_loop_step(&one, &one));
        let mut faint = scene.clone();
        faint.radar.opacity = 0.4;
        assert!(!is_loop_step(&one, &style(&faint, 600)));
        let mut no_labels = scene.clone();
        no_labels.labels = !scene.labels;
        assert!(!is_loop_step(&one, &style(&no_labels, 1200)));

        let shown = Some(Arc::new(vec![0u8; 8]));
        fade.style_changed(&one, &two, shown.clone());
        assert!(fade.running());
        let mut pixels = vec![200u8; 8];
        fade.apply(&mut pixels);
        assert!(pixels[0] > 0 && pixels[0] < 200, "{pixels:?}");
        std::thread::sleep(LONGEST + Duration::from_millis(20));
        let mut pixels = vec![200u8; 8];
        fade.apply(&mut pixels);
        assert_eq!(pixels, vec![200u8; 8]);
        assert!(!fade.running());
        // Switched off: the same step cuts.
        scene.radar.smooth_loop = false;
        let off = fade.take_flag(style(&scene, 1200));
        fade.style_changed(&one, &off, shown);
        assert!(!fade.running());
    }

    #[test]
    fn mix_ends_are_exact() {
        let from = [10u8, 200, 0, 255];
        let mut to = [250u8, 20, 255, 255];
        mix(&from, &mut to, 0);
        assert_eq!(to, from);
        let mut to = [250u8, 20, 255, 255];
        mix(&from, &mut to, 256);
        assert_eq!(to, [250, 20, 255, 255]);
    }

    /// Cost of one 1080p blend: `cargo test -- --ignored loop_fade_speed --nocapture`.
    #[test]
    #[ignore]
    fn loop_fade_speed() {
        let from = vec![40u8; 1920 * 1080 * 4];
        let mut to = vec![180u8; 1920 * 1080 * 4];
        let start = Instant::now();
        for k in 0..100u16 {
            mix(&from, &mut to, 100 + k);
        }
        eprintln!("1080p blend: {:.2} ms", start.elapsed().as_secs_f32() * 10.0);
    }

    /// The real renderer on live radar, no window (network): steps between an old and the newest
    /// frame and counts the different pictures drawn, with the switch off and on.
    /// `FADE_VIEW=35.2,-76.2,6 cargo test -- --ignored loop_fade_live --nocapture`
    #[test]
    #[ignore]
    fn loop_fade_live() {
        let view = std::env::var("FADE_VIEW").unwrap_or_else(|_| "35.2,-76.2,6".into());
        let v: Vec<f64> = view.split(',').map(|n| n.parse().unwrap()).collect();
        let api = crate::config::Settings::default().api_base;
        let index = crate::net::runtime().block_on(crate::net::radar_index(api.clone())).expect("radar index");
        let times: Vec<i64> = index.radar.past.iter().map(|f| f.time).collect();
        let (old, new) = (times[0], *times.last().unwrap());
        let mut counts = Vec::new();
        for smooth in [false, true] {
            let mut scene = MapScene { view: crate::config::GeoView { lat: v[0], lon: v[1], zoom: v[2] }, ..Default::default() };
            scene.radar.smooth_loop = smooth;
            scene.radar.opacity = 1.0;
            let style = |t| build_style(&scene, Some(&index), Some(t), &api, 0);
            let engine = crate::map::engine::MapEngine::start_local(style(old), scene.view, 1920, 1080);
            // Let every frame's tiles load, showing each end once.
            for t in [new, old] {
                std::thread::sleep(Duration::from_secs(12));
                engine.set_style(style(t));
            }
            std::thread::sleep(Duration::from_secs(6));
            let before = engine.latest().expect("picture");
            engine.set_style(style(new));
            let (start, mut seen) = (Instant::now(), Vec::new());
            let mut serial = before.serial;
            while start.elapsed() < Duration::from_millis(1500) {
                if let Some(f) = engine.latest().filter(|f| f.serial != serial) {
                    serial = f.serial;
                    seen.push((start.elapsed().as_millis(), f.rgba));
                }
                std::thread::sleep(Duration::from_millis(3));
            }
            let last = seen.last().expect("the step drew a new picture").1.clone();
            // How far each picture is from the old one to the new one, 0 to 1.
            let gap = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as u64).sum::<u64>();
            let whole = gap(&before.rgba, &last);
            assert!(whole > 0, "no echoes changed in this view: pick another FADE_VIEW");
            let path: Vec<(u128, f32)> = seen.iter().map(|(ms, p)| (*ms, (gap(&before.rgba, p) as f64 / whole as f64) as f32)).collect();
            eprintln!("smooth {smooth}: {path:.2?}");
            counts.push(path.iter().filter(|(_, k)| *k > 0.03 && *k < 0.97).count());
        }
        assert!(counts[0] <= 1 && counts[1] >= 4, "in-between pictures: {counts:?}");
    }
}
