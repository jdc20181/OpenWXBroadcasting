// NWS forecast grids (NDFD) and NOHRSC snow depth for the catalog (included into catalog_live.rs).
// The official NWS forecast high (days) and low (nights) from the NWS map services (NDFD_temp:
// MaxTemp Days 1-3, MinTemp Nights 1-2), and the NOHRSC snow depth analysis, read at each
// county's centre with MapServer identify. Memory only; refreshed hourly in its own task
// (identify takes about 25 s per 100 points, so it never holds up the image refresh).
// The NDFD service carries no Day 4-7 grids, so those entries stay "not available".

const NDFD_URL: &str = "https://mapservices.weather.noaa.gov/raster/rest/services/NDFD/NDFD_temp/MapServer/identify";
const SNOW_URL: &str = "https://mapservices.weather.noaa.gov/raster/rest/services/snow/NOHRSC_Snow_Analysis/MapServer/identify";
/// (raster layer id, high?) for MaxTemp Day 1-3 and MinTemp Day 1-2.
const NDFD_LAYERS: [(u32, bool); 5] = [(127, true), (131, true), (135, true), (140, false), (144, false)];
/// NOHRSC snow depth raster layer.
const SNOW_DEPTH_LAYER: u32 = 3;

#[derive(Default)]
struct NdfdStore {
    home: [u64; 2],
    fetched: i64,
    /// (high?, period end in Unix time, issued text, county FIPS -> °F).
    grids: Vec<(bool, i64, String, CountyValues)>,
    /// NOHRSC snow depth: (analysis time text, county FIPS -> depth in the service's units).
    snow_depth: Option<(String, CountyValues)>,
}

fn ndfd_store() -> &'static std::sync::RwLock<NdfdStore> {
    static S: std::sync::OnceLock<std::sync::RwLock<NdfdStore>> = std::sync::OnceLock::new();
    S.get_or_init(|| std::sync::RwLock::new(NdfdStore::default()))
}

/// End time of the period from a raster name such as "maxt_conus_20261127T210000Z_20261128T000000Z".
fn ndfd_period_end(name: &str) -> Option<i64> {
    let last = name.rsplit('_').next()?;
    chrono::NaiveDateTime::parse_from_str(last, "%Y%m%dT%H%M%SZ").ok().map(|t| t.and_utc().timestamp())
}

/// Identify one raster layer at the sites, 100 points per request (identify answers at most a
/// few hundred results). Results come back in point order; a chunk whose count doesn't match
/// its points is skipped rather than risk shifting values. The service's mosaic doesn't always
/// answer a layer from the same raster (during NWS updates one chunk can get Day 1 and the next
/// Day 5), so every value is kept under the name of the raster it came from.
/// Returns raster name -> (issued text, county FIPS -> value).
async fn identify_layer(url: &str, layer: u32, sites: &[(String, f64, f64)], ok: impl Fn(f32) -> bool) -> std::collections::BTreeMap<String, (String, CountyValues)> {
    let mut out: std::collections::BTreeMap<String, (String, CountyValues)> = std::collections::BTreeMap::new();
    for chunk in sites.chunks(100) {
        let pts: Vec<[f64; 2]> = chunk.iter().map(|s| [s.1, s.2]).collect();
        let geometry = serde_json::json!({ "points": pts, "spatialReference": { "wkid": 4326 } }).to_string();
        let form = [
            ("geometry", geometry),
            ("geometryType", "esriGeometryMultipoint".into()),
            ("layers", format!("all:{layer}")),
            ("tolerance", "0".into()),
            ("mapExtent", "-125,24,-66,50".into()),
            ("imageDisplay", "1000,600,96".into()),
            ("returnGeometry", "false".into()),
            ("f", "json".into()),
        ];
        let Ok(resp) = reqwest::Client::new().post(url).form(&form).timeout(std::time::Duration::from_secs(120)).send().await else { continue };
        let Ok(v) = resp.json::<serde_json::Value>().await else { continue };
        let Some(results) = v.get("results").and_then(|r| r.as_array()) else { continue };
        let rs: Vec<&serde_json::Value> = results.iter().filter(|r| r.get("layerId").and_then(|x| x.as_u64()) == Some(layer as u64)).collect();
        if rs.len() != chunk.len() {
            continue;
        }
        for (site, r) in chunk.iter().zip(rs) {
            let a = &r["attributes"];
            let name = a.get("name").and_then(|x| x.as_str()).unwrap_or_default().to_string();
            let val = a.get("Service Pixel Value").and_then(|x| x.as_str()).and_then(|x| x.parse::<f32>().ok()).filter(|x| x.is_finite() && ok(*x));
            if let Some(val) = val {
                let slot = out.entry(name).or_insert_with(|| (a.get("idp_issueddate").and_then(|x| x.as_str()).unwrap_or_default().to_string(), CountyValues::new()));
                slot.1.insert(site.0.clone(), val);
            }
        }
    }
    out
}

/// The five NDFD layers, fetched side by side, as (high?, period end, issued, values) per raster.
async fn ndfd_samples(sites: &[(String, f64, f64)]) -> Vec<(bool, i64, String, CountyValues)> {
    let temp_ok = |v: f32| (-80.0..140.0).contains(&v);
    let pulls = futures_util::future::join_all(NDFD_LAYERS.iter().map(|(id, _)| identify_layer(NDFD_URL, *id, sites, temp_ok))).await;
    let mut by_name: std::collections::BTreeMap<String, (String, CountyValues)> = std::collections::BTreeMap::new();
    for (name, (issued, values)) in pulls.into_iter().flatten() {
        let slot = by_name.entry(name).or_insert_with(|| (issued, CountyValues::new()));
        slot.1.extend(values);
    }
    by_name
        .into_iter()
        .filter_map(|(name, (issued, values))| {
            let high = name.starts_with("maxt");
            (high || name.starts_with("mint")).then_some(())?;
            Some((high, ndfd_period_end(&name)?, issued, values))
        })
        .collect()
}

/// Fold a new pull into the kept grids: the same period's newer values win county by county,
/// and periods that ended more than a day ago drop out. A pull made while NWS is updating the
/// service never wipes good grids.
fn ndfd_merge(kept: &mut Vec<(bool, i64, String, CountyValues)>, new: Vec<(bool, i64, String, CountyValues)>, now: i64) {
    for (high, end, issued, values) in new {
        match kept.iter_mut().find(|g| g.0 == high && g.1 == end) {
            Some(g) => {
                g.2 = issued;
                g.3.extend(values);
            }
            None => kept.push((high, end, issued, values)),
        }
    }
    kept.retain(|g| g.1 > now - 24 * 3600);
    kept.sort_by_key(|g| (!g.0, g.1));
}

/// Pull the highs, lows and snow depth, at most once an hour (or when home moves). Only one
/// pull runs at a time.
async fn refresh_ndfd(home: crate::config::GeoView) {
    static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let now = chrono::Utc::now().timestamp();
    let key = [home.lon.to_bits(), home.lat.to_bits()];
    if ndfd_store().read().ok().is_some_and(|s| s.home == key && now - s.fetched < 3600) {
        return;
    }
    if BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let sites = aq_sites(home);
    if !sites.is_empty() {
        let (grids, snow) = futures_util::future::join(
            ndfd_samples(&sites),
            identify_layer(SNOW_URL, SNOW_DEPTH_LAYER, &sites, |v| (0.0..2000.0).contains(&v)),
        )
        .await;
        // Snow depth is one daily raster; keep the one with the most counties.
        let snow_depth = snow.into_iter().map(|(name, (_, v))| (name, v)).max_by_key(|(_, v)| v.len());
        if !grids.is_empty() || snow_depth.is_some() {
            if let Ok(mut s) = ndfd_store().write() {
                if s.home != key {
                    *s = NdfdStore { home: key, ..Default::default() };
                }
                ndfd_merge(&mut s.grids, grids, now);
                if snow_depth.is_some() {
                    s.snow_depth = snow_depth;
                }
                s.fetched = now;
            }
        }
    }
    BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// The grid for a catalog period: a high whose 12Z-00Z day is the local date, or tonight's low
/// (the period ending on tomorrow morning's 12Z). Days 4-7 fill when the service has offered
/// those rasters (its mosaic holds them, but no layer asks for them by day).
fn ndfd_pick(grids: &[(bool, i64, String, CountyValues)], period: &str, today: chrono::NaiveDate) -> Option<usize> {
    let ahead = |n: u64| today.checked_add_days(chrono::Days::new(n));
    let (high, date) = match period {
        "Today" => (true, today),
        "Tomorrow" => (true, ahead(1)?),
        "Day 3" => (true, ahead(2)?),
        "Day 4" => (true, ahead(3)?),
        "Day 5" => (true, ahead(4)?),
        "Day 6" => (true, ahead(5)?),
        "Day 7" => (true, ahead(6)?),
        "Tonight" => (false, ahead(1)?),
        _ => return None,
    };
    grids.iter().position(|(h, end, _, _)| {
        *h == high && {
            let end = chrono::DateTime::from_timestamp(*end, 0).map(|t| t.naive_utc());
            // A high's period ends at 00Z the next day (UTC date - 1 is the local day); a low's
            // ends at 12Z on the morning after the night.
            end.is_some_and(|e| if high { (e - chrono::Duration::hours(12)).date() == date } else { e.date() == date })
        }
    })
}

fn ndfd_map(s: Spec, c: &LiveCtx) -> Option<Input> {
    let store = ndfd_store().read().ok()?;
    if store.home != [c.settings.home.lon.to_bits(), c.settings.home.lat.to_bits()] || c.now.timestamp() - store.fetched > 4 * 3600 {
        return None;
    }
    let i = ndfd_pick(&store.grids, s.period, c.now.date_naive())?;
    let (high, end, issued, values) = store.grids[i].clone();
    drop(store);
    let legend: &[(&str, &str)] = &[("Below 10°F", "#7951DB"), ("10 to 19°F", "#466AE0"), ("20 to 31°F", "#58C3DC"), ("32 to 44°F", "#7BD6CB"), ("45 to 59°F", "#B8E0C1"), ("60 to 74°F", "#FFE066"), ("75 to 89°F", "#FF8C32"), ("90°F+", "#D92F59")];
    let edges = [10., 20., 32., 45., 60., 75., 90.];
    let what = if high { "Forecast high" } else { "Forecast low" };
    let day = if high { local(end - 12 * 3600).format("%A %b %-d").to_string() } else { format!("{} night", local(end - 24 * 3600).format("%A")) };
    let valid = cut(format!("{} • {day}", s.period), 88);
    let title = format!("NWS {} {}", what.to_lowercase(), if s.period == "Tonight" { "tonight".to_string() } else { s.period.to_lowercase() });
    let note = format!("Official NWS forecast grid (NDFD) • issued {}", if issued.is_empty() { "today".into() } else { issued.clone() });
    let mut sc = scene(s, c, &format!("{what} • °F"), legend, &title, &valid, &note);
    let all = crate::map::boundaries::counties_named()?;
    let counties = board::selected(&all, &sc.scope);
    let mut fill = std::collections::BTreeMap::new();
    let mut rows: Vec<(f32, String)> = Vec::new();
    for county in &counties {
        if let Some(v) = values.get(&county.fips) {
            fill.insert(county.fips.clone(), bin(*v, &edges));
            rows.push((*v, county.name.clone()));
        }
    }
    if counties.is_empty() || fill.len() * 10 < counties.len() * 8 {
        return None;
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (hi, lo) = (rows.first()?.0, rows.last()?.0);
    sc.panels[0].headline = cut(if (hi - lo).abs() < 1.0 { format!("{what}s near {hi:.0}°") } else { format!("{what}s {lo:.0}° to {hi:.0}°") }, 58);
    sc.panels[0].summary_title = if high { "Warmest and coolest" } else { "Mildest and coldest" }.into();
    // The four warmest, then the three coolest (each county once).
    let mut summary: Vec<(String, String)> = Vec::new();
    for (v, n) in rows.iter().take(4).chain(rows.iter().skip(4).rev().take(3).rev()) {
        let name = cut(n.clone(), 98);
        if !summary.iter().any(|x| x.0 == name) {
            summary.push((name, format!("{v:.0}°F")));
        }
    }
    sc.panels[0].summary = Some(summary);
    sc.panels[0].counties = Some(fill);
    let mut f = frame(&title, &valid, &note, "°F");
    f.scene = Some(sc);
    input(s, "National Weather Service forecast grids (NDFD, NWS map services)", valid, vec![f])
}

/// Snow on the ground now (NOHRSC analysis, metres in the service, shown in inches).
fn snow_depth_map(s: Spec, c: &LiveCtx) -> Option<Input> {
    let store = ndfd_store().read().ok()?;
    if store.home != [c.settings.home.lon.to_bits(), c.settings.home.lat.to_bits()] || c.now.timestamp() - store.fetched > 6 * 3600 {
        return None;
    }
    let (_, values) = store.snow_depth.clone()?;
    drop(store);
    let stops = crate::grid::SNOW_TOTAL_STOPS;
    // Counties with no snow are left unshaded (the snow scale starts at 0.1 in).
    let legend: Vec<(String, String)> = stops.iter().map(|(n, c)| (format!("{n} in"), format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]))).collect();
    let legend_ref: Vec<(&str, &str)> = legend.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let valid = "Latest daily analysis".to_string();
    let title = "Snow on the ground";
    let note = "NOAA NOHRSC snow depth analysis • county centres";
    let mut sc = scene(s, c, "Snow depth • inches", &legend_ref, title, &valid, note);
    let all = crate::map::boundaries::counties_named()?;
    let counties = board::selected(&all, &sc.scope);
    let mut fill = std::collections::BTreeMap::new();
    let mut rows: Vec<(f32, String)> = Vec::new();
    for county in &counties {
        if let Some(m) = values.get(&county.fips) {
            let inches = m * 39.37;
            if let Some(band) = stops.iter().rposition(|(min, _)| inches >= *min) {
                fill.insert(county.fips.clone(), band);
            }
            rows.push((inches, county.name.clone()));
        }
    }
    if counties.is_empty() || rows.len() * 10 < counties.len() * 8 {
        return None;
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let deepest = rows.first()?.0;
    sc.panels[0].headline = cut(if deepest < 0.1 { "No snow on the ground".to_string() } else { if deepest < 1.0 { format!("Deepest: under 1 in ({})", rows[0].1) } else { format!("Deepest: {deepest:.0} in ({})", rows[0].1) } }, 58);
    sc.panels[0].summary_title = "Deepest".into();
    sc.panels[0].summary = Some(if deepest < 0.1 {
        vec![("All counties".to_string(), "No snow".to_string())]
    } else {
        rows.iter().filter(|r| r.0 >= 0.1).take(7).map(|(v, n)| (cut(n.clone(), 98), if *v < 1.0 { "Under 1 in".to_string() } else { format!("{v:.0} in") })).collect()
    });
    sc.panels[0].counties = Some(fill);
    let mut f = frame(title, &valid, note, "in");
    f.scene = Some(sc);
    input(s, "NOAA National Operational Hydrologic Remote Sensing Center (NWS map services)", valid, vec![f])
}

#[cfg(test)]
mod ndfd_tests {
    use super::*;

    #[test]
    fn periods_pick_the_right_grid() {
        let t = |s: &str| ndfd_period_end(s).unwrap();
        let grids = vec![
            (true, t("maxt_conus_20261127T210000Z_20261128T000000Z"), String::new(), CountyValues::new()),
            (true, t("maxt_conus_20261127T210000Z_20261129T000000Z"), String::new(), CountyValues::new()),
            (true, t("maxt_conus_20261127T210000Z_20261130T000000Z"), String::new(), CountyValues::new()),
            (false, t("mint_conus_20261127T210000Z_20261128T120000Z"), String::new(), CountyValues::new()),
        ];
        let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 27).unwrap();
        assert_eq!(ndfd_pick(&grids, "Today", today), Some(0));
        assert_eq!(ndfd_pick(&grids, "Tomorrow", today), Some(1));
        assert_eq!(ndfd_pick(&grids, "Day 3", today), Some(2));
        assert_eq!(ndfd_pick(&grids, "Tonight", today), Some(3));
        assert_eq!(ndfd_pick(&grids, "Day 4", today), None);
        // Late evening, today's high grid is gone: Today is not filled.
        assert_eq!(ndfd_pick(&grids[1..], "Today", today), None);
    }

    #[test]
    fn merging_keeps_good_grids_and_drops_old_ones() {
        let v = |pairs: &[(&str, f32)]| pairs.iter().map(|(k, x)| (k.to_string(), *x)).collect::<CountyValues>();
        let mut kept = vec![(true, 95_000, "a".to_string(), v(&[("1", 50.), ("2", 51.)])), (true, 10, "old".to_string(), v(&[("1", 1.)]))];
        // A partial pull during an update: county 2 is newer, county 1 keeps its value.
        ndfd_merge(&mut kept, vec![(true, 95_000, "b".to_string(), v(&[("2", 53.)])), (false, 98_000, "b".to_string(), v(&[("1", 30.)]))], 100_000);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].3, v(&[("1", 50.), ("2", 53.)]));
        assert!(!kept[1].0);
    }

    #[test]
    #[ignore = "downloads NWS NDFD grids"]
    fn live_ndfd_fills_its_graphics() {
        let home = crate::config::GeoView { lat: 38.39, lon: -86.93, ..Settings::default().home };
        crate::net::runtime().block_on(refresh_ndfd(home));
        let st = ndfd_store().read().unwrap();
        eprintln!("ndfd grids {:?} snow depth {:?}", st.grids.iter().map(|g| (g.0, g.1, g.3.len())).collect::<Vec<_>>(), st.snow_depth.as_ref().map(|s| s.1.len()));
        assert!(!st.grids.is_empty());
        drop(st);
        let mut settings = Settings::default();
        settings.home = home;
        let c = LiveCtx { data: Default::default(), settings, gen: 1, fp: (0, 0, 0, 0, 0), now: chrono::Local::now() };
        let (mut ok, mut all) = (0, 0);
        for &s in SPECS.iter().filter(|s| family(**s) == Some(Fam::Ndfd)) {
            all += 1;
            if let Some(p) = produce(s, 0, &c) {
                assert!(checked(s, &serde_json::to_string(&p).unwrap()).is_some(), "{} {} rejected", s.id, s.title);
                ok += 1;
            } else {
                eprintln!("not filled: {} ({} {})", s.title, s.scope, s.period);
            }
        }
        eprintln!("NDFD filled {ok} of {all}");
        assert!(ok > 0);
    }

    /// Renders NDFD and snow depth samples to CWX_LIVE_PNG_DIR.
    #[test]
    #[ignore = "downloads NWS NDFD grids"]
    fn render_ndfd_samples() {
        let Some(dir) = std::env::var_os("CWX_LIVE_PNG_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        let c = super::live_tests::fixture();
        crate::net::runtime().block_on(refresh_ndfd(c.settings.home));
        if let Ok(st) = ndfd_store().read() {
            eprintln!("grids {:?} snow {:?} now {}", st.grids.iter().map(|g| (g.0, g.1, g.3.len())).collect::<Vec<_>>(), st.snow_depth.as_ref().map(|s| s.1.len()), c.now);
        }
        for pick in ["NWS forecast grids (NDFD) (Tomorrow)", "NWS forecast grids (NDFD) (Tonight)", "NWS forecast grids (NDFD) (Day 4)", "Snow depth map", "Days 4-8 severe outlook"] {
            let Some(&s) = SPECS.iter().find(|s| s.title.starts_with(pick) && s.scope == "Region" && s.format == Format::Wide && produce(**s, 0, &c).is_some()) else { eprintln!("no sample for {pick}"); continue };
            let doc = crate::gfx::templates::build_in(s.key, "modern").unwrap();
            let pm = crate::program::render_graphic_mode(&doc, &c.settings, &c.data, 3., doc.width / 2, doc.height / 2, None, crate::gfx::check::PreviewData::Live);
            pm.save_png(dir.join(format!("{}.png", s.id))).unwrap();
            eprintln!("rendered {} {}", s.id, pick);
        }
    }
}
