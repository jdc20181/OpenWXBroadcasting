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

/// One live context per catalog model name (CWXB-248: every model's maps fill, not only the
/// model Map Studio has loaded).
fn model_live() -> &'static std::sync::RwLock<std::collections::HashMap<&'static str, std::sync::Arc<ModelLive>>> {
    static S: std::sync::OnceLock<std::sync::RwLock<std::collections::HashMap<&'static str, std::sync::Arc<ModelLive>>>> = std::sync::OnceLock::new();
    S.get_or_init(Default::default)
}
static MODEL_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Payloads built per (entry, frame), with the generation they were built for.
type ModelMemo = std::collections::HashMap<(&'static str, usize), (u64, Option<String>)>;
fn model_memo() -> &'static std::sync::Mutex<ModelMemo> {
    static M: std::sync::OnceLock<std::sync::Mutex<ModelMemo>> = std::sync::OnceLock::new();
    M.get_or_init(Default::default)
}

/// Grids of models other than the one Map Studio has loaded, fetched for these graphics.
fn extra_grids() -> &'static std::sync::RwLock<std::collections::HashMap<crate::grid::GridModel, std::sync::Arc<crate::grid::WxGrid>>> {
    static G: std::sync::OnceLock<std::sync::RwLock<std::collections::HashMap<crate::grid::GridModel, std::sync::Arc<crate::grid::WxGrid>>>> = std::sync::OnceLock::new();
    G.get_or_init(Default::default)
}

/// The settings of the last bind (home point, process isolation) for background fetches.
fn last_settings() -> &'static std::sync::RwLock<Option<Settings>> {
    static L: std::sync::OnceLock<std::sync::RwLock<Option<Settings>>> = std::sync::OnceLock::new();
    L.get_or_init(Default::default)
}

/// Every model grid on hand: the one Map Studio loaded plus grids fetched for the catalog maps,
/// one per model, fresh ones only (CWXB-248 multi-model snow graphics).
pub(super) fn model_grids(loaded: Option<&std::sync::Arc<crate::grid::WxGrid>>) -> Vec<std::sync::Arc<crate::grid::WxGrid>> {
    let now = chrono::Utc::now().timestamp();
    let mut out: Vec<std::sync::Arc<crate::grid::WxGrid>> = loaded.cloned().into_iter().collect();
    if let Ok(extra) = extra_grids().read() {
        for g in extra.values() {
            if now - g.fetched_at < 3 * EXTRA_GRID_MAX_AGE && !out.iter().any(|x| x.model == g.model) {
                out.push(g.clone());
            }
        }
    }
    out
}

/// Tests: put a grid in the fetched-grid store, as a background fetch would.
#[cfg(test)]
pub(super) fn insert_test_grid(g: crate::grid::WxGrid) {
    if let Ok(mut grids) = extra_grids().write() {
        grids.insert(g.model, std::sync::Arc::new(g));
    }
}

/// Ask for the grids the multi-model snow graphics compare (each at most once per 30 minutes).
pub(super) fn request_snow_models() {
    for name in ["GFS", "NBM", "ECMWF IFS", "Canadian GDPS", "HRRR"] {
        request_model_grid(name);
    }
}

/// The grid model behind a catalog model name.
fn grid_model_for(name: &str) -> Option<crate::grid::GridModel> {
    use crate::grid::GridModel as G;
    [G::Gfs, G::Hrrr, G::Nam, G::Nbm, G::Ecmwf, G::Gem, G::Rap, G::Rrfs3].into_iter().find(|m| live_model_name(*m) == Some(name))
}

/// How long a fetched grid is used before it is fetched again (model runs are hourly to 6-hourly).
const EXTRA_GRID_MAX_AGE: i64 = 60 * 60;

/// A graphic for `model` was drawn without data: fetch that model's grid for the home area in the
/// background (NOAA open data through the data process; at most once per 30 minutes per model).
fn request_model_grid(name: &str) {
    let Some(model) = grid_model_for(name) else { return };
    let Some(settings) = last_settings().read().ok().and_then(|s| s.clone()) else { return };
    static ASKED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<crate::grid::GridModel, std::time::Instant>>> = std::sync::OnceLock::new();
    {
        let Ok(mut asked) = ASKED.get_or_init(Default::default).lock() else { return };
        if asked.get(&model).is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(30 * 60)) {
            return;
        }
        asked.insert(model, std::time::Instant::now());
    }
    crate::net::runtime().spawn(async move {
        let view = settings.home;
        // With upper-air data where the model has it, so Kuchera snowfall can be filled too.
        let extended = crate::grid::effective_model(model, view, true) == model;
        match crate::isolation::data_worker::grid(settings.process_isolation, view, extended, false, model, false).await {
            // Only that model's own data: a fallback to another model would carry the wrong name.
            Ok(g) if g.model == model => {
                log::info!("model graphics: {} grid loaded for the catalog maps", model.label());
                if let Ok(mut grids) = extra_grids().write() {
                    grids.insert(model, std::sync::Arc::new(g));
                }
            }
            Ok(g) => log::info!("model graphics: {} isn't available here (got {})", model.label(), g.model.label()),
            Err(e) => log::warn!("model graphics: {} grid: {e:#}", model.label()),
        }
    });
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
        G::Rap => "RAP",
        // NOAA retired the NAM 3 km; RRFS 3 km fills its entries (the source line says RRFS).
        G::Rrfs3 => "NAM 3 km",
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
        // CWXB-248: the grid's own Kuchera accumulation (only from a grid with upper-air data).
        "Snowfall Kuchera" => (Var::KucheraAcc, true),
        // Liquid that falls as freezing rain or mix (grid precipitation type), summed hour by hour.
        "Freezing rain accumulation" | "Ice accumulation" => (Var::Precip, true),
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
    if let Ok(mut l) = last_settings().write() {
        if l.as_ref() != Some(settings) {
            *l = Some(settings.clone());
        }
    }
    let now = chrono::Utc::now().timestamp();
    // The loaded grid first, then grids fetched for these graphics (fresh ones only).
    let mut grids: Vec<std::sync::Arc<crate::grid::WxGrid>> = data.grid.clone().into_iter().collect();
    if let Ok(extra) = extra_grids().read() {
        for g in extra.values() {
            if now - g.fetched_at >= 3 * EXTRA_GRID_MAX_AGE || !g.covers(settings.home) {
                continue;
            }
            // A fetched grid with upper-air data replaces a loaded one without it (Kuchera).
            match grids.iter().position(|x| x.model == g.model) {
                Some(i) if g.extended && !grids[i].extended => grids[i] = g.clone(),
                Some(_) => {}
                None => grids.push(g.clone()),
            }
        }
    }
    for grid in grids {
        live_bind_model(b, grid, settings, now);
    }
}

fn live_bind_model(b: &mut Bindings, grid: std::sync::Arc<crate::grid::WxGrid>, settings: &Settings, now: i64) {
    let Some(model) = live_model_name(grid.model) else { return };
    let ctx = {
        let current = model_live().read().ok().and_then(|s| s.get(model).cloned());
        match current {
            Some(c) if std::sync::Arc::ptr_eq(&c.grid, &grid) && c.settings == *settings && c.now / 600 == now / 600 => c,
            _ => {
                let gen = MODEL_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                let c = std::sync::Arc::new(ModelLive { grid: grid.clone(), settings: settings.clone(), gen, now });
                if let Ok(mut s) = model_live().write() {
                    s.insert(model, c.clone());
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
        b.set(&format!("{p}.source"), &format!("Source: {} model • County centres", grid.model.credit()));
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
    // Kuchera needs the upper-air temperatures; without them it would just be 10:1.
    if var == crate::grid::Var::KucheraAcc && !g.extended {
        return None;
    }
    let ice = matches!(s.metric, "Freezing rain accumulation" | "Ice accumulation");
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
            if ice {
                // Hourly liquid falling as freezing rain / mix, from now to the valid time.
                let mut sum = 0.0f32;
                let mut h = t_now;
                while h < tf {
                    if let Some((rate, crate::grid::PrecipKind::Mix)) = g.precip(h, lat, lon) {
                        sum += rate;
                    }
                    h += 1.0;
                }
                return sum.is_finite().then_some(sum);
            }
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
    let ctx = model_live().read().ok()?.get(s.model)?.clone();
    if let Ok(memo) = model_memo().lock() {
        if let Some((gen, v)) = memo.get(&(s.key, frame)) {
            if *gen == ctx.gen {
                return v.clone();
            }
        }
    }
    let made = live_produce(s, frame, &ctx);
    if let Ok(mut memo) = model_memo().lock() {
        // Keep the memo small: entries of older generations go.
        let current: std::collections::HashSet<u64> = model_live().read().map(|m| m.values().map(|c| c.gen).collect()).unwrap_or_default();
        memo.retain(|_, (gen, _)| current.contains(gen));
        memo.insert((s.key, frame), (ctx.gen, made.clone()));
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
