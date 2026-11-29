//! Show packaging (CWXB-61): an auto-filled "Today's Headlines" card (top alert at home,
//! today's forecast, tonight, and the next period), in 16:9, square and portrait. (The show
//! open already exists as set_show_open.)
use crate::{
    config::Settings,
    data::WxSnapshot,
    gfx::{
        bind::Bindings,
        model::{AnimKind, GraphicDoc},
        text::Align,
    },
};

const KEYS: [(&str, bool, Option<bool>); 3] = [
    ("set_headlines", false, None),
    ("set_headlines__square", false, Some(false)),
    ("set_headlines__portrait", false, Some(true)),
];

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn keys() -> Vec<String> {
    KEYS.iter().map(|k| k.0.to_string()).collect()
}

/// Up to four headlines: (kicker, line).
fn headlines(data: &WxSnapshot) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let alert = data.local_alerts.iter().filter(|a| !a.id.starts_with("TEST-")).min_by_key(|a| a.priority());
    match alert {
        Some(a) => {
            let towns = a.towns();
            let area = if towns.is_empty() { a.area_desc.clone() } else { towns.into_iter().take(3).collect::<Vec<_>>().join(", ") };
            out.push(("ALERT".to_string(), format!("{} for {area}", a.event)));
        }
        None => out.push(("ALERTS".to_string(), "No weather alerts in effect for our area".to_string())),
    }
    if let Some(o) = data.overview.as_ref() {
        for p in o.forecast.iter().take(3) {
            let temp = p.temperature.map(|t| format!(", {} {t:.0}°", if p.is_daytime { "high" } else { "low" })).unwrap_or_default();
            let rain = p.precipitation_probability.filter(|r| *r >= 20.).map(|r| format!(" • {r:.0}% chance of rain")).unwrap_or_default();
            out.push((p.name.to_uppercase(), format!("{}{temp}{rain}", p.short_forecast)));
        }
    }
    out
}

pub(super) fn bind(b: &mut Bindings, data: &WxSnapshot, _settings: &Settings) {
    let h = headlines(data);
    for i in 0..4 {
        b.set(&format!("set.headlines.k{i}"), h.get(i).map(|x| x.0.as_str()).unwrap_or(""));
        b.set(&format!("set.headlines.h{i}"), h.get(i).map(|x| x.1.as_str()).unwrap_or(if i == 0 { super::reference::MISSING } else { "" }));
    }
}

fn headlines_card(format: Option<bool>) -> GraphicDoc {
    let mut d = match format {
        None => super::reference::frame("Today's Headlines", "Station, branding and show", "{{weekday}}, {{date}}", "NWS forecast and alerts for home"),
        Some(portrait) => super::reference::social_frame("Today's Headlines", "Station, branding and show", "{{weekday}}, {{date}}", "NWS forecast and alerts for home", portrait),
    };
    let (x, y0, w, bottom, social, portrait) = match format {
        None => (80., 200., 1760., 950., false, false),
        Some(false) => (54., 206., 972., 960., true, false),
        Some(true) => (54., 250., 972., 1730., true, true),
    };
    let label = super::reference::label;
    let gap = 16.;
    let h = (bottom - y0 - 3. * gap) / 4.;
    for i in 0..4 {
        let y = y0 + i as f32 * (h + gap);
        d.layers.push(crate::gfx::templates::panel(&format!("Headline {i}"), x, y, w, h).with_anim(AnimKind::SlideLeft, 0.2 + i as f32 * 0.15, 0.5));
        let kicker_w = if social { if portrait { w - 48. } else { 260. } } else { 360. };
        let (kx, ky, kh) = if portrait { (x + 24., y + 14., 50.) } else { (x + 24., y, h) };
        label(&mut d, &format!("Kicker {i}"), (kx, ky, kicker_w, kh), &format!("{{{{set.headlines.k{i}}}}}"), if social { 28. } else { 34. }, "$primary", Align::Left);
        let (lx, ly, lw, lh) = if portrait { (x + 24., y + 64., w - 48., h - 78.) } else { (x + 24. + kicker_w + 12., y + 8., w - kicker_w - 60., h - 16.) };
        label(&mut d, &format!("Line {i}"), (lx, ly, lw, lh), &format!("{{{{set.headlines.h{i}}}}}"), if portrait { 44. } else if social { 32. } else { 44. }, "$text", Align::Left);
    }
    d
}

pub(super) fn build(key: &str) -> Option<GraphicDoc> {
    let &(_, _, format) = KEYS.iter().find(|k| k.0 == key)?;
    let mut d = headlines_card(format);
    d.template = Some(key.to_string());
    Some(d)
}

pub(super) fn sample(doc: &mut GraphicDoc) {
    if !doc.template.as_deref().is_some_and(|k| k == "set_headlines" || k.starts_with("set_headlines__")) {
        return;
    }
    for (i, (k, h)) in [
        ("ALERTS", "SAMPLE • No weather alerts in effect for our area"),
        ("TODAY", "SAMPLE • Mostly Sunny, high 54°"),
        ("TONIGHT", "SAMPLE • Partly Cloudy, low 33°"),
        ("SUNDAY", "SAMPLE • Rain Likely, high 49° • 70% chance of rain"),
    ]
    .iter()
    .enumerate()
    {
        doc.data_overrides.push((format!("set.headlines.k{i}"), k.to_string()));
        doc.data_overrides.push((format!("set.headlines.h{i}"), h.to_string()));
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
    fn headlines_lead_with_alerts_then_forecast() {
        let mut data = WxSnapshot::default();
        assert_eq!(headlines(&data)[0].1, "No weather alerts in effect for our area");
        data.overview = Some(crate::data::Overview {
            forecast: vec![crate::data::Period { name: "Today".into(), is_daytime: true, temperature: Some(54.), short_forecast: "Sunny".into(), precipitation_probability: Some(30.), ..Default::default() }],
            ..Default::default()
        });
        assert_eq!(headlines(&data)[1], ("TODAY".to_string(), "Sunny, high 54° • 30% chance of rain".to_string()));
    }
}
