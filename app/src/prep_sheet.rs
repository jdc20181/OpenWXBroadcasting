//! Morning prep sheet (CWXB-137): one printable page of what the forecaster needs before the
//! morning show — active alerts, model-run changes, records within reach, sunrise and sunset,
//! and the community board (closings and events). Written as "Morning prep <date>.html" in
//! Exports and opened in the browser, which prints it.

use crate::{config::Settings, data::WxSnapshot};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The sheet as a standalone HTML page.
pub fn html(data: &WxSnapshot, settings: &Settings, now: chrono::DateTime<chrono::Local>) -> String {
    let home = if settings.home_label.trim().is_empty() { "Home".to_string() } else { settings.home_label.clone() };
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();

    // Alerts in effect for home.
    let alerts: Vec<String> = data.local_alerts.iter().map(|a| {
        let until = a.expires.as_deref().and_then(|e| chrono::DateTime::parse_from_rfc3339(e).ok()).map(|e| format!(" until {}", e.with_timezone(&chrono::Local).format("%a %-I:%M %p"))).unwrap_or_default();
        format!("<b>{}</b>{} — {}", esc(&a.event), esc(&until), esc(&a.area_desc))
    }).collect();
    sections.push(("Alerts in effect".into(), if alerts.is_empty() { vec!["None for the home area.".into()] } else { alerts }));

    // Forecast at a glance (NWS periods).
    let periods: Vec<String> = data.overview.as_ref().map(|o| o.forecast.iter().take(4).map(|p| {
        let t = p.temperature.map(|t| format!(" {t:.0}°")).unwrap_or_default();
        let pop = p.precipitation_probability.filter(|v| *v > 0.).map(|v| format!(", {v:.0}% chance")).unwrap_or_default();
        format!("<b>{}</b>{t}: {}{pop}", esc(&p.name), esc(&p.short_forecast))
    }).collect()).unwrap_or_default();
    sections.push(("NWS forecast".into(), if periods.is_empty() { vec!["Not loaded yet.".into()] } else { periods }));

    // Model: next 48 hours at home, and what changed between runs overnight.
    let mut model = Vec::new();
    if let Some(g) = data.grid.as_ref() {
        if let Some(s) = crate::run_change::summary(g, settings.home.lat, settings.home.lon, now.timestamp()) {
            model.push(format!("{} next 24 h: high {:.0}°F, low {:.0}°F • next 48 h: rain {:.2} in, snow {:.1} in", g.model.label(), s.high, s.low, s.rain, s.snow));
        }
    }
    for (at, m) in crate::run_change::recent(18) {
        let when = chrono::DateTime::from_timestamp(at, 0).map(|d| d.with_timezone(&chrono::Local).format("%-I:%M %p").to_string()).unwrap_or_default();
        model.push(format!("{when}: {}", esc(&m)));
    }
    sections.push(("Model runs".into(), if model.is_empty() { vec!["No model grid loaded yet (open Map Studio once).".into()] } else { model }));

    // Records within reach: today's forecast high / low against the record for the date.
    let mut records = Vec::new();
    if let Some(n) = data.climate.normals.as_ref() {
        let doy = crate::climate::DayNormals::index(now.date_naive());
        let day = data.overview.as_ref().and_then(|o| o.forecast.iter().find(|p| p.is_daytime)).and_then(|p| p.temperature).map(|t| t as f32);
        let night = data.overview.as_ref().and_then(|o| o.forecast.iter().find(|p| !p.is_daytime)).and_then(|p| p.temperature).map(|t| t as f32);
        if let Some((r, y)) = n.rec_hi.get(doy) {
            let near = day.map(|h| if h >= *r - 3. { format!(" — <b>forecast {h:.0}° is within reach</b>") } else { format!(" (forecast {h:.0}°)") }).unwrap_or_default();
            records.push(format!("Record high {r:.0}° ({y}){near}"));
        }
        if let Some((r, y)) = n.rec_lo.get(doy) {
            let near = night.map(|l| if l <= *r + 3. { format!(" — <b>forecast {l:.0}° is within reach</b>") } else { format!(" (forecast {l:.0}°)") }).unwrap_or_default();
            records.push(format!("Record low {r:.0}° ({y}){near}"));
        }
        if let (Some(h), Some(l)) = (n.hi.get(doy), n.lo.get(doy)) {
            records.push(format!("Normal {h:.0}° / {l:.0}°"));
        }
    }
    sections.push(("Records and normals".into(), if records.is_empty() { vec!["Climate normals not loaded yet.".into()] } else { records }));

    // Sun.
    let mut sun = Vec::new();
    if let Some((rise, set)) = crate::astro::sun_times(now.date_naive(), settings.home.lat, settings.home.lon) {
        sun.push(format!("Sunrise {} • Sunset {}", rise.format("%-I:%M %p"), set.format("%-I:%M %p")));
    }
    if let Some(m) = crate::astro::daylight_minutes(now.date_naive(), settings.home.lat, settings.home.lon) {
        sun.push(format!("Daylight {}", crate::astro::duration_text(m)));
    }
    sections.push(("Sun".into(), if sun.is_empty() { vec!["Not available.".into()] } else { sun }));

    // Community board.
    let c = crate::community::load();
    let mut local: Vec<String> = c.closings.iter().map(|x| format!("<b>{}</b> — {}", esc(&x.name), esc(&x.status))).collect();
    if local.is_empty() {
        local.push("Nothing on the community board.".into());
    }
    sections.push(("Closings and events".into(), local));

    let body: String = sections.iter().map(|(h, items)| format!("<h2>{}</h2><ul>{}</ul>", esc(h), items.iter().map(|i| format!("<li>{i}</li>")).collect::<String>())).collect();
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Morning prep — {date}</title><style>\
body{{font:15px/1.45 system-ui,Segoe UI,sans-serif;margin:28px auto;max-width:760px;color:#111}}\
h1{{font-size:22px;margin:0 0 2px}}.sub{{color:#555;margin:0 0 14px}}h2{{font-size:15px;text-transform:uppercase;letter-spacing:.04em;border-bottom:2px solid #222;margin:18px 0 6px;padding-bottom:2px}}\
ul{{margin:0;padding-left:18px}}li{{margin:3px 0}}@media print{{body{{margin:10mm}}}}</style></head><body>\
<h1>Morning prep — {station}</h1><p class=\"sub\">{home} • {date} • made {made}</p>{body}</body></html>",
        date = now.format("%A, %B %-d, %Y"),
        station = esc(&settings.station_name),
        home = esc(&home),
        made = now.format("%-I:%M %p"),
    )
}

/// Write today's sheet to Exports and return its path.
pub fn write(data: &WxSnapshot, settings: &Settings) -> anyhow::Result<std::path::PathBuf> {
    let now = chrono::Local::now();
    let path = crate::config::LibraryPaths::get().exports.join(format!("Morning prep {}.html", now.format("%Y-%m-%d")));
    std::fs::write(&path, html(data, settings, now))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_lists_every_section_and_escapes_text() {
        let mut data = WxSnapshot::default();
        data.local_alerts = vec![crate::data::Alert { event: "Winter Weather Advisory".into(), area_desc: "A & B counties".into(), ..Default::default() }];
        let html = html(&data, &Settings::default(), chrono::Local::now());
        for h in ["Alerts in effect", "NWS forecast", "Model runs", "Records and normals", "Sun", "Closings and events"] {
            assert!(html.contains(h), "{h}");
        }
        assert!(html.contains("A &amp; B counties"));
        assert!(html.contains("Winter Weather Advisory"));
        // Review copy: CWX_PREP_HTML=<path> cargo test prep_sheet
        if let Some(p) = std::env::var_os("CWX_PREP_HTML") {
            std::fs::write(p, &html).unwrap();
        }
    }
}
