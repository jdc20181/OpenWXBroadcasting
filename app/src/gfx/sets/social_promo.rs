//! Social promo graphics (CWXB-63): a "Live now" promo (16:9, square, portrait) and a YouTube
//! thumbnail (16:9). The headline is the most important alert at home when there is one,
//! otherwise today's forecast, so the promo always matches what the show is about.
use crate::{
    config::Settings,
    data::WxSnapshot,
    gfx::{
        bind::Bindings,
        model::{AnimKind, Fill, GraphicDoc, Layer, LayerKind},
        text::Align,
    },
};

const KEYS: [(&str, Option<bool>, bool); 4] = [
    ("set_promo__live_now", None, false),
    ("set_promo__live_now_square", Some(false), false),
    ("set_promo__live_now_portrait", Some(true), false),
    ("set_promo__youtube_thumbnail", None, true),
];

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn keys() -> Vec<String> {
    KEYS.iter().map(|k| k.0.to_string()).chain(std::iter::once(BUG.to_string())).collect()
}

/// CWXB-134: small on-air bug, "LIVE • 1,234 watching", top right over the program. Every layer
/// hides when there is no count (not streaming to YouTube, or the page showed none).
const BUG: &str = "set_promo__watching_bug";

fn watching_bug() -> GraphicDoc {
    let mut d = GraphicDoc::new("Watching Now Bug", "Viewer and social", None);
    let (x, y, w, h) = (1440., 48., 432., 72.);
    let when = "{{live.watching}}";
    d.layers.push(rect("Bug back", (x, y, w, h), "#000000B8", h / 2.).with_anim(AnimKind::Pop, 0., 0.35).show_if(when));
    d.layers.push(rect("Live dot", (x + 26., y + 24., 24., 24.), "#E5383B", 12.).with_anim(AnimKind::Pop, 0.1, 0.35).show_if(when));
    super::reference::label(&mut d, "Live", (x + 62., y, 96., h), "LIVE", 34., "#FFFFFF", Align::Left);
    super::reference::label(&mut d, "Watching", (x + 156., y, w - 176., h), "{{live.watching_text}}", 30., "#FFFFFF", Align::Right);
    for l in d.layers.iter_mut() {
        l.show_if = when.into();
    }
    d.template = Some(BUG.to_string());
    d
}

/// (headline, detail, accent colour): an alert at home first, then today's forecast.
fn headline(data: &WxSnapshot) -> (String, String, &'static str) {
    let alert = data
        .local_alerts
        .iter()
        .filter(|a| !a.id.starts_with("TEST-"))
        .min_by_key(|a| a.priority());
    if let Some(a) = alert {
        let color = if a.is_warning() { "#E5383B" } else { "#F2A93B" };
        let towns = a.towns();
        let area = if towns.is_empty() { a.area_desc.clone() } else { towns.into_iter().take(3).collect::<Vec<_>>().join(", ") };
        return (a.event.to_uppercase(), area, color);
    }
    let Some(day) = data.overview.as_ref().and_then(|o| o.forecast.first()) else {
        return ("YOUR WEATHER UPDATE".into(), String::new(), "$primary");
    };
    let temp = day.temperature.map(|t| format!("{} {t:.0}°", if day.is_daytime { "High" } else { "Low" })).unwrap_or_default();
    (day.short_forecast.to_uppercase(), format!("{} • {temp}", day.name), "$primary")
}

pub(super) fn bind(b: &mut Bindings, data: &WxSnapshot, settings: &Settings) {
    let (head, detail, color) = headline(data);
    b.set("set.promo.headline", &head);
    b.set("set.promo.detail", &detail);
    b.set("set.promo.accent", color);
    b.set(
        "set.promo.watch",
        &if settings.youtube_live_url.trim().is_empty() { "Watch live now".to_string() } else { format!("Watch live: {}", settings.youtube_live_url.trim()) },
    );
}

fn rect(name: &str, (x, y, w, h): (f32, f32, f32, f32), color: &str, radius: f32) -> Layer {
    Layer::new(name, x, y, w, h, LayerKind::Rect { fill: Fill::Solid { color: color.into() }, stroke: None, radius, skew: 0., sheen: false })
}

pub(super) fn build(key: &str) -> Option<GraphicDoc> {
    if key == BUG {
        return Some(watching_bug());
    }
    let &(_, format, thumb) = KEYS.iter().find(|k| k.0 == key)?;
    let label = super::reference::label;
    let mut d = if thumb {
        // A thumbnail has no lower third or ticker: one huge headline and the station.
        let mut d = super::reference::frame("Weather Update", "Viewer and social", "{{station}}", "{{set.promo.detail}}");
        d.layers.retain(|l| !l.name.starts_with("Title") && !l.name.starts_with("Header"));
        d
    } else {
        match format {
            None => super::reference::frame("Live Now", "Viewer and social", "{{station}}", "{{set.promo.watch}}"),
            Some(portrait) => super::reference::social_frame("Live Now", "Viewer and social", "{{station}}", "{{set.promo.watch}}", portrait),
        }
    };
    let (x, y0, w, bottom, social, portrait) = match format {
        None => (80., 190., 1760., 930., false, false),
        Some(false) => (54., 196., 972., 960., true, false),
        Some(true) => (54., 240., 972., 1730., true, true),
    };
    if thumb {
        d.layers.push(rect("Accent bar", (0., 0., 1920., 40.), "$primary", 0.).with_anim(AnimKind::None, 0., 0.));
        label(&mut d, "Station", (80., 70., 1760., 90.), "{{station}}", 64., "$primary", Align::Left);
        label(&mut d, "Headline", (80., 190., 1760., 520.), "{{set.promo.headline}}", 190., "$text", Align::Left);
        label(&mut d, "Detail", (80., 730., 1760., 110.), "{{set.promo.detail}}", 64., "{{set.promo.accent}}", Align::Left);
        label(&mut d, "Now", (80., 850., 1760., 90.), "Now {{temp}} • {{condition}}", 56., "$muted", Align::Left);
    } else {
        let (pill_w, pill_h) = if social { (430., 120.) } else { (520., 140.) };
        let py = y0 + if portrait { 80. } else { 20. };
        d.layers.push(rect("Live pill", (x, py, pill_w, pill_h), "#E5383B", pill_h / 2.).with_anim(AnimKind::Pop, 0.1, 0.4));
        label(&mut d, "Live", (x, py, pill_w, pill_h), "LIVE NOW", if social { 64. } else { 78. }, "#FFFFFF", Align::Center);
        let hy = py + pill_h + if portrait { 120. } else { 40. };
        let hh = if portrait { 620. } else if social { 330. } else { 380. };
        label(&mut d, "Headline", (x, hy, w, hh), "{{set.promo.headline}}", if portrait { 130. } else if social { 92. } else { 120. }, "$text", Align::Left);
        let dy = hy + hh + 20.;
        label(&mut d, "Detail", (x, dy, w, 80.), "{{set.promo.detail}}", if social { 40. } else { 48. }, "{{set.promo.accent}}", Align::Left);
        label(&mut d, "Now", (x, dy + 90., w, 70.), "Now {{temp}} • {{condition}}", if social { 36. } else { 42. }, "$muted", Align::Left);
        let _ = bottom;
    }
    d.template = Some(key.to_string());
    Some(d)
}

pub(super) fn sample(doc: &mut GraphicDoc) {
    if !doc.template.as_deref().is_some_and(|k| k.starts_with("set_promo__")) {
        return;
    }
    for (k, v) in [
        ("set.promo.headline", "SAMPLE: SNOW MOVES IN TONIGHT"),
        ("set.promo.detail", "SAMPLE • 2 to 4 inches by morning"),
        ("set.promo.accent", "$primary"),
        ("set.promo.watch", "SAMPLE ONLY • Not for broadcast"),
        ("live.watching", "1,234"),
        ("live.watching_text", "SAMPLE • 1,234 watching"),
    ] {
        doc.data_overrides.push((k.into(), v.into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_build_inside_canvas_and_are_listed() {
        for key in keys() {
            let doc = build(&key).unwrap();
            assert!(super::super::TEMPLATES.iter().any(|t| t.key == key), "{key} missing");
            for l in &doc.layers {
                assert!(l.x >= 0. && l.y >= 0. && l.x + l.w <= doc.width as f32 + 0.5 && l.y + l.h <= doc.height as f32 + 0.5, "{key}: {}", l.name);
            }
        }
    }

    #[test]
    fn headline_prefers_alerts_then_forecast() {
        let mut data = WxSnapshot::default();
        assert_eq!(headline(&data).0, "YOUR WEATHER UPDATE");
        data.overview = Some(crate::data::Overview {
            forecast: vec![crate::data::Period { name: "Today".into(), is_daytime: true, temperature: Some(54.), short_forecast: "Sunny".into(), ..Default::default() }],
            ..Default::default()
        });
        assert_eq!(headline(&data), ("SUNNY".into(), "Today • High 54°".into(), "$primary"));
    }
}
