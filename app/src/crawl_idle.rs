//! The crawl when there are no weather alerts (CWXB-147, 24/7 channel mode): instead of "No
//! active weather alerts", it rotates a regional forecast and the current conditions, Weather
//! Channel style, and the red "WEATHER ALERTS" label becomes the station's logo or a label the
//! station sets. Sponsors keep rotating in the label box (crawl_sponsor.rs). The moment an alert
//! is active the crawl is the alert crawl again.
//!
//! On while 24/7 channel mode runs, or always when Settings > Branding & sponsors turns it on.

use std::sync::{Mutex, OnceLock};

use crate::gfx::{
    bind::Bindings,
    model::{Fill, GraphicDoc, LayerKind},
};

/// What the idle crawl shows right now (None = the normal alert crawl).
#[derive(Clone, Debug, PartialEq)]
pub struct Idle {
    pub text: String,
    /// Label box text when there's no logo ("WEATHER", the station's short name, ...).
    pub label: String,
    /// Media-library logo shown in the label box instead of text.
    pub logo: Option<String>,
}

fn cell() -> &'static Mutex<Option<Idle>> {
    static C: OnceLock<Mutex<Option<Idle>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

/// Set (or clear) what the idle crawl shows. Called from the app tick.
pub fn set(idle: Option<Idle>) {
    if let Ok(mut c) = cell().lock() {
        if *c != idle {
            *c = idle;
        }
    }
}

pub fn current() -> Option<Idle> {
    cell().lock().ok().and_then(|c| c.clone())
}

/// Which line is up: forecast and conditions take turns every `minutes`.
pub fn forecast_turn(elapsed_secs: u64, minutes: u32) -> bool {
    (elapsed_secs / (u64::from(minutes.max(1)) * 60)) % 2 == 0
}

/// "REGIONAL FORECAST • TODAY: Jasper 54°/38° Partly Cloudy • Huntingburg 55°/37° Sunny • ..."
/// from the coverage towns; the home forecast when there are none.
pub fn forecast_line(b: &Bindings) -> String {
    let get = |k: &str| b.get(k).unwrap_or("").trim().to_string();
    let day = get("covday0.short");
    let mut towns = Vec::new();
    for i in 0..8 {
        let name = get(&format!("cov{i}.name"));
        if name.is_empty() {
            continue;
        }
        let (hi, lo) = (get(&format!("cov{i}.d0.hi")), get(&format!("cov{i}.d0.lo")));
        let cond = get(&format!("cov{i}.d0.condition"));
        let temps = match (hi.is_empty(), lo.is_empty()) {
            (false, false) => format!(" {hi}/{lo}"),
            (false, true) => format!(" High {hi}"),
            (true, false) => format!(" Low {lo}"),
            (true, true) => String::new(),
        };
        let cond = if cond.is_empty() || cond == "No icon" { String::new() } else { format!(" {cond}") };
        towns.push(format!("{name}{temps}{cond}"));
    }
    if towns.is_empty() {
        let mut days = Vec::new();
        for j in 0..3 {
            let name = get(&format!("day{j}.name"));
            if name.is_empty() {
                continue;
            }
            let (hi, lo, cond) = (get(&format!("day{j}.hi")), get(&format!("day{j}.lo")), get(&format!("day{j}.condition")));
            let temps = [(!hi.is_empty()).then(|| format!("High {hi}")), (!lo.is_empty()).then(|| format!("Low {lo}"))].into_iter().flatten().collect::<Vec<_>>().join(", ");
            days.push(format!("{name}: {cond}{}{temps}", if cond.is_empty() || temps.is_empty() { "" } else { ", " }));
        }
        let place = get("location");
        return format!("FORECAST FOR {}  •  {}", place.to_uppercase(), days.join("  •  "));
    }
    let heading = if day.is_empty() { "REGIONAL FORECAST".to_string() } else { format!("REGIONAL FORECAST {}", day.to_uppercase()) };
    format!("{heading}  •  {}", towns.join("  •  "))
}

/// "CURRENT CONDITIONS IN JASPER • 48° Cloudy • Feels like 45° • Wind S 8 mph • Humidity 71%"
pub fn conditions_line(b: &Bindings) -> String {
    let get = |k: &str| b.get(k).unwrap_or("").trim().to_string();
    let mut parts = Vec::new();
    let (t, cond) = (get("temp"), get("condition"));
    if !t.is_empty() || !cond.is_empty() {
        parts.push(format!("{t} {cond}").trim().to_string());
    }
    for (label, key) in [("Feels like", "feels"), ("Wind", "wind"), ("Humidity", "humidity"), ("Dew point", "dewpoint")] {
        let v = get(key);
        if !v.is_empty() && v != "--" {
            parts.push(format!("{label} {v}"));
        }
    }
    let place = get("location");
    format!("CURRENT CONDITIONS IN {}  •  {}", place.to_uppercase(), parts.join("  •  "))
}

/// The alert crawl doc showing `idle` instead: the ticker carries the forecast / conditions
/// line and the label box the station's logo (or label) on the brand colour.
pub fn apply(doc: &GraphicDoc, idle: &Idle) -> Option<GraphicDoc> {
    if !doc.layers.iter().any(|l| l.name == "Crawl label") {
        return None;
    }
    let mut out = doc.clone();
    let has_logo = idle.logo.as_ref().is_some_and(|l| !l.trim().is_empty());
    let mut logo_layer = None;
    for layer in out.layers.iter_mut() {
        match (layer.name.as_str(), &mut layer.kind) {
            (_, LayerKind::Ticker { text, .. }) => *text = idle.text.clone(),
            ("Crawl label", LayerKind::Rect { fill, .. }) => *fill = Fill::linear("$primary", "$secondary", 0.0),
            ("Crawl label text", LayerKind::Text { text, .. }) => {
                if has_logo {
                    let mut img = layer.clone();
                    img.id = format!("{}-idle-logo", layer.id);
                    img.name = "Crawl idle logo".into();
                    img.kind = LayerKind::Image { media: idle.logo.clone().unwrap_or_default(), fit: crate::gfx::model::ImageFit::Contain };
                    logo_layer = Some(img);
                    layer.opacity = 0.0;
                } else {
                    *text = idle.label.clone();
                }
            }
            _ => {}
        }
    }
    if let Some(img) = logo_layer {
        let at = out.layers.iter().position(|l| l.name == "Crawl label text").map_or(out.layers.len(), |i| i + 1);
        out.layers.insert(at, img);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bindings(pairs: &[(&str, &str)]) -> Bindings {
        let mut b = Bindings::default();
        for (k, v) in pairs {
            b.set(k, v);
        }
        b
    }

    #[test]
    fn forecast_uses_coverage_towns_then_home() {
        let b = bindings(&[("covday0.short", "Today"), ("cov0.name", "Riverton"), ("cov0.d0.hi", "54°"), ("cov0.d0.lo", "38°"), ("cov0.d0.condition", "Partly Cloudy"), ("cov1.name", "Oakdale"), ("cov1.d0.hi", "55°"), ("cov1.d0.condition", "No icon")]);
        let line = forecast_line(&b);
        assert_eq!(line, "REGIONAL FORECAST TODAY  •  Riverton 54°/38° Partly Cloudy  •  Oakdale High 55°");
        let home = bindings(&[("location", "Sample County"), ("day0.name", "Tonight"), ("day0.lo", "31°"), ("day0.condition", "Clear")]);
        assert_eq!(forecast_line(&home), "FORECAST FOR SAMPLE COUNTY  •  Tonight: Clear, Low 31°");
    }

    #[test]
    fn conditions_skip_missing_values() {
        let b = bindings(&[("location", "Riverton"), ("temp", "48°"), ("condition", "Cloudy"), ("wind", "S 8 mph"), ("feels", "--")]);
        assert_eq!(conditions_line(&b), "CURRENT CONDITIONS IN RIVERTON  •  48° Cloudy  •  Wind S 8 mph");
    }

    #[test]
    fn turns_alternate() {
        assert!(forecast_turn(0, 2));
        assert!(forecast_turn(119, 2));
        assert!(!forecast_turn(120, 2));
        assert!(forecast_turn(240, 2));
    }

    #[test]
    fn crawl_takes_the_idle_text_and_label() {
        let doc = crate::gfx::templates::build("alert_crawl").unwrap();
        let idle = Idle { text: "REGIONAL FORECAST".into(), label: "OpenWX".into(), logo: None };
        let out = apply(&doc, &idle).unwrap();
        assert!(out.layers.iter().any(|l| matches!(&l.kind, LayerKind::Ticker { text, .. } if text == "REGIONAL FORECAST")));
        assert!(out.layers.iter().any(|l| l.name == "Crawl label text" && matches!(&l.kind, LayerKind::Text { text, .. } if text == "OpenWX")));
        let with_logo = apply(&doc, &Idle { logo: Some("logo.png".into()), ..idle }).unwrap();
        assert!(with_logo.layers.iter().any(|l| l.name == "Crawl idle logo"));
        assert_eq!(with_logo.layers.iter().find(|l| l.name == "Crawl label text").unwrap().opacity, 0.0);
        // Not a crawl: left alone.
        let other = crate::gfx::templates::build("current").unwrap();
        assert!(apply(&other, &Idle { text: String::new(), label: String::new(), logo: None }).is_none());
    }
}
