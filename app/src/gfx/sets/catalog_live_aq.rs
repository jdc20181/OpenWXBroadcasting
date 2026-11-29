// Air quality and smoke for the catalog's air quality and smoke graphics (included into
// catalog_live.rs). NOAA National Air Quality Forecast Capability guidance from the NWS map
// services (NDGD image services): bias-corrected PM2.5 and near-surface smoke, both in µg/m³,
// sampled at each county's centre with ArcGIS getSamples. Memory only; refreshed hourly (NOAA
// issues the guidance twice a day). A federal source, so no third-party air quality API.

const AQ_BASE: &str = "https://mapservices.weather.noaa.gov/raster/rest/services/air_quality";

/// Hours ahead sampled for PM2.5 (today and tomorrow use the worst slice in each day).
const PM_HOURS: [i64; 8] = [0, 6, 12, 18, 24, 30, 36, 42];
/// Hours ahead sampled for smoke; "Next N hours" uses the worst of the slices within N.
const SMOKE_HOURS: [i64; 9] = [1, 3, 6, 9, 12, 18, 24, 36, 48];
const SMOKE_PERIODS: [(&str, i64); 4] = [("Next 6 hours", 6), ("Next 12 hours", 12), ("Next 24 hours", 24), ("Next 48 hours", 48)];

type CountyValues = std::collections::BTreeMap<String, f32>;

#[derive(Default)]
struct AqStore {
    home: [u64; 2],
    fetched: i64,
    /// The sampled counties: FIPS, centre lon, centre lat.
    sites: Vec<(String, f64, f64)>,
    /// Hours ahead -> county FIPS -> PM2.5 (µg/m³).
    pm25: std::collections::BTreeMap<i64, CountyValues>,
    /// Hours ahead -> county FIPS -> smoke (µg/m³).
    smoke: std::collections::BTreeMap<i64, CountyValues>,
    /// Unix time the hours count from (the top of the hour of the pull).
    base: i64,
}

fn aq_store() -> &'static std::sync::RwLock<AqStore> {
    static S: std::sync::OnceLock<std::sync::RwLock<AqStore>> = std::sync::OnceLock::new();
    S.get_or_init(|| std::sync::RwLock::new(AqStore::default()))
}

/// The counties the county, regional, state and multi-state graphics show, with their centres.
fn aq_sites(home: crate::config::GeoView) -> Vec<(String, f64, f64)> {
    let Some(all) = crate::map::boundaries::counties_named() else { return Vec::new() };
    let mut settings = Settings::default();
    settings.home = home;
    let mut out = std::collections::BTreeMap::new();
    for cov in [super::observed::Coverage::County, super::observed::Coverage::Region, super::observed::Coverage::State, super::observed::Coverage::Multi] {
        for c in board::selected(&all, &super::observed::report_scope(&settings, cov)) {
            let (x, y) = board::centre(c);
            out.insert(c.fips.clone(), (x, y));
        }
    }
    out.into_iter().map(|(f, (x, y))| (f, x, y)).collect()
}

/// Sample one NDGD image service at the sites for one time (ms); None when the service fails.
async fn aq_samples(service: &str, sites: &[(String, f64, f64)], time_ms: i64) -> Option<CountyValues> {
    let mut out = CountyValues::new();
    for chunk in sites.chunks(250) {
        let pts: Vec<[f64; 2]> = chunk.iter().map(|s| [s.1, s.2]).collect();
        let geometry = serde_json::json!({ "points": pts, "spatialReference": { "wkid": 4326 } }).to_string();
        let url = format!("{AQ_BASE}/{service}/ImageServer/getSamples");
        let form = [("geometry", geometry), ("geometryType", "esriGeometryMultipoint".into()), ("time", time_ms.to_string()), ("returnFirstValueOnly", "true".into()), ("f", "json".into())];
        let resp = reqwest::Client::new().post(&url).form(&form).timeout(std::time::Duration::from_secs(40)).send().await.ok()?;
        let v: serde_json::Value = resp.error_for_status().ok()?.json().await.ok()?;
        for s in v.get("samples")?.as_array()? {
            let id = s.get("locationId")?.as_u64()? as usize;
            let val = s.get("value").and_then(|x| x.as_str()).and_then(|x| x.parse::<f32>().ok()).filter(|x| x.is_finite() && *x >= 0.0 && *x < 5000.0);
            if let (Some(site), Some(val)) = (chunk.get(id), val) {
                out.insert(site.0.clone(), val);
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Pull PM2.5 and smoke ahead, at most once an hour (or when home moves).
async fn refresh_aq(home: crate::config::GeoView) {
    let now = chrono::Utc::now().timestamp();
    let key = [home.lon.to_bits(), home.lat.to_bits()];
    if aq_store().read().ok().is_some_and(|s| s.home == key && now - s.fetched < 3600) {
        return;
    }
    let sites = aq_sites(home);
    if sites.is_empty() {
        return;
    }
    let base = now / 3600 * 3600;
    let mut pm25 = std::collections::BTreeMap::new();
    for h in PM_HOURS {
        if let Some(v) = aq_samples("ndgd_apm25_hr01_bc", &sites, (base + h * 3600) * 1000).await {
            pm25.insert(h, v);
        }
    }
    let mut smoke = std::collections::BTreeMap::new();
    for h in SMOKE_HOURS {
        if let Some(v) = aq_samples("ndgd_smoke_sfc_1hr_avg_time", &sites, (base + h * 3600) * 1000).await {
            smoke.insert(h, v);
        }
    }
    if pm25.is_empty() && smoke.is_empty() {
        return;
    }
    if let Ok(mut s) = aq_store().write() {
        *s = AqStore { home: key, fetched: now, sites, pm25, smoke, base };
    }
}

/// EPA AQI category for PM2.5 (2024 breakpoints), as a legend index.
fn pm25_aqi(v: f32) -> usize {
    match v {
        v if v <= 9.0 => 0,
        v if v <= 35.4 => 1,
        v if v <= 55.4 => 2,
        v if v <= 125.4 => 3,
        v if v <= 225.4 => 4,
        _ => 5,
    }
}

/// Near-surface smoke class, as a legend index.
fn smoke_class(v: f32) -> usize {
    match v {
        v if v < 5.0 => 0,
        v if v < 12.0 => 1,
        v if v < 35.0 => 2,
        v if v < 55.0 => 3,
        _ => 4,
    }
}

const AQI_LEGEND: [(&str, &str); 6] = [("Good", "#00E400"), ("Moderate", "#FFFF00"), ("Unhealthy for sensitive groups", "#FF7E00"), ("Unhealthy", "#FF0000"), ("Very unhealthy", "#8F3F97"), ("Hazardous", "#7E0023")];
const SMOKE_LEGEND: [(&str, &str); 5] = [("Little or none", "#2E4A62"), ("Light", "#C9B79C"), ("Moderate", "#A8865C"), ("Heavy", "#7A5230"), ("Very heavy", "#4A2E1A")];
const AQ_NOTE: &str = "NOAA air quality forecast guidance (bias-corrected PM2.5) • EPA AQI categories • not a monitor reading";

/// The worst value per county over the slices that pass `keep`.
fn worst_of(slices: &std::collections::BTreeMap<i64, CountyValues>, keep: impl Fn(i64) -> bool) -> CountyValues {
    let mut worst = CountyValues::new();
    for (_, m) in slices.iter().filter(|(h, _)| keep(**h)) {
        for (k, v) in m {
            let e = worst.entry(k.clone()).or_insert(0.0);
            *e = e.max(*v);
        }
    }
    worst
}

/// PM2.5 for "Now", "Today" or "Tomorrow" (the worst sampled hour of that local day), with the
/// period's label.
fn pm25_for(store: &AqStore, period: &str, now: chrono::DateTime<chrono::Local>) -> Option<(CountyValues, String)> {
    let day = |h: i64| local(store.base + h * 3600).date_naive();
    let today = now.date_naive();
    let (values, label) = match period {
        "Now" => (store.pm25.get(&0)?.clone(), format!("Forecast for {}", when(local(store.base)))),
        "Today" => (worst_of(&store.pm25, |h| day(h) == today), format!("Rest of today, {}", today.format("%a %b %-d"))),
        "Tomorrow" => {
            let t = today.succ_opt()?;
            (worst_of(&store.pm25, |h| day(h) == t), format!("Tomorrow, {}", t.format("%a %b %-d")))
        }
        _ => return None,
    };
    (!values.is_empty()).then_some((values, label))
}

/// A county map coloured by legend class, with the highest counties listed.
fn aq_county_map(s: Spec, c: &LiveCtx, values: &std::collections::BTreeMap<String, (usize, f32)>, legend: &[(&str, &str)], legend_title: &str, title: &str, valid: &str, note: &str, row_text: impl Fn(usize, f32) -> String) -> Option<Input> {
    let mut sc = scene(s, c, legend_title, legend, title, valid, note);
    let all = crate::map::boundaries::counties_named()?;
    let counties = board::selected(&all, &sc.scope);
    let mut fill = std::collections::BTreeMap::new();
    let mut rows: Vec<(f32, String, String)> = Vec::new();
    for county in &counties {
        if let Some((k, v)) = values.get(&county.fips) {
            fill.insert(county.fips.clone(), *k);
            rows.push((*v, county.name.clone(), row_text(*k, *v)));
        }
    }
    if counties.is_empty() || fill.len() * 10 < counties.len() * 8 {
        return None;
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let worst = fill.values().max().copied().unwrap_or(0);
    sc.panels[0].headline = cut(format!("Worst: {}", legend[worst].0), 58);
    sc.panels[0].summary_title = "Highest".into();
    sc.panels[0].summary = Some(if worst == 0 { vec![("All counties".to_string(), legend[0].0.to_string())] } else { rows.into_iter().take(7).map(|(_, a, b)| (cut(a, 98), cut(b, 38))).collect() });
    sc.panels[0].counties = Some(fill);
    let mut f = frame(title, valid, note, "µg/m³");
    f.scene = Some(sc);
    input(s, "NOAA National Air Quality Forecast Capability (NWS map services)", valid, vec![f])
}

/// Every air quality and smoke graphic: county maps, and cards for the home point.
fn air_quality(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    let store = aq_store().read().ok()?;
    if store.home != [c.settings.home.lon.to_bits(), c.settings.home.lat.to_bits()] || c.now.timestamp() - store.fetched > 3 * 3600 {
        return None;
    }
    if t == "Smoke forecast" {
        let hours = SMOKE_PERIODS.iter().find(|p| p.0 == s.period)?.1;
        let worst = worst_of(&store.smoke, |h| h <= hours);
        if worst.is_empty() {
            return None;
        }
        let values = worst.into_iter().map(|(k, v)| (k, (smoke_class(v), v))).collect();
        let valid = format!("{} to {}", when(local(store.base)), when(local(store.base + hours * 3600)));
        drop(store);
        return aq_county_map(s, c, &values, &SMOKE_LEGEND, "Near-surface smoke, worst hour (µg/m³)", &format!("Smoke forecast, next {hours} hours"), &valid, "NOAA air quality forecast guidance • near-surface smoke from fires", |_, v| format!("{v:.0} µg/m³"));
    }
    let (pm, valid) = pm25_for(&store, s.period, c.now)?;
    if s.kind == Kind::Cards {
        // The sampled county centre nearest home.
        let (lat, lon) = (c.settings.home.lat, c.settings.home.lon);
        let near = store.sites.iter().filter(|x| pm.contains_key(&x.0)).min_by(|a, b| ((a.2 - lat).powi(2) + (a.1 - lon).powi(2)).total_cmp(&((b.2 - lat).powi(2) + (b.1 - lon).powi(2))))?;
        let v = *pm.get(&near.0)?;
        drop(store);
        let aqi = crate::grid::epa_aqi(v, &crate::grid::PM25_BREAKS);
        let cat = AQI_LEGEND[pm25_aqi(v)].0;
        let mut f = frame(if s.period == "Now" { "Air quality now" } else { "Air quality forecast" }, &valid, AQ_NOTE, "AQI");
        f.values = vec![d("Location", area_name(c)), d("Product", "Fine particles (PM2.5) forecast"), d("Value / category", format!("AQI {aqi:.0} • {cat}")), d("Units", format!("EPA AQI ({v:.1} µg/m³ PM2.5)")), d("Valid period", &valid), d("Source", "NOAA air quality forecast guidance")];
        return input(s, "NOAA National Air Quality Forecast Capability (NWS map services)", valid, vec![f]);
    }
    let values = pm.into_iter().map(|(k, v)| (k, (pm25_aqi(v), v))).collect();
    drop(store);
    let title = if t == "Air quality map" { "Air quality: fine particles".to_string() } else { format!("Air quality, {}", s.period.to_lowercase()) };
    aq_county_map(s, c, &values, &AQI_LEGEND, "Air quality index from fine particles (PM2.5)", &title, &valid, AQ_NOTE, |k, v| format!("{} • {v:.1} µg/m³", AQI_LEGEND[k].0))
}

#[cfg(test)]
mod aq_tests {
    use super::*;

    #[test]
    fn aqi_and_smoke_classes_follow_the_breakpoints() {
        assert_eq!([5.0, 9.0, 9.1, 35.4, 40.0, 100.0, 200.0, 300.0].map(pm25_aqi), [0, 0, 1, 1, 2, 3, 4, 5]);
        assert_eq!([0.0, 6.0, 20.0, 40.0, 80.0].map(smoke_class), [0, 1, 2, 3, 4]);
    }

    #[test]
    #[ignore = "downloads NOAA air quality guidance"]
    fn live_air_quality_fills_its_graphics() {
        let home = crate::config::GeoView { lat: 38.39, lon: -86.93, ..Settings::default().home };
        crate::net::runtime().block_on(refresh_aq(home));
        let st = aq_store().read().unwrap();
        eprintln!("pm25 slices {:?} smoke slices {:?}", st.pm25.iter().map(|(h, m)| (*h, m.len())).collect::<Vec<_>>(), st.smoke.iter().map(|(h, m)| (*h, m.len())).collect::<Vec<_>>());
        assert!(!st.pm25.is_empty());
        drop(st);
        let mut settings = Settings::default();
        settings.home = home;
        let c = LiveCtx { data: Default::default(), settings, gen: 1, fp: (0, 0, 0, 0, 0), now: chrono::Local::now() };
        let (mut ok, mut all) = (0, 0);
        for &s in SPECS.iter().filter(|s| family(**s) == Some(Fam::AirQuality)) {
            all += 1;
            if let Some(p) = produce(s, 0, &c) {
                assert!(checked(s, &serde_json::to_string(&p).unwrap()).is_some(), "{} {} rejected", s.id, s.title);
                ok += 1;
            } else {
                eprintln!("not filled: {} ({} {})", s.title, s.scope, s.period);
            }
        }
        eprintln!("air quality / smoke filled {ok} of {all}");
        assert!(ok * 10 >= all * 7);
    }
}
