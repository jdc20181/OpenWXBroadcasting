// Live model maps (CWXB-65): fills the model catalog's single-time, animated-loop and 4-panel
// timeline maps from the NOAA model grid the app already downloads (Settings > Data > model).
// Only entries whose model is the grid's model are filled; every other entry keeps "Approved
// model data not available yet". Bindings carry a short `live:<generation>:<frame>` marker and
// the county scene is built when the graphic is drawn (same pattern as the catalog's live data).

struct ModelLive {
    grid: std::sync::Arc<crate::grid::WxGrid>,
    settings: Settings,
    gen: u64,
    now: i64,
}

fn model_live() -> &'static std::sync::RwLock<Option<std::sync::Arc<ModelLive>>> {
    static S: std::sync::OnceLock<std::sync::RwLock<Option<std::sync::Arc<ModelLive>>>> = std::sync::OnceLock::new();
    S.get_or_init(|| std::sync::RwLock::new(None))
}
type ModelMemo = (u64, std::collections::HashMap<(&'static str, usize), Option<String>>);
fn model_memo() -> &'static std::sync::Mutex<ModelMemo> {
    static M: std::sync::OnceLock<std::sync::Mutex<ModelMemo>> = std::sync::OnceLock::new();
    M.get_or_init(|| std::sync::Mutex::new((0, std::collections::HashMap::new())))
}

/// The catalog's model name for the grid's model, when the catalog has entries for it.
fn live_model_name(m: crate::grid::GridModel) -> Option<&'static str> {
    use crate::grid::GridModel as G;
    Some(match m {
        G::Gfs => "GFS",
        G::Hrrr => "HRRR",
        G::Nam => "RRFS",
        G::Nbm => "NBM",
        G::Ecmwf => "ECMWF IFS",
        G::Gem => "Canadian GDPS",
        _ => return None,
    })
}

/// Grid variable for a catalog metric, and whether it accumulates from now to the valid time.
fn live_var(metric: &str) -> Option<(crate::grid::Var, bool)> {
    use crate::grid::Var;
    Some(match metric {
        "2 m temperature" => (Var::Temp, false),
        "Dew point" => (Var::Dew, false),
        "Relative humidity 2 m" => (Var::Rh, false),
        "Wind gusts" => (Var::Gust, false),
        "10 m wind" => (Var::Wind, false),
        "Total cloud cover" | "Sky cover" => (Var::Cloud, false),
        "Feels like" | "Apparent temperature" => (Var::Feels, false),
        "CAPE" => (Var::Cape, false),
        "Total precipitation" => (Var::RainAcc, true),
        "Snowfall 10:1" | "Snowfall" => (Var::SnowAcc, true),
        _ => return None,
    })
}

/// Hours ahead of each of the four times (short-range models step every 3 hours).
fn live_leads(model: &str) -> [i64; 4] {
    if matches!(model, "HRRR" | "RRFS") { [3, 6, 9, 12] } else { [6, 12, 18, 24] }
}

fn live_supported(s: Spec) -> bool {
    !ensemble_metric(s.metric) && additional_model_style(s.metric).is_none() && live_var(s.metric).is_some() && s.scope != "National"
}

/// Keep the grid for drawing and put a live marker on every entry it can fill.
pub(super) fn live_bind(b: &mut Bindings, data: &crate::data::WxSnapshot, settings: &Settings) {
    let Some(grid) = data.grid.clone() else { return };
    let Some(model) = live_model_name(grid.model) else { return };
    let now = chrono::Utc::now().timestamp();
    let ctx = {
        let current = model_live().read().ok().and_then(|s| s.clone());
        match current {
            Some(c) if std::sync::Arc::ptr_eq(&c.grid, &grid) && c.settings == *settings && c.now / 600 == now / 600 => c,
            other => {
                let c = std::sync::Arc::new(ModelLive { grid: grid.clone(), settings: settings.clone(), gen: other.map(|c| c.gen + 1).unwrap_or(1), now });
                if let Ok(mut s) = model_live().write() {
                    *s = Some(c.clone());
                }
                c
            }
        }
    };
    let run = grid.times.first().and_then(|t| chrono::DateTime::from_timestamp(*t, 0)).map(|t| t.format("%b %-d %HZ").to_string()).unwrap_or_default();
    let mut done = std::collections::HashSet::new();
    for &s in SPECS.iter().filter(|s| s.model == model && live_supported(**s)) {
        let p = prefix(s);
        if !done.insert(p.clone()) {
            continue;
        }
        if is_loop(s) {
            for frame in 0..4 {
                b.set(&format!("{p}.payload_{frame}"), &format!("live:{}:{frame}", ctx.gen));
            }
        } else {
            b.set(&format!("{p}.payload"), &format!("live:{}:0", ctx.gen));
        }
        b.set(&format!("{p}.subtitle"), &format!("{} • {} • Grid from {run}", s.scope, s.view));
        b.set(&format!("{p}.source"), &format!("Source: NOAA {model} model (via NOAA open data) • County centres"));
        b.set(&format!("{p}.note"), "Model guidance, not an official forecast • Each county coloured by the model value at its centre");
    }
}

/// Lower edge of each legend band, read from its label ("Below 20°F" = no lower edge).
fn band_floor(label: &str) -> f32 {
    if label.trim_start().to_lowercase().starts_with("below") {
        return f32::NEG_INFINITY;
    }
    let mut num = String::new();
    for c in label.chars() {
        if c.is_ascii_digit() || c == '.' || (c == '-' && num.is_empty()) {
            num.push(c);
        } else if !num.is_empty() && num != "-" {
            break;
        } else {
            num.clear();
        }
    }
    num.parse().unwrap_or(f32::NEG_INFINITY)
}

fn live_band(palette: Palette, legend: &[Band], v: f32) -> Option<usize> {
    match palette {
        Palette::RainTotal => crate::grid::RAIN_TOTAL_STOPS.iter().rposition(|(min, _)| v >= *min),
        Palette::SnowTotal => crate::grid::SNOW_TOTAL_STOPS.iter().rposition(|(min, _)| v >= *min),
        Palette::Category => legend.iter().rposition(|b| v >= band_floor(&b.label)),
    }
}

fn live_tf(g: &crate::grid::WxGrid, t: i64) -> Option<f32> {
    let times = &g.times;
    if times.is_empty() || t < times[0] || t > *times.last()? {
        return None;
    }
    let i = times.partition_point(|x| *x <= t).saturating_sub(1).min(times.len() - 1);
    let next = times.get(i + 1).copied().unwrap_or(times[i] + 3600);
    Some(i as f32 + ((t - times[i]) as f32 / (next - times[i]).max(1) as f32).clamp(0., 1.))
}

/// Build the payload JSON for one entry and frame from the kept grid.
fn live_produce(s: Spec, frame: usize, c: &ModelLive) -> Option<String> {
    let g = &c.grid;
    let (var, accumulate) = live_var(s.metric)?;
    let mut p = empty_input(s, &c.settings, frame);
    let all = crate::map::boundaries::counties_named()?;
    let counties = board::selected(&all, &p.scene.scope);
    if counties.is_empty() {
        return None;
    }
    let leads = live_leads(s.model);
    let start = (c.now / 3600) * 3600;
    let t_now = live_tf(g, start.max(g.times[0]))?;
    let tz = chrono::Local::now().offset().to_owned();
    let n = p.scene.panels.len();
    let palette = p.scene.palette;
    let legend = board::bands(&p.scene);
    let unit = p.scene.legend_title.split('•').nth(1).map(|u| u.trim().to_string()).unwrap_or_default();
    for (i, panel) in p.scene.panels.iter_mut().enumerate() {
        let lead = if is_loop(s) {
            leads[frame.min(3)]
        } else if n == 4 {
            leads[i]
        } else {
            leads[3]
        };
        let valid = start + lead * 3600;
        let tf = live_tf(g, valid)?;
        let value = |lat: f64, lon: f64| -> Option<f32> {
            let v = g.sample(var, tf, lat, lon)?;
            let v = if accumulate { (v - g.sample(var, t_now, lat, lon)?).max(0.) } else { v };
            v.is_finite().then_some(v)
        };
        let mut fill = std::collections::BTreeMap::new();
        let mut sampled = 0;
        for county in &counties {
            let (lon, lat) = board::centre(county);
            if let Some(v) = value(lat, lon) {
                sampled += 1;
                if let Some(b) = live_band(palette, &legend, v) {
                    fill.insert(county.fips.clone(), b);
                }
            }
        }
        if sampled * 10 < counties.len() * 8 {
            return None; // the grid doesn't cover this area (or lacks the field)
        }
        let when = chrono::DateTime::from_timestamp(valid, 0)?.with_timezone(&tz);
        panel.valid = format!("Valid {} (+{lead}h)", when.format("%a %-I %p"));
        let home = value(c.settings.home.lat, c.settings.home.lon);
        panel.detail = match (home, accumulate) {
            (Some(v), true) => format!("Home: {v:.1} {unit} from now to +{lead}h"),
            (Some(v), false) => format!("Home: {v:.0} {unit}"),
            (None, _) => String::new(),
        };
        panel.counties = Some(fill);
    }
    p.scene.reviewed = true;
    serde_json::to_string(&p).ok()
}

/// The payload behind a `live:` marker (built once per generation).
fn live_payload(s: Spec, raw: &str) -> Option<String> {
    let frame: usize = raw.strip_prefix("live:")?.split(':').nth(1).and_then(|f| f.parse().ok()).unwrap_or(0);
    let ctx = model_live().read().ok()?.clone()?;
    if let Ok(memo) = model_memo().lock() {
        if memo.0 == ctx.gen {
            if let Some(v) = memo.1.get(&(s.key, frame)) {
                return v.clone();
            }
        }
    }
    let made = live_produce(s, frame, &ctx);
    if let Ok(mut memo) = model_memo().lock() {
        if memo.0 != ctx.gen {
            memo.0 = ctx.gen;
            memo.1.clear();
        }
        memo.1.insert((s.key, frame), made.clone());
    }
    made
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    fn band_floors_follow_labels() {
        assert_eq!(band_floor("Below 20°F"), f32::NEG_INFINITY);
        assert_eq!(band_floor("20 to <32°F"), 20.);
        assert_eq!(band_floor("105°F and above"), 105.);
        assert_eq!(band_floor("-10 to <0°F"), -10.);
        let (_, palette, legend) = style("2 m temperature");
        assert_eq!(live_band(palette, &legend, 10.), Some(0));
        assert_eq!(live_band(palette, &legend, 33.), Some(2));
        assert_eq!(live_band(palette, &legend, 120.), Some(legend.len() - 1));
    }

    #[test]
    fn live_entries_exist_for_every_grid_model() {
        use crate::grid::GridModel as G;
        for m in [G::Gfs, G::Hrrr, G::Nam, G::Nbm, G::Ecmwf, G::Gem] {
            let name = live_model_name(m).unwrap();
            let n = SPECS.iter().filter(|s| s.model == name && live_supported(**s)).count();
            assert!(n > 0, "{name} has no live entries");
            assert!(SPECS.iter().any(|s| s.model == name && live_supported(*s) && s.view == "4-panel timeline"));
        }
    }
}
