//! "BROUGHT TO YOU BY" + the sponsor's logo in the alert crawl's label box (Settings > Branding &
//! sponsors, On-Air tab). Off by default. Every few minutes the red "WEATHER ALERTS" label eases
//! up and out while the sponsor card eases into the same box for a few seconds, then back. A new alert cancels it at once and holds it off
//! until the alert has run its normal cycle; then the rotation resumes.

use std::sync::{Mutex, OnceLock};

use crate::gfx::model::{Fill, GraphicDoc, LayerKind};

/// Fade/slide time each way, seconds.
pub const FADE: f64 = 0.6;
/// How long a new alert keeps the label to itself (one crawl cycle), seconds.
pub const ALERT_CYCLE: f64 = 90.0;

/// The scheduler, in seconds on any monotonic clock (testable without real time).
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub interval: f64,
    pub show: f64,
    next_start: f64,
    blocked_until: f64,
}

impl Slot {
    pub fn new(interval: f64, show: f64, now: f64) -> Self {
        Self { interval, show, next_start: now + interval, blocked_until: f64::MIN }
    }

    /// A new alert arrived: the sponsor is cancelled now and waits for the alert's cycle.
    pub fn alert(&mut self, now: f64, cycle: f64) {
        self.blocked_until = now + cycle;
        if self.next_start < self.blocked_until {
            self.next_start = self.blocked_until;
        }
    }

    /// 0 = alert label, 1 = sponsor box, between = animating.
    pub fn phase(&mut self, now: f64) -> f32 {
        if now < self.blocked_until {
            return 0.0;
        }
        while now >= self.next_start + self.show {
            self.next_start += self.show + self.interval;
        }
        let t = now - self.next_start;
        if t < 0.0 {
            0.0
        } else if t < FADE {
            (t / FADE) as f32
        } else if t < self.show - FADE {
            1.0
        } else {
            ((self.show - t) / FADE).clamp(0.0, 1.0) as f32
        }
    }
}

struct State {
    slot: Option<Slot>,
    sponsor: String,
    /// Sponsor logo file name in the media library.
    logo: Option<String>,
    epoch: std::time::Instant,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(State { slot: None, sponsor: String::new(), logo: None, epoch: std::time::Instant::now() }))
}

fn now(s: &State) -> f64 {
    s.epoch.elapsed().as_secs_f64()
}

/// Follow the settings and the sponsor on air (called on the app tick).
pub fn configure(on: bool, every_minutes: u32, seconds: u32, sponsor: Option<(String, Option<String>)>) {
    let Ok(mut s) = state().lock() else { return };
    let t = now(&s);
    let (name, logo) = sponsor.unwrap_or_default();
    s.sponsor = name;
    s.logo = logo;
    let (interval, show) = (f64::from(every_minutes.max(1)) * 60.0, f64::from(seconds.clamp(4, 60)));
    if !on || s.sponsor.trim().is_empty() {
        s.slot = None;
        return;
    }
    match s.slot.as_mut() {
        Some(slot) if slot.interval == interval && slot.show == show => {}
        _ => s.slot = Some(Slot::new(interval, show, t)),
    }
}

/// A new alert reached the crawl.
pub fn alert() {
    if let Ok(mut s) = state().lock() {
        let t = now(&s);
        if let Some(slot) = s.slot.as_mut() {
            slot.alert(t, ALERT_CYCLE);
        }
    }
}

/// The crawl doc with the sponsor box blended in, or None when nothing changes.
pub fn apply(doc: &GraphicDoc) -> Option<GraphicDoc> {
    let (phase, sponsor, logo) = {
        let mut s = state().lock().ok()?;
        let t = now(&s);
        let p = s.slot.as_mut()?.phase(t);
        (p, s.sponsor.clone(), s.logo.clone())
    };
    if phase <= 0.0 || !doc.layers.iter().any(|l| l.name == "Crawl label") {
        return None;
    }
    Some(blend(doc, phase, &sponsor, logo.as_deref()))
}

/// Ease in and out, so the swap starts and lands softly.
fn ease(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    p * p * (3.0 - 2.0 * p)
}

/// The "WEATHER ALERTS" label slides up and fades out while a white "BROUGHT TO YOU BY" card
/// with the sponsor's logo slides up into the same box; then the reverse. Without a logo the
/// sponsor's name is shown instead.
pub fn blend(doc: &GraphicDoc, phase: f32, sponsor: &str, logo: Option<&str>) -> GraphicDoc {
    let e = ease(phase);
    let mut out = doc.clone();
    let Some(base) = out.layers.iter().find(|l| l.name == "Crawl label").cloned() else {
        return out;
    };
    let text_base = out.layers.iter().find(|l| l.name == "Crawl label text").cloned();
    // The label fades in place (moving it would poke out above its box); the card rises from
    // the bottom edge of the frame into the box.
    for layer in out.layers.iter_mut().filter(|l| l.name == "Crawl label" || l.name == "Crawl label text") {
        layer.opacity *= 1.0 - e;
    }
    let (x, y, w, h) = (base.x, base.y + base.h * (1.0 - e), base.w, base.h);
    let place = |mut l: crate::gfx::model::Layer, id: &str, ly: f32, lh: f32| {
        l.id = format!("{}-sponsor-{id}", base.id);
        l.name = format!("Crawl sponsor {id}");
        l.anim_in = Default::default();
        l.opacity = base.opacity * e;
        (l.x, l.y, l.w, l.h) = (x + 12.0, y + ly, w - 24.0, lh);
        l
    };
    let mut card = place(base.clone(), "card", 0.0, h);
    (card.x, card.w) = (x, w);
    if let LayerKind::Rect { fill, .. } = &mut card.kind {
        *fill = Fill::linear("#FFFFFF", "#E9EDF2", 90.0);
    }
    let mut added = vec![card];
    if let Some(t) = text_base {
        let has_logo = logo.is_some_and(|l| !l.trim().is_empty());
        let mut kicker = place(t.clone(), "kicker", 6.0, if has_logo { 22.0 } else { 30.0 });
        if let LayerKind::Text { text, size, color, wrap, auto_fit, .. } = &mut kicker.kind {
            *text = "BROUGHT TO YOU BY".into();
            *size = 15.0;
            *color = "#3A4452".into();
            *wrap = false;
            *auto_fit = true;
        }
        added.push(kicker);
        if let Some(media) = logo.filter(|_| has_logo) {
            let mut img = place(t, "logo", 30.0, h - 36.0);
            img.kind = LayerKind::Image { media: media.to_string(), fit: crate::gfx::model::ImageFit::Contain };
            added.push(img);
        } else {
            let mut name = place(t, "name", 34.0, h - 40.0);
            if let LayerKind::Text { text, size, color, wrap, auto_fit, .. } = &mut name.kind {
                *text = sponsor.to_uppercase();
                *size = 26.0;
                *color = "#111827".into();
                *wrap = false;
                *auto_fit = true;
            }
            added.push(name);
        }
    }
    out.layers.extend(added);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_on_interval_for_duration() {
        let mut s = Slot::new(180.0, 12.0, 0.0);
        assert_eq!(s.phase(10.0), 0.0);
        assert_eq!(s.phase(179.0), 0.0);
        assert!(s.phase(180.3) > 0.0 && s.phase(180.3) < 1.0, "fading in");
        assert_eq!(s.phase(185.0), 1.0);
        assert!(s.phase(191.7) < 1.0, "fading out");
        assert_eq!(s.phase(193.0), 0.0);
        // Next one an interval after the last ended.
        assert_eq!(s.phase(300.0), 0.0);
        assert_eq!(s.phase(192.0 + 180.0 + 5.0), 1.0);
    }

    #[test]
    fn alert_cancels_and_resumes_after_cycle() {
        let mut s = Slot::new(180.0, 12.0, 0.0);
        assert_eq!(s.phase(185.0), 1.0);
        s.alert(185.0, 90.0);
        assert_eq!(s.phase(185.0), 0.0, "cancelled at once");
        assert_eq!(s.phase(270.0), 0.0, "held during the alert");
        // Resumes right after the alert's cycle.
        assert_eq!(s.phase(275.0 + 5.0), 1.0);
        assert_eq!(s.phase(275.0 + 20.0), 0.0);
    }

    /// Visual check: the crawl label at phase 0 / 0.5 / 1, with a stand-in logo (the station
    /// wordmark) and name-only. `CWX_CRAWL_PNG_DIR=<dir> cargo test crawl_sponsor_render -- --ignored`
    #[test]
    #[ignore]
    fn crawl_sponsor_render() {
        let Ok(dir) = std::env::var("CWX_CRAWL_PNG_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc = crate::gfx::templates::build_classic("alert_crawl").expect("crawl template");
        let settings = crate::config::Settings::default();
        let data = crate::data::WxSnapshot::default();
        for (name, phase, logo) in [("off", 0.0, Some("{{brand}}")), ("mid", 0.5, Some("{{brand}}")), ("logo", 1.0, Some("{{brand}}")), ("name", 1.0, None)] {
            let b = blend(&doc, phase, "Lovin' Livin' Daycare and Boarding", logo);
            let pm = crate::program::render_graphic_mode(&b, &settings, &data, 10_000., 1920, 1080, None, crate::gfx::check::PreviewData::Sample);
            pm.save_png(dir.join(format!("crawl-{name}.png"))).unwrap();
        }
    }

    #[test]
    fn blend_adds_sponsor_layers() {
        let doc = crate::gfx::templates::build_classic("alert_crawl").expect("crawl template");
        let label_box = doc.layers.iter().find(|l| l.name == "Crawl label").unwrap().clone();
        // With a logo: card + "BROUGHT TO YOU BY" + logo, inside the label box; label hidden.
        let b = blend(&doc, 1.0, "Acme Hardware", Some("acme.png"));
        assert_eq!(b.layers.len(), doc.layers.len() + 3);
        assert!(b.layers.iter().any(|l| matches!(&l.kind, LayerKind::Text { text, .. } if text == "BROUGHT TO YOU BY")));
        let logo = b.layers.iter().find(|l| matches!(&l.kind, LayerKind::Image { media, .. } if media == "acme.png")).expect("logo layer");
        assert!(logo.x >= label_box.x && logo.x + logo.w <= label_box.x + label_box.w);
        assert!(logo.y >= label_box.y && logo.y + logo.h <= label_box.y + label_box.h);
        let label = b.layers.iter().find(|l| l.name == "Crawl label text").unwrap();
        assert_eq!(label.opacity, 0.0);
        // Without a logo the name shows instead.
        let n = blend(&doc, 1.0, "Acme Hardware", None);
        assert!(n.layers.iter().any(|l| matches!(&l.kind, LayerKind::Text { text, .. } if text == "ACME HARDWARE")));
        // Halfway through the swap both are partly visible and the card is still sliding in.
        let mid = blend(&doc, 0.5, "Acme Hardware", Some("acme.png"));
        let card = mid.layers.iter().find(|l| l.name == "Crawl sponsor card").unwrap();
        assert!(card.opacity > 0.0 && card.opacity < 1.0 && card.y > label_box.y);
        // At phase 0 nothing of the sponsor shows and the label is untouched.
        let off = blend(&doc, 0.0, "Acme Hardware", Some("acme.png"));
        assert!(off.layers.iter().filter(|l| l.name.starts_with("Crawl sponsor")).all(|l| l.opacity == 0.0));
        assert_eq!(off.layers.iter().find(|l| l.name == "Crawl label").unwrap().y, label_box.y);
    }
}
