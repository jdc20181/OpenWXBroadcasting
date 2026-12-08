//! Live data bindings for graphics: `{{temp}}`, `{{day0.hi}}`, `{{alert0.headline}}`, …
//! Values come from the Dubois County Weather feeds and refresh while a graphic is on air.

use std::collections::BTreeMap;

use chrono::{DateTime, Local};

use crate::{
    config::{Settings, Units},
    data::WxSnapshot,
    map::geo::compass,
};

/// The value table is shared between copies: copying a full table (tens of thousands of values)
/// costs nothing, and a value set on a copy (radar frame time, preview data, a graphic's own
/// overrides) goes into that copy's small `over` table instead of copying everything.
#[derive(Debug, Default)]
pub struct Bindings {
    values: std::sync::Arc<BTreeMap<String, String>>,
    over: BTreeMap<String, String>,
    /// `values` with `over` laid on top, made the first time someone asks for the whole table.
    merged: std::sync::OnceLock<BTreeMap<String, String>>,
    /// Numeric series for chart layers: key -> (label, value) points.
    series: std::sync::Arc<BTreeMap<String, Vec<(String, f32)>>>,
}

impl Clone for Bindings {
    fn clone(&self) -> Self {
        // The merged table is cheap to make again and expensive to copy.
        Bindings { values: self.values.clone(), over: self.over.clone(), merged: std::sync::OnceLock::new(), series: self.series.clone() }
    }
}

/// Built-in transparent wordmark, resolved only by Image layers.
pub fn is_brand_image(media: &str) -> bool {
    matches!(media.trim(), "{brand}" | "{{brand}}")
}

/// Every binding with a description, for the Graphics Studio's binding picker.
pub const CATALOG: &[(&str, &str)] = &[
    ("station", "Station name"),
    ("station_short", "Short station name"),
    ("tagline", "Station tagline"),
    ("dayname", "Your name for a severe-risk day (Settings > Branding; also .top / .bottom)"),
    ("brand_emblem", "Brand kit emblem (media name, for Image layers)"),
    ("sponsor", "Sponsor name"),
    ("sponsor_line", "Sponsor line, e.g. Brought to you by …"),
    ("sponsor_logo", "Sponsor logo (use as an Image layer's media)"),
    ("presenter_name", "Presenter name (Settings > Branding)"),
    ("presenter_title", "Presenter title, e.g. Meteorologist"),
    ("presenter_bio", "Presenter short bio"),
    ("presenter_photo", "Presenter photo (use as an Image layer's media)"),
    ("location", "Home location label"),
    ("time", "Current time"),
    ("date", "Current date"),
    ("weekday", "Day of week"),
    ("daypart", "day / night right now"),
    ("temp", "Temperature"),
    ("feels", "Feels-like temperature"),
    ("dewpoint", "Dew point"),
    ("humidity", "Relative humidity (%)"),
    ("wind", "Wind (direction + speed)"),
    ("wind_speed", "Wind speed"),
    ("gust", "Wind gust"),
    ("pressure", "Barometric pressure"),
    ("visibility", "Visibility"),
    ("condition", "Current sky/weather"),
    ("obs_station", "Observation station"),
    ("obs_time", "Observation time"),
    ("day0.name", "Forecast day name (0-6)"),
    ("day0.short", "Forecast day abbreviation (0-6)"),
    ("day0.hi", "Forecast high (0-6)"),
    ("day0.lo", "Forecast low (0-6)"),
    ("next.hi", "Next forecast high (tomorrow's at night)"),
    ("next.lo", "Next forecast low"),
    ("day0.condition", "Forecast condition (0-6)"),
    ("day0.precip", "Forecast precip chance % (0-6)"),
    ("day0.daypart", "day / night for the period (0-6)"),
    ("period0.name", "NWS period name (0-13)"),
    ("period0.temp", "NWS period temperature (0-13)"),
    ("period0.text", "NWS detailed forecast (0-13)"),
    ("period0.short", "NWS short forecast (0-13)"),
    ("alert.count", "Number of active local alerts"),
    ("alert0.event", "Alert event (0-4)"),
    ("alert0.headline", "Alert headline (0-4)"),
    ("alert0.area", "Alert areas (0-4)"),
    ("alert0.expires", "Alert expiration (0-4)"),
    ("alert0.instruction", "Alert call to action (0-4)"),
    ("alerts.ticker", "All local alerts as one crawl line"),
    ("radar.time", "Radar frame time"),
    ("radar.palette", "Radar palette code"),
    ("spc.day1", "SPC Day 1 highest risk"),
    ("spc.day2", "SPC Day 2 highest risk"),
    ("spc.day3", "SPC Day 3 highest risk"),
    ("spc.day1.tornado", "SPC Day 1 highest tornado chance (also hail, wind; day2)"),
    ("lightning.near", "Lightning near home (distance, last strike)"),
    ("lightning.all_clear", "Lightning all-clear countdown"),
    ("cell0.summary", "Nearest storm cell summary (0-4)"),
];

pub(crate) fn temp(value: Option<f64>, units: Units) -> String {
    match value {
        Some(f) => match units {
            Units::Imperial => format!("{:.0}", f),
            Units::Metric => format!("{:.0}", (f - 32.0) * 5.0 / 9.0),
        },
        None => "--".into(),
    }
}

fn speed(mph: Option<f64>, units: Units) -> String {
    match mph {
        Some(v) => match units {
            Units::Imperial => format!("{:.0} mph", v),
            Units::Metric => format!("{:.0} km/h", v * 1.609_344),
        },
        None => "Calm".into(),
    }
}

fn short_time(iso: &str, clock_24h: bool) -> String {
    DateTime::parse_from_rfc3339(iso)
        .map(|t| {
            let local = t.with_timezone(&Local);
            if clock_24h {
                local.format("%H:%M").to_string()
            } else {
                local.format("%-I:%M %p").to_string()
            }
        })
        .unwrap_or_else(|_| iso.to_string())
}

impl Bindings {
    /// The same table as [`Bindings::build`], built once per data snapshot, settings, radar frame
    /// and clock minute and shared after that. Building it takes tens of milliseconds (thousands
    /// of graphic values), which is more than a whole frame at 30 fps, so the compositor and the
    /// studios ask for this instead of rebuilding it every frame. Values with a clock in them
    /// (time, countdowns) are minute-resolution, so nothing on air goes stale.
    pub fn shared(data: &std::sync::Arc<WxSnapshot>, settings: &Settings, radar_time: Option<i64>, palette: &str) -> std::sync::Arc<Bindings> {
        use std::sync::{Arc, Mutex};
        struct Entry {
            data: Arc<WxSnapshot>,
            settings: Settings,
            radar_time: Option<i64>,
            palette: String,
            minute: i64,
            bindings: Arc<Bindings>,
        }
        static SHARED: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
        let minute = Local::now().timestamp().div_euclid(60);
        let hit = |e: &Entry| Arc::ptr_eq(&e.data, data) && e.minute == minute && e.radar_time == radar_time && e.palette == palette && e.settings == *settings;
        // The same table for another radar frame or palette only differs in those two values.
        let sibling = |e: &Entry| Arc::ptr_eq(&e.data, data) && e.minute == minute && e.settings == *settings;
        let (found, base) = SHARED.lock().ok().map_or((None, None), |cache| {
            (cache.iter().find(|e| hit(e)).map(|e| e.bindings.clone()), cache.iter().rev().find(|e| sibling(e)).map(|e| e.bindings.clone()))
        });
        if let Some(found) = found {
            return found;
        }
        let bindings = Arc::new(match base {
            Some(base) => {
                let mut b = base.as_ref().clone();
                b.set_radar(settings, radar_time, palette);
                b
            }
            None => Bindings::build(data, settings, radar_time, palette),
        });
        if let Ok(mut cache) = SHARED.lock() {
            // Drop entries for snapshots nobody else holds any more, past minutes, and the oldest
            // beyond a handful (Program, Preview, a placed graphic and the studios).
            cache.retain(|e| e.minute == minute && Arc::strong_count(&e.data) > 1);
            if !cache.iter().any(|e| hit(e)) {
                cache.push(Entry { data: data.clone(), settings: settings.clone(), radar_time, palette: palette.to_string(), minute, bindings: bindings.clone() });
            }
            let excess = cache.len().saturating_sub(6);
            cache.drain(..excess);
        }
        bindings
    }

    pub fn build(data: &WxSnapshot, settings: &Settings, radar_time: Option<i64>, palette: &str) -> Self {
        let mut b = Bindings::default();
        let units = settings.units;
        let deg = "°";
        let now = Local::now();

        b.set("station", &settings.station_name);
        b.set("station_short", &settings.station_short);
        b.set("tagline", &settings.tagline);
        b.set("sponsor", &settings.sponsor_name);
        b.set(
            "sponsor_line",
            &if settings.sponsor_tagline.trim().is_empty() && !settings.sponsor_name.trim().is_empty() {
                format!("Brought to you by {}", settings.sponsor_name)
            } else {
                settings.sponsor_tagline.clone()
            },
        );
        b.set("sponsor_logo", settings.sponsor_logo_media.as_deref().unwrap_or_default());
        b.set("presenter_name", if settings.presenter_name.trim().is_empty() { "Your Name" } else { settings.presenter_name.trim() });
        b.set("presenter_title", if settings.presenter_title.trim().is_empty() { "Meteorologist" } else { settings.presenter_title.trim() });
        b.set("presenter_bio", settings.presenter_bio.trim());
        // No presenter photo yet: the station logo stands in, so the card never has a hole.
        b.set("presenter_photo", settings.presenter_photo_media.as_deref().or(settings.brand.logo_media.as_deref()).unwrap_or_default());
        // The station logo replaces the station name on graphics (Settings > Output) when set.
        b.set("station_logo", if settings.logo_on_graphics { settings.brand.logo_media.as_deref().unwrap_or_default() } else { "" });
        // Brand kit: the stacked logo for boxes that aren't wide, and the emblem on its own.
        b.set("station_logo_stacked", if settings.logo_on_graphics { settings.brand.logo_stacked_media.as_deref().unwrap_or_default() } else { "" });
        b.set("brand_emblem", settings.brand.emblem_media.as_deref().unwrap_or_default());
        // Risk-day name (Settings > Branding): whole, and split for two-line titles (all but the
        // last word / the last word): "Weather Aware" + "Day".
        let day_name = if settings.brand.day_name.trim().is_empty() { crate::config::DEFAULT_DAY_NAME } else { settings.brand.day_name.trim() };
        let (top, bottom) = day_name.rsplit_once(' ').unwrap_or((day_name, ""));
        b.set("dayname", day_name);
        b.set("dayname.top", top);
        b.set("dayname.bottom", bottom);
        b.set("location", &settings.home_label);
        // Coverage area (Regional Outlook): covday{j}.* headings, cov{i}.* rows, d{j} cells.
        b.set("cov.area", &crate::social_graphics::coverage_area(settings));
        {
            let r = data.coverage.as_ref();
            let rows = r.map(|r| r.cities.len()).unwrap_or(0);
            b.set("cov.count", &rows.to_string());
            for j in 0..7 {
                let col = r.and_then(|r| r.columns.get(j));
                b.set(&format!("covday{j}.short"), col.map(|c| c.0.as_str()).unwrap_or(""));
                b.set(&format!("covday{j}.date"), col.map(|c| c.1.as_str()).unwrap_or(""));
            }
            for i in 0..8 {
                let city = r.and_then(|r| r.cities.get(i));
                b.set(&format!("cov{i}.name"), city.map(|c| c.0.as_str()).unwrap_or(""));
                for j in 0..7 {
                    let d = city.and_then(|c| c.1.get(j));
                    let t = |v: Option<i32>| v.map(|v| format!("{}{deg}", temp(Some(v as f64), units))).unwrap_or_default();
                    b.set(&format!("cov{i}.d{j}.hi"), &t(d.and_then(|d| d.high)));
                    b.set(&format!("cov{i}.d{j}.lo"), &t(d.and_then(|d| d.low)));
                    // "No icon" keeps unused rows / days blank.
                    b.set(&format!("cov{i}.d{j}.condition"), d.map(|d| d.description.as_str()).filter(|s| !s.is_empty()).unwrap_or("No icon"));
                    b.set(&format!("cov{i}.d{j}.precip"), &d.and_then(|d| d.rain).map(|p| format!("{p}%")).unwrap_or_default());
                }
            }
        }
        b.set(
            "time",
            &if settings.clock_24h {
                now.format("%H:%M").to_string()
            } else {
                now.format("%-I:%M %p").to_string()
            },
        );
        b.set("date", &now.format("%B %-d, %Y").to_string());
        b.set("weekday", &now.format("%A").to_string());
        {
            use chrono::Timelike;
            let hour = now.hour();
            b.set("daypart", if (6..19).contains(&hour) { "day" } else { "night" });
        }

        if let Some(overview) = &data.overview {
            let c = &overview.current;
            b.set("temp", &format!("{}{deg}", temp(c.temperature_f, units)));
            b.set("feels", &format!("{}{deg}", temp(c.feels_like_f(), units)));
            b.set("dewpoint", &format!("{}{deg}", temp(c.dewpoint_f, units)));
            b.set(
                "humidity",
                &c.relative_humidity
                    .map(|h| format!("{h:.0}%"))
                    .unwrap_or_else(|| "--".into()),
            );
            let dir = c
                .wind_direction_cardinal
                .clone()
                .or_else(|| c.wind_direction.map(|d| compass(d).to_string()))
                .unwrap_or_default();
            let wind_speed = speed(c.wind_speed_mph, units);
            b.set(
                "wind",
                &if c.wind_speed_mph.unwrap_or(0.0) < 1.0 {
                    "Calm".to_string()
                } else {
                    format!("{dir} {wind_speed}").trim().to_string()
                },
            );
            b.set("wind_speed", &wind_speed);
            b.set(
                "gust",
                &c.wind_gust_mph
                    .map(|g| speed(Some(g), units))
                    .unwrap_or_else(|| "--".into()),
            );
            b.set(
                "pressure",
                &c.barometric_pressure_in_hg
                    .map(|p| match units {
                        Units::Imperial => format!("{p:.2} in"),
                        Units::Metric => format!("{:.0} mb", p * 33.8639),
                    })
                    .unwrap_or_else(|| "--".into()),
            );
            b.set(
                "visibility",
                &c.visibility_miles
                    .map(|v| match units {
                        Units::Imperial => format!("{v:.0} mi"),
                        Units::Metric => format!("{:.0} km", v * 1.609_344),
                    })
                    .unwrap_or_else(|| "--".into()),
            );
            b.set(
                "condition",
                c.text_description.as_deref().unwrap_or("--"),
            );
            b.set(
                "obs_station",
                c.station_label
                    .as_deref()
                    .or(c.station.as_deref())
                    .unwrap_or(""),
            );
            b.set(
                "obs_time",
                &c.timestamp
                    .as_deref()
                    .map(|t| short_time(t, settings.clock_24h))
                    .unwrap_or_default(),
            );

            // The next forecast high and low, whichever period carries them (at night the
            // next high is tomorrow's). Record and climate cards use these.
            let days = overview.days();
            if let Some(h) = days.iter().find_map(|d| d.high) {
                b.set("next.hi", &format!("{}{deg}", temp(Some(h), units)));
            }
            if let Some(l) = days.iter().find_map(|d| d.low) {
                b.set("next.lo", &format!("{}{deg}", temp(Some(l), units)));
            }
            for (i, day) in overview.days().iter().take(7).enumerate() {
                b.set(&format!("day{i}.name"), &day.name);
                b.set(&format!("day{i}.short"), &day.short_name);
                // At night the first card is "Tonight" with no high: show the low in the big
                // slot with the word "Low" under it, never "--°" (CWXB-82).
                let (hi, lo) = match (day.high, day.low) {
                    (Some(_), Some(_)) => (format!("{}{deg}", temp(day.high, units)), format!("{}{deg}", temp(day.low, units))),
                    (None, Some(_)) => (format!("{}{deg}", temp(day.low, units)), "Low".to_string()),
                    (Some(_), None) => (format!("{}{deg}", temp(day.high, units)), "High".to_string()),
                    (None, None) => (String::new(), String::new()),
                };
                b.set(&format!("day{i}.hi"), &hi);
                b.set(&format!("day{i}.lo"), &lo);
                b.set(&format!("day{i}.condition"), &day.short_forecast);
                b.set(
                    &format!("day{i}.precip"),
                    &day.precip
                        .map(|p| format!("{p:.0}%"))
                        .unwrap_or_else(|| "0%".into()),
                );
                b.set(
                    &format!("day{i}.daypart"),
                    if day.is_daytime { "day" } else { "night" },
                );
            }
            for (i, p) in overview.forecast.iter().take(14).enumerate() {
                b.set(&format!("period{i}.name"), &p.name);
                b.set(&format!("period{i}.temp"), &format!("{}{deg}", temp(p.temperature, units)));
                b.set(&format!("period{i}.text"), &p.detailed_forecast);
                b.set(&format!("period{i}.short"), &p.short_forecast);
                b.set(
                    &format!("period{i}.daypart"),
                    if p.is_daytime { "day" } else { "night" },
                );
            }
        }

        b.set("alert.count", &data.local_alerts.len().to_string());
        for (i, a) in data.local_alerts.iter().take(5).enumerate() {
            b.set(&format!("alert{i}.event"), &a.event);
            b.set(&format!("alert{i}.headline"), &a.headline);
            b.set(&format!("alert{i}.area"), &a.area_desc);
            b.set(
                &format!("alert{i}.expires"),
                &a.expires
                    .as_deref()
                    .map(|t| format!("Until {}", short_time(t, settings.clock_24h)))
                    .unwrap_or_default(),
            );
            b.set(&format!("alert{i}.instruction"), &a.instruction.replace('\n', " "));
        }
        b.set(
            "alerts.ticker",
            &if data.local_alerts.is_empty() {
                format!("No active weather alerts for {}", settings.home_label)
            } else {
                data.local_alerts
                    .iter()
                    .map(|a| {
                        if a.headline.is_empty() {
                            a.event.to_uppercase()
                        } else {
                            a.headline.clone()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("   •   ")
            },
        );

        b.set_radar(settings, radar_time, palette);

        for day in &data.spc {
            let top = day
                .categorical
                .iter()
                .max_by_key(|a| a.rank)
                .map(|a| a.label.clone())
                .unwrap_or_else(|| "No severe risk".into());
            b.set(&format!("spc.day{}", day.day), &top);
            for hazard in &day.probabilities {
                let top = hazard
                    .areas
                    .iter()
                    .max_by_key(|a| a.rank)
                    .map(|a| a.label.clone())
                    .unwrap_or_else(|| "None".into());
                b.set(&format!("spc.day{}.{}", day.day, hazard.key), &top);
            }
        }

        match crate::data::lightning_near(&data.lightning, settings.home.lat, settings.home.lon) {
            Some(l) => {
                b.set("lightning.near", &l.summary());
                b.set("lightning.all_clear", &l.all_clear_text());
            }
            None => {
                b.set(
                    "lightning.near",
                    &format!("No lightning within {:.0} miles", crate::data::LIGHTNING_RADIUS_MI),
                );
                b.set("lightning.all_clear", "All clear");
            }
        }

        for (i, cell) in data.cells.iter().take(5).enumerate() {
            // Skip empty parts: a storm over home has no bearing, a new cell no direction.
            let motion = cell
                .motion
                .as_ref()
                .map(|m| match m.toward.trim() {
                    "" => format!(", moving at {:.0} mph", m.speed_mph),
                    toward => format!(", moving {toward} at {:.0} mph", m.speed_mph),
                })
                .unwrap_or_default();
            let place = if cell.distance_mi < 1.0 || cell.direction.trim().is_empty() {
                if cell.distance_mi < 1.0 { "overhead".to_string() } else { format!("{:.0} mi away", cell.distance_mi) }
            } else {
                format!("{:.0} mi {}", cell.distance_mi, cell.direction.trim())
            };
            b.set(
                &format!("cell{i}.summary"),
                &format!("{} {place}{motion}", cell.on_air_label(settings.calm_storm_labels)),
            );
        }

        super::bind_ext::extend(&mut b, data, settings);
        b
    }

    pub fn set_series(&mut self, key: &str, points: Vec<(String, f32)>) {
        std::sync::Arc::make_mut(&mut self.series).insert(key.to_string(), points);
    }

    pub fn series(&self, key: &str) -> Option<&[(String, f32)]> {
        self.series.get(key).map(Vec::as_slice)
    }

    /// Every series whose key starts with `prefix` (ensemble members), in key order.
    pub fn series_with_prefix(&self, prefix: &str) -> Vec<Vec<f32>> {
        self.series.range(prefix.to_string()..).take_while(|(k, _)| k.starts_with(prefix)).map(|(_, v)| v.iter().map(|p| p.1).collect()).collect()
    }

    /// The radar frame's clock time and the radar palette code.
    fn set_radar(&mut self, settings: &Settings, radar_time: Option<i64>, palette: &str) {
        let time = radar_time
            .and_then(|t| DateTime::from_timestamp(t, 0))
            .map(|t| {
                let local = t.with_timezone(&Local);
                if settings.clock_24h {
                    local.format("%H:%M").to_string()
                } else {
                    local.format("%-I:%M %p").to_string()
                }
            })
            .unwrap_or_else(|| "--".into());
        self.set("radar.time", &time);
        self.set("radar.palette", palette);
    }

    pub fn set(&mut self, key: &str, value: &str) {
        self.merged = std::sync::OnceLock::new();
        match std::sync::Arc::get_mut(&mut self.values) {
            // Our own table (while it's being built): write straight into it.
            Some(values) => {
                values.insert(key.to_string(), value.to_string());
                self.over.remove(key);
            }
            // A table shared with other copies: keep the change to this copy.
            None => {
                self.over.insert(key.to_string(), value.to_string());
            }
        }
    }

    /// Same keys with every value transformed (preview modes: missing data, long text).
    pub fn map_values(&self, f: impl Fn(&str) -> String) -> Bindings {
        Bindings {
            values: std::sync::Arc::new(self.values().iter().map(|(k, v)| (k.clone(), f(v))).collect()),
            over: BTreeMap::new(),
            merged: std::sync::OnceLock::new(),
            series: if f("x").is_empty() { Default::default() } else { self.series.clone() },
        }
    }

    /// `{{keys}}` in `text` that have no value (misspelt or unknown bindings).
    pub fn unknown_keys(&self, text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = text;
        while let Some(start) = rest.find("{{") {
            let after = &rest[start + 2..];
            let Some(end) = after.find("}}") else { break };
            let key = after[..end].trim();
            if self.get(key).is_none() && self.series(key).is_none() && dynamic(key).is_none() {
                out.push(key.to_string());
            }
            rest = &after[end + 2..];
        }
        out
    }

    /// Every text binding (public data feed).
    pub fn values(&self) -> &BTreeMap<String, String> {
        if self.over.is_empty() {
            return &self.values;
        }
        self.merged.get_or_init(|| {
            let mut all = self.values.as_ref().clone();
            all.extend(self.over.iter().map(|(k, v)| (k.clone(), v.clone())));
            all
        })
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.over.get(key).or_else(|| self.values.get(key)).map(String::as_str).or_else(|| crate::gfx::sets::catalog_default(key))
    }

    /// Replace every `{{key}}` in `text`. Unknown keys render as "--".
    pub fn apply(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find("{{") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            if let Some(end) = after.find("}}") {
                let key = after[..end].trim();
                match self.get(key) {
                    Some(v) => out.push_str(v),
                    None => out.push_str(dynamic(key).as_deref().unwrap_or("--")),
                }
                rest = &after[end + 2..];
            } else {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
        out.push_str(rest);
        out
    }
}

/// Bindings computed from the key itself, at render time:
/// `{{until:2026-12-25}}` → "Today" / "1 day" / "42 days" / "Passed";
/// `{{until:2026-11-14 18:30}}` (local time) → "25 min" / "3 h 20 min" / "4 days" / "Now".
pub fn dynamic(key: &str) -> Option<String> {
    let target = key.strip_prefix("until:")?.trim();
    countdown(target, chrono::Local::now().naive_local())
}

fn countdown(target: &str, now: chrono::NaiveDateTime) -> Option<String> {
    use chrono::{NaiveDate, NaiveDateTime};
    let plural = |n: i64, unit: &str| if n == 1 { format!("1 {unit}") } else { format!("{n} {unit}s") };
    if let Ok(date) = NaiveDate::parse_from_str(target, "%Y-%m-%d") {
        let days = (date - now.date()).num_days();
        return Some(match days {
            ..=-1 => "Passed".to_string(),
            0 => "Today".to_string(),
            n => plural(n, "day"),
        });
    }
    // "HH:MM" alone is that time today (tomorrow once it has passed): a show start time.
    let at = match NaiveDateTime::parse_from_str(target, "%Y-%m-%d %H:%M") {
        Ok(at) => at,
        Err(_) => {
            let time = chrono::NaiveTime::parse_from_str(target, "%H:%M").ok()?;
            let today = now.date().and_time(time);
            if today < now - chrono::Duration::minutes(10) { today + chrono::Duration::days(1) } else { today }
        }
    };
    let mins = (at - now).num_minutes();
    Some(match mins {
        ..=0 => "Now".to_string(),
        1..=59 => format!("{mins} min"),
        60..=2879 => format!("{} h {} min", mins / 60, mins % 60),
        _ => plural(mins / 1440, "day"),
    })
}

#[cfg(test)]
mod shared_tests {
    use super::Bindings;
    use std::sync::Arc;

    #[test]
    fn shared_table_matches_a_fresh_build() {
        let data = Arc::new(crate::data::WxSnapshot::default());
        let settings = crate::config::Settings::default();
        let a = Bindings::shared(&data, &settings, None, "twc");
        let b = Bindings::shared(&data, &settings, None, "twc");
        assert!(Arc::ptr_eq(&a, &b), "second ask reuses the table");
        // Another radar frame patches only the radar values; everything else matches a build.
        let t = Some(1_795_000_000);
        let patched = Bindings::shared(&data, &settings, t, "classic");
        let fresh = Bindings::build(&data, &settings, t, "classic");
        for key in ["radar.time", "radar.palette", "station", "temp"] {
            assert_eq!(patched.get(key), fresh.get(key), "{key}");
        }
        // The whole table (public feed, workflows) includes values set on a copy.
        assert_eq!(patched.values(), fresh.values());
        let mut copy = a.as_ref().clone();
        copy.set("station", "Changed");
        assert_eq!(copy.get("station"), Some("Changed"));
        assert_eq!(copy.values().get("station").map(String::as_str), Some("Changed"));
        assert_ne!(a.get("station"), Some("Changed"), "the shared table is untouched");
        // Different settings never share a table.
        let mut other = settings.clone();
        other.station_name = "Other Station".into();
        assert_eq!(Bindings::shared(&data, &other, None, "twc").get("station"), Some("Other Station"));
    }
}

#[cfg(test)]
mod countdown_tests {
    use super::countdown;

    #[test]
    fn until_dates_and_times() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 11, 14).unwrap().and_hms_opt(9, 0, 0).unwrap();
        assert_eq!(countdown("2026-11-14", now).as_deref(), Some("Today"));
        assert_eq!(countdown("2026-11-15", now).as_deref(), Some("1 day"));
        assert_eq!(countdown("2026-12-25", now).as_deref(), Some("41 days"));
        assert_eq!(countdown("2026-11-13", now).as_deref(), Some("Passed"));
        assert_eq!(countdown("2026-11-14 09:25", now).as_deref(), Some("25 min"));
        assert_eq!(countdown("2026-11-14 12:20", now).as_deref(), Some("3 h 20 min"));
        assert_eq!(countdown("2026-11-18 09:00", now).as_deref(), Some("4 days"));
        assert_eq!(countdown("2026-11-14 08:00", now).as_deref(), Some("Now"));
        assert_eq!(countdown("next week", now), None);
    }
}

#[cfg(test)]
mod time_of_day_countdown {
    #[test]
    fn hh_mm_counts_to_today_then_tomorrow() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 11, 26).unwrap().and_hms_opt(18, 30, 0).unwrap();
        assert_eq!(super::countdown("19:00", now).as_deref(), Some("30 min"));
        assert_eq!(super::countdown("18:25", now).as_deref(), Some("Now"));
        assert_eq!(super::countdown("08:00", now).as_deref(), Some("13 h 30 min"));
        assert_eq!(super::countdown("25:00", now), None);
    }
}
