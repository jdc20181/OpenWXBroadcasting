// Live data for the catalog graphics (included into catalog_completion.rs).
//
// Each catalog entry is matched to a "family" by its title. A family fills the entry from the
// app's own feeds (NWS observations, forecasts and alerts, SPC and WPC outlooks, storm reports,
// METARs, rivers, outages, quakes, NOAA climate normals, the model grid, astronomy) or from
// reviewed reference text. Bindings only carry a short `live:<generation>:<page>` marker; the
// payload is built when a graphic is actually drawn and kept until the data changes, so binding
// all 6,000 entries stays cheap. Anything without a matching feed keeps "Data not available yet".

struct LiveCtx {
    data: crate::data::WxSnapshot,
    settings: Settings,
    gen: u64,
    fp: (i64, i64, u64, u64, usize),
    now: chrono::DateTime<chrono::Local>,
}

fn live_store() -> &'static std::sync::RwLock<Option<std::sync::Arc<LiveCtx>>> {
    static S: std::sync::OnceLock<std::sync::RwLock<Option<std::sync::Arc<LiveCtx>>>> = std::sync::OnceLock::new();
    S.get_or_init(|| std::sync::RwLock::new(None))
}
type LiveMemo = (u64, std::collections::HashMap<(&'static str, usize), Option<Input>>);
fn live_memo() -> &'static std::sync::Mutex<LiveMemo> {
    static M: std::sync::OnceLock<std::sync::Mutex<LiveMemo>> = std::sync::OnceLock::new();
    M.get_or_init(|| std::sync::Mutex::new((0, std::collections::HashMap::new())))
}

/// Keep a copy of the data for drawing (only when it changed). Returns the current context.
fn live_remember(data: &crate::data::WxSnapshot, settings: &Settings) -> std::sync::Arc<LiveCtx> {
    let now = chrono::Local::now();
    let fp = (
        data.updated_at.map(|t| t.timestamp()).unwrap_or(0),
        now.timestamp() / 60,
        settings.home.lat.to_bits(),
        settings.home.lon.to_bits(),
        settings.home_label.len(),
    );
    if let Some(c) = live_store().read().ok().and_then(|s| s.clone()) {
        // An empty snapshot (a preview or test without data) never replaces live data.
        if c.fp == fp || (data.updated_at.is_none() && c.data.updated_at.is_some() && c.fp.1 == fp.1) {
            return c;
        }
    }
    let gen = live_store().read().ok().and_then(|s| s.as_ref().map(|c| c.gen)).unwrap_or(0) + 1;
    let ctx = std::sync::Arc::new(LiveCtx { data: data.clone(), settings: settings.clone(), gen, fp, now });
    if let Ok(mut s) = live_store().write() {
        *s = Some(ctx.clone());
    }
    ctx
}

/// The payload behind a `live:` marker, built on first draw and kept for this data generation.
fn live_resolve(s: Spec, raw: &str) -> Option<Input> {
    let rest = raw.strip_prefix("live:")?;
    let page: usize = rest.split(':').nth(1).and_then(|p| p.parse().ok()).unwrap_or(0);
    let ctx = live_store().read().ok()?.clone()?;
    if let Ok(memo) = live_memo().lock() {
        if memo.0 == ctx.gen {
            if let Some(v) = memo.1.get(&(s.key, page)) {
                return v.clone();
            }
        }
    }
    let made = produce(s, page, &ctx).and_then(|p| checked(s, &serde_json::to_string(&p).ok()?));
    if let Ok(mut memo) = live_memo().lock() {
        if memo.0 != ctx.gen {
            memo.0 = ctx.gen;
            memo.1.clear();
        }
        memo.1.insert((s.key, page), made.clone());
    }
    made
}

fn base_title(title: &'static str) -> &'static str {
    if title.ends_with(')') {
        if let Some(i) = title.rfind(" (") {
            return &title[..i];
        }
    }
    title
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Fam {
    Text(usize),
    Current,
    ObsMap,
    AlertCard,
    AlertMap,
    Daily,
    DayTable,
    Hourly,
    HourLine,
    GridMap,
    Reports,
    ReportTable,
    Spc,
    Ero,
    Rivers,
    Outages,
    OutageLine,
    Quake,
    Climate,
    Astro,
    MoonCal,
    Tropical,
    SeasonNames,
    Closings,
    Centers,
    Drought,
    Fires,
    FireOutlook,
    Lightning,
    Meso,
    Cpc,
    DroughtOutlook,
    Imagery,
    ColdCriteria,
    AdvWarn,
    Mrms,
    SnowDay,
    WinterProb,
    Wssi,
    TornadoHistory,
    TornadoConfirmed,
    AirQuality,
    Ndfd,
    /// CWXB-248: several NOAA model grids compared (snow range, best / worst case).
    ModelSnow,
}

fn family(s: Spec) -> Option<Fam> {
    static FAMS: std::sync::OnceLock<std::collections::HashMap<&'static str, Option<Fam>>> = std::sync::OnceLock::new();
    *FAMS.get_or_init(|| SPECS.iter().map(|s| (s.key, family_of(*s))).collect()).get(s.key)?
}

fn family_of(s: Spec) -> Option<Fam> {
    use Kind as K;
    let t = base_title(s.title);
    if s.kind == K::Matrix {
        return None;
    }
    if s.kind == K::Cards {
        if let Some(i) = REFERENCE_TEXT.iter().position(|(title, _, _)| *title == t) {
            return Some(Fam::Text(i));
        }
    }
    let single = !matches!(s.kind, K::Timeline | K::Compare | K::MultiImagery | K::Imagery | K::Photo | K::Tornado | K::Calendar | K::Bars);
    let f = match (t, s.kind) {
        ("Current conditions" | "Current conditions (high contrast)" | "Current conditions (Spanish)" | "Observation dashboard" | "Heat index now" | "Wind chill now" | "Visibility now" | "Sky conditions now" | "Dew point and humidity" | "Pressure now", K::Cards) => Fam::Current,
        ("Around the area" | "Feels-like temperature map" | "Dew point comfort map" | "Wind now map" | "Gusts reported" | "Visibility now" | "METAR station plots" | "National temperatures" | "National weather now" | "Flight conditions map" | "Visibility map" | "Reduced visibility", K::Map) => Fam::ObsMap,
        (_, K::Cards) if alert_events(t).is_some() => Fam::AlertCard,
        ("Active alerts map" | "Tornado watch map" | "Severe thunderstorm watch map" | "Flood watch map" | "All active watches nationally" | "Watches and MDs together" | "Weather alert day" | "Burn ban counties", K::Map) => Fam::AlertMap,
        ("Cold weather advisory vs extreme cold warning", K::Map) => Fam::ColdCriteria,
        ("Advisory vs warning side-by-side maps", K::Compare) => Fam::AdvWarn,
        ("Radar-estimated rain", K::Imagery) => Fam::Mrms,
        ("Snow day predictor", K::Map) => Fam::SnowDay,
        ("Winter weather probabilities" | "Winter storm potential" | "Probability of 1 / 4 / 6 / 8 inches", K::Map) => Fam::WinterProb,
        ("Winter Storm Severity Index", K::Map) => Fam::Wssi,
        ("Strongest tornadoes on record" | "Tornadoes by county map" | "Year-to-date tornado tally map" | "Tornado alley vs Dixie alley" | "Tornado count vs average", K::Map) => Fam::TornadoHistory,
        ("Tornado anniversary card", K::Cards) => Fam::TornadoHistory,
        ("Tornado confirmed callout map", K::Tornado) => Fam::TornadoConfirmed,
        ("Air quality map" | "Smoke forecast", K::Map) => Fam::AirQuality,
        ("NWS forecast grids (NDFD)" | "Snow depth map", K::Map) => Fam::Ndfd,
        ("Air quality forecast" | "Air quality now", K::Map | K::Cards) => Fam::AirQuality,
        ("7-day forecast" | "3-day forecast" | "Morning / afternoon / evening", K::Daily) => Fam::Daily,
        ("7-day forecast" | "Tonight / tomorrow" | "Weekend planner" | "Workweek planner" | "Rain chances by day" | "Spanish 3-day" | "Temperature vs normal by day" | "Best day of the week" | "Day planner (one day)", K::Table) => Fam::DayTable,
        ("Hour by hour" | "Commute forecast" | "Bus stop forecast" | "Outdoor planner" | "Nowcast" | "Impacts by time of day", K::Table) => Fam::Hourly,
        ("Feels-like timeline" | "Cloud cover timeline" | "Pressure trend" | "Arctic outbreak timeline", K::Line) => Fam::HourLine,
        // CWXB-248: snow ranges and comparisons from every NOAA model grid on hand.
        ("Model snow comparison" | "Best / likely / worst case snow", K::Map) => Fam::ModelSnow,
        ("Snow range (low / likely / high)", K::Table) => Fam::ModelSnow,
        // CWXB-248: the snow-and-ice map has its own kind (ice hatching) but the same grid feed.
        ("Snow and ice combined map", K::SnowIceMap) => Fam::GridMap,
        ("Highs map" | "Highs and lows map (combined)" | "Futurecast temperatures" | "Peak gust forecast map" | "Wind flow map" | "Snow totals forecast map" | "Rain totals forecast" | "Ice accumulation map" | "Snow and ice combined map" | "Freezing line now" | "Rain / snow line now" | "Rain arrival times by town" | "Snow vs rain line map", K::Map) => Fam::GridMap,
        ("CPC temperature outlook" | "CPC precipitation outlook" | "Season outlook" | "Winter outlook", K::Map) => Fam::Cpc,
        ("Drought outlook", K::Map) => Fam::DroughtOutlook,
        ("Satellite now" | "GeoColor / true colour loop" | "Visible / IR / water vapour" | "Surface analysis" | "Surface forecast fronts" | "Tropical outlook", K::Imagery) => Fam::Imagery,
        ("Storm reports map" | "Peak wind gusts reported" | "Largest hail reported" | "Snow totals observed map" | "Rain totals observed" | "Flood reports and rainfall", K::Map) => Fam::Reports,
        ("Local storm reports list" | "Snow totals leaderboard" | "Rain gauge leaderboard", K::Table) => Fam::ReportTable,
        ("SPC categorical outlook map" | "Days 4-8 severe outlook" | "County risk map" | "Tornado probability map" | "Hail probability map" | "Wind probability map" | "Storms possible (map)" | "Storms possible today" | "Tornado / hail / wind chances", K::Map) => Fam::Spc,
        ("Flooding rain risk (ERO)", K::Map) => Fam::Ero,
        ("River levels", K::Map) => Fam::Rivers,
        ("Customers without power" | "Outages by county" | "Outages by utility" | "Restoration estimates" | "Restoration progress" | "Critical facilities affected", K::Map) => Fam::Outages,
        ("Outage trend", K::Line) => Fam::OutageLine,
        ("Earthquake card", K::Cards) => Fam::Quake,
        ("Record high" | "Record low" | "Normals compared" | "Normal high / low through the year" | "First 90 / last 90 / first freeze stats", K::Table) => Fam::Climate,
        ("Frost and freeze dates" | "Rain this month", K::Cards) => Fam::Climate,
        ("Sun and moon" | "Sunrise and sunset now" | "Daylight gained / lost" | "Golden hour" | "Night sky tonight" | "Full moon name" | "Daylight saving time" | "Solstice / equinox" | "Stargazing forecast", K::Cards) => Fam::Astro,
        ("Sunrise and sunset week", K::Table) => Fam::Astro,
        ("Moon phases this month", K::Calendar) => Fam::MoonCal,
        ("Storm stats card", K::Cards) => Fam::Tropical,
        ("Season names list", K::Table) => Fam::SeasonNames,
        ("Closings and delays" | "Business closings" | "Government closings", K::Table) => Fam::Closings,
        ("Event cancellations", K::Cards) => Fam::Closings,
        ("Emergency shelters" | "Warming / cooling centers", K::Cards) => Fam::Centers,
        ("Warming centers" | "Cooling centers", K::Map) => Fam::Centers,
        ("US Drought Monitor map", K::Map) => Fam::Drought,
        ("Active wildfires map", K::Map) => Fam::Fires,
        ("SPC fire weather outlook", K::Map) => Fam::FireOutlook,
        ("Lightning strikes map" | "Lightning count" | "Lightning now", K::Map) => Fam::Lightning,
        ("Mesoscale discussion map", K::Map) => Fam::Meso,
        _ => return None,
    };
    if !single && !matches!(f, Fam::MoonCal | Fam::Imagery | Fam::AdvWarn | Fam::Mrms | Fam::TornadoConfirmed) {
        return None;
    }
    // Periods a family can never fill stay "Data not available yet" with their original source line.
    let supported = match f {
        Fam::Reports | Fam::ReportTable => report_hours(s.period).is_some() || matches!(s.period, "Month to date" | "Year to date"),
        Fam::Spc => spc_day(s.period).is_some() || t == "Storms possible today" || (s.period == "Days 4-8" && t == "SPC categorical outlook map") || t == "Days 4-8 severe outlook",
        Fam::Ero => matches!(s.period, "Day 1" | "Today" | "Day 2" | "Tomorrow" | "Day 3" | "Day 4" | "Day 5"),
        Fam::FireOutlook => matches!(s.period, "Day 1" | "Today" | "Day 3" | "Days 4-8"),
        Fam::WinterProb => winter_day(s.period).is_some(),
        Fam::Wssi => winter_day(s.period).is_some(),
        Fam::TornadoConfirmed => s.period == "Now",
        // Complete years only: "This year" waits for the storm-report family.
        // Complete years from the SPC archive; "This year" (state) from this year's NWS reports.
        Fam::TornadoHistory => !(s.period == "This year" && s.scope == "National") && (s.scope != "n/a" || base_title(s.title) == "Tornado anniversary card") && (s.period != "Year compared" || base_title(s.title) == "Tornado count vs average"),
        Fam::Ndfd => s.scope != "National" && (if t == "Snow depth map" { s.period == "Now" } else { matches!(s.period, "Today" | "Tonight" | "Tomorrow" | "Day 3" | "Day 4" | "Day 5" | "Day 6" | "Day 7") }),
        Fam::AirQuality => s.scope != "National" && (if t == "Smoke forecast" { SMOKE_PERIODS.iter().any(|p| p.0 == s.period) } else { matches!(s.period, "Now" | "Today" | "Tomorrow") }),
        Fam::Imagery => imagery_media(s, Settings::default().home).is_some(),
        Fam::Cpc => matches!(t, "Season outlook" | "Winter outlook") || matches!(s.period, "6-10 day" | "8-14 day" | "Week 3-4" | "Next month" | "Next 3 months"),
        Fam::DroughtOutlook => matches!(s.period, "Next month" | "Next 3 months"),
        Fam::Daily => dayparts(s) || daily_count(s) <= 7,
        Fam::GridMap => period_window(s.period, chrono::Local::now()).is_some() && (s.palette == 0 || matches!(t, "Snow totals forecast map" | "Rain totals forecast" | "Snow and ice combined map")),
        Fam::Centers => s.kind == K::Cards,
        Fam::Mrms => MRMS_PERIODS.iter().any(|p| p.0 == s.period),
        _ => true,
    };
    supported.then_some(f)
}

/// Cheap check at bind time: does the feed behind a family have anything right now?
fn ready(f: Fam, c: &LiveCtx) -> bool {
    let d = &c.data;
    match f {
        Fam::Text(_) | Fam::Astro | Fam::MoonCal | Fam::SeasonNames => true,
        Fam::Current => d.overview.as_ref().is_some_and(|o| o.current.temperature_f.is_some()),
        Fam::ObsMap => !d.metars.is_empty(),
        Fam::AlertCard | Fam::AlertMap => d.updated_at.is_some(),
        Fam::Daily | Fam::DayTable => d.overview.as_ref().is_some_and(|o| !o.forecast.is_empty()),
        Fam::Hourly => !d.home_hourly.is_empty(),
        Fam::HourLine => !d.home_hourly.is_empty() || d.grid.is_some(),
        Fam::GridMap => d.grid.is_some(),
        Fam::ModelSnow => true,
        Fam::Reports | Fam::ReportTable => d.updated_at.is_some(),
        Fam::Spc => !d.spc.is_empty() || !d.spc_day48.is_empty(),
        Fam::Ero => d.updated_at.is_some(),
        Fam::Rivers => !d.rivers.is_empty(),
        Fam::Outages | Fam::OutageLine => d.outages.updated > 0,
        Fam::Quake => d.updated_at.is_some(),
        Fam::Climate => d.climate.normals.is_some() || d.climate.mtd_precip.is_some(),
        Fam::Tropical => d.updated_at.is_some(),
        Fam::Closings | Fam::Centers => true,
        Fam::Drought => !d.hazards.drought.is_empty(),
        Fam::Fires => d.updated_at.is_some(),
        Fam::FireOutlook => d.updated_at.is_some(),
        Fam::WinterProb => d.updated_at.is_some(),
        Fam::Wssi => d.wssi_valid.iter().any(|v| !v.is_empty()),
        Fam::TornadoConfirmed => d.updated_at.is_some(),
        Fam::TornadoHistory => super::tornado_history::records().is_some(),
        Fam::AirQuality => true,
        Fam::Ndfd => true,
        Fam::Lightning => d.updated_at.is_some(),
        Fam::Meso => d.updated_at.is_some(),
        Fam::Cpc => true,
        Fam::DroughtOutlook => !d.hazards.drought_month.is_empty() || !d.hazards.drought_season.is_empty(),
        Fam::Imagery => true,
        Fam::ColdCriteria => county_offices().read().is_ok_and(|m| !m.is_empty()),
        Fam::AdvWarn => d.updated_at.is_some(),
        Fam::Mrms => mrms_store().read().is_ok_and(|m| !m.is_empty()),
        Fam::SnowDay => d.grid.is_some(),
    }
}

fn fam_source(f: Fam) -> &'static str {
    match f {
        Fam::Text(i) => REFERENCE_TEXT[i].1,
        Fam::Current => "NWS observations",
        Fam::ObsMap => "Airport observations (NWS/FAA METAR)",
        Fam::AlertCard | Fam::AlertMap => "NWS alerts",
        Fam::Daily | Fam::DayTable => "NWS forecast",
        Fam::Hourly => "NWS hourly forecast",
        Fam::HourLine => "NWS hourly forecast / NOAA model grid",
        Fam::GridMap => "NOAA model grid",
        Fam::ModelSnow => "NOAA model grids (GFS, NBM, HRRR, GEM, ECMWF)",
        Fam::Reports | Fam::ReportTable => "NWS Local Storm Reports",
        Fam::Spc => "NOAA Storm Prediction Center",
        Fam::Ero => "NOAA Weather Prediction Center",
        Fam::Rivers => "NWS river forecasts (NWPS)",
        Fam::Outages | Fam::OutageLine => "Utility outage reports",
        Fam::Quake => "USGS earthquakes",
        Fam::Climate => "NOAA NCEI normals and ACIS records",
        Fam::Astro | Fam::MoonCal => "Astronomical calculation (NOAA solar equations)",
        Fam::Tropical | Fam::SeasonNames => "NOAA National Hurricane Center",
        Fam::Closings | Fam::Centers => "Station community board",
        Fam::Drought => "US Drought Monitor",
        Fam::Fires => "NIFC wildfire perimeters",
        Fam::FireOutlook => "NOAA Storm Prediction Center",
        Fam::WinterProb => "NOAA Weather Prediction Center",
        Fam::Wssi => "NOAA Weather Prediction Center (Winter Storm Severity Index)",
        Fam::TornadoConfirmed => "NWS tornado warnings (observed / confirmed tornado tag)",
        Fam::TornadoHistory => "NOAA Storm Prediction Center tornado archive (1950 to last complete year)",
        Fam::AirQuality => "NOAA air quality forecast guidance",
        Fam::Ndfd => "NWS map services (NDFD forecast grids, NOHRSC snow analysis)",
        Fam::Lightning => "Lightning detection feed",
        Fam::Meso => "NOAA Storm Prediction Center",
        Fam::Cpc | Fam::DroughtOutlook => "NOAA Climate Prediction Center",
        Fam::Imagery => "NOAA imagery (GOES, WPC, NHC)",
        Fam::ColdCriteria => "NWS office criteria",
        Fam::AdvWarn => "NWS alerts",
        Fam::Mrms => "NOAA MRMS (via IEM)",
        Fam::SnowDay => "Station estimate from NOAA model data",
    }
}

/// Bind the live markers and source lines for every entry a family can fill.
fn live_bind(b: &mut Bindings, data: &crate::data::WxSnapshot, settings: &Settings) {
    let c = live_remember(data, settings);
    let mut ready_cache: std::collections::HashMap<Fam, bool> = std::collections::HashMap::new();
    for s in SPECS {
        let Some(f) = family(*s) else { continue };
        let ok = *ready_cache.entry(f).or_insert_with(|| ready(f, &c));
        if !ok {
            continue;
        }
        let p = prefix(*s);
        if s.pages > 1 {
            for page in 0..s.pages.min(6) {
                b.set(&format!("{p}.payload_{page}"), &format!("live:{}:{page}", c.gen));
            }
        } else {
            b.set(&format!("{p}.payload"), &format!("live:{}:0", c.gen));
        }
        b.set(&format!("{p}.source"), &format!("Source: {}", fam_source(f)));
        b.set(&format!("{p}.note"), if matches!(f, Fam::Text(_)) { "Reference information" } else { "Updated with each data refresh" });
        b.set(&format!("{p}.crawl"), &format!("{} • Source: {}", s.title, fam_source(f)));
    }
}

// ---------- helpers ----------

fn frames_needed(s: Spec) -> usize {
    if matches!(s.kind, Kind::Timeline | Kind::MultiImagery) { 4 } else if s.kind == Kind::Compare { 2 } else { 1 }
}
fn input(s: Spec, source: impl Into<String>, issued: impl Into<String>, frames: Vec<Frame>) -> Option<Input> {
    if frames.len() != frames_needed(s) {
        return None;
    }
    let cut = |v: String, n: usize| v.chars().take(n).collect::<String>();
    Some(Input { id: s.id.into(), scope: s.scope.into(), period: s.period.into(), reviewed: true, source: cut(source.into(), 240), issued: cut(issued.into(), 100), frames })
}
fn cut(v: impl AsRef<str>, n: usize) -> String {
    let v = v.as_ref().trim();
    if v.chars().count() <= n {
        return v.to_string();
    }
    let mut out: String = v.chars().take(n.saturating_sub(1)).collect();
    out.push('…');
    out
}
fn d(label: &str, value: impl AsRef<str>) -> Datum {
    Datum { label: cut(label, 60), value: cut(value, 140) }
}
fn frame(heading: impl AsRef<str>, valid: impl AsRef<str>, note: impl AsRef<str>, unit: &str) -> Frame {
    Frame { heading: cut(heading, 160), valid: cut(valid, 100), note: cut(note, 400), unit: cut(unit, 80), ..Default::default() }
}
fn local(t: i64) -> chrono::DateTime<chrono::Local> {
    chrono::DateTime::from_timestamp(t, 0).unwrap_or_default().with_timezone(&chrono::Local)
}
fn when(t: chrono::DateTime<chrono::Local>) -> String {
    t.format("%a %b %-d, %-I:%M %p").to_string()
}
fn parse_time(v: &Option<String>) -> Option<chrono::DateTime<chrono::Local>> {
    v.as_deref().and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok()).map(|t| t.with_timezone(&chrono::Local))
}
fn f0(v: Option<f64>, unit: &str) -> String {
    v.filter(|v| v.is_finite()).map(|v| format!("{v:.0}{unit}")).unwrap_or_else(|| "Not reported".into())
}
fn area_name(c: &LiveCtx) -> String {
    if c.settings.home_label.trim().is_empty() { "Home".into() } else { c.settings.home_label.clone() }
}
fn bands_of(list: &[(&str, &str)]) -> Vec<board::Band> {
    list.iter().map(|(l, c)| board::Band { label: (*l).into(), color: (*c).into() }).collect()
}
fn bin(v: f32, edges: &[f32]) -> usize {
    edges.iter().filter(|e| v >= **e).count()
}
fn scene(s: Spec, c: &LiveCtx, legend_title: &str, legend: &[(&str, &str)], title: &str, valid: &str, detail: &str) -> Scene {
    let mut sc = board::empty(Layout::Single);
    sc.reviewed = true;
    sc.scope = default_scope(s, &c.settings);
    sc.palette = match s.palette { 1 => board::Palette::RainTotal, 2 => board::Palette::SnowTotal, _ => board::Palette::Category };
    sc.legend_title = cut(legend_title, 120);
    sc.legend = bands_of(legend);
    sc.panels[0].title = cut(title, 80);
    sc.panels[0].valid = cut(valid, 90);
    sc.panels[0].detail = cut(detail, 125);
    sc
}
/// (west, south, east, north) of the counties a scope covers.
fn scope_box(scope: &board::Scope) -> Option<[f64; 4]> {
    if let Some(b) = scope.bbox {
        return Some(b);
    }
    let all = crate::map::boundaries::counties_named()?;
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for c in board::selected(&all, scope) {
        for &(x, y) in c.rings.iter().flatten() {
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    (b[0] < b[2] && b[1] < b[3]).then_some(b)
}
fn in_box(b: [f64; 4], pad: f64, lon: f64, lat: f64) -> bool {
    lon >= b[0] - pad && lon <= b[2] + pad && lat >= b[1] - pad && lat <= b[3] + pad
}
fn towns(scope: &board::Scope, n: usize) -> Vec<crate::places::Place> {
    let Some(b) = scope_box(scope) else { return Vec::new() };
    let mut t = crate::places::in_box(b[1], b[3], b[0], b[2]);
    t.sort_by(|a, b| b.population.cmp(&a.population).then(a.name.cmp(&b.name)));
    // Keep towns apart so labels don't pile up.
    let min = ((b[2] - b[0]).max(b[3] - b[1]) / 14.).max(0.08);
    let mut out: Vec<crate::places::Place> = Vec::new();
    for p in t {
        if out.iter().all(|o| (o.lon - p.lon).abs() + (o.lat - p.lat).abs() > min) {
            out.push(p);
        }
        if out.len() >= n {
            break;
        }
    }
    out
}
fn simplify(ring: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let step = ring.len().div_ceil(4000).max(1);
    ring.iter().step_by(step).copied().filter(|&(x, y)| x.is_finite() && y.is_finite() && (-180.0..=180.).contains(&x) && (-85.0..=85.).contains(&y)).collect()
}
fn zones_from(rings: &[Vec<(f64, f64)>], category: usize, b: Option<[f64; 4]>, out: &mut Vec<board::Zone>) {
    for r in rings {
        if out.len() >= 500 {
            return;
        }
        let r = simplify(r);
        if r.len() < 3 {
            continue;
        }
        if let Some(b) = b {
            if !r.iter().any(|&(x, y)| in_box(b, 1.0, x, y)) {
                continue;
            }
        }
        out.push(board::Zone { category, ring: r, label: String::new(), label_at: None });
    }
}
fn cardinal(deg: f32) -> &'static str {
    const D: [&str; 16] = ["N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW", "NW", "NNW"];
    D[((deg.rem_euclid(360.) / 22.5).round() as usize) % 16]
}

// ---------- producers ----------

fn produce(s: Spec, page: usize, c: &LiveCtx) -> Option<Input> {
    let f = family(s)?;
    match f {
        Fam::Text(i) => text_card(s, i),
        Fam::Current => current(s, c),
        Fam::ObsMap => obs_map(s, c),
        Fam::AlertCard => alert_card(s, c),
        Fam::AlertMap => alert_map(s, c),
        Fam::Daily => daily(s, c),
        Fam::DayTable => day_table(s, c),
        Fam::Hourly => hourly(s, page, c),
        Fam::HourLine => hour_line(s, c),
        Fam::GridMap => grid_map(s, c),
        Fam::ModelSnow => model_snow(s, c),
        Fam::Reports => reports_map(s, c),
        Fam::ReportTable => reports_table(s, c),
        Fam::Spc => spc(s, c),
        Fam::Ero => ero(s, c),
        Fam::Rivers => rivers(s, c),
        Fam::Outages => outages(s, c),
        Fam::OutageLine => outage_line(s, c),
        Fam::Quake => quake(s, c),
        Fam::Climate => climate(s, c),
        Fam::Astro => astro(s, c),
        Fam::MoonCal => moon_calendar(s, c),
        Fam::Tropical => tropical(s, c),
        Fam::SeasonNames => season_names(s),
        Fam::Closings => closings(s, c),
        Fam::Centers => centers(s, c),
        Fam::Drought => drought(s, c),
        Fam::Fires => fires(s, c),
        Fam::FireOutlook => fire_outlook(s, c),
        Fam::WinterProb => winter_prob(s, c),
        Fam::Wssi => wssi(s, c),
        Fam::TornadoConfirmed => tornado_confirmed(s, c),
        Fam::TornadoHistory => tornado_history_map(s, c),
        Fam::AirQuality => air_quality(s, c),
        Fam::Ndfd => if base_title(s.title) == "Snow depth map" { snow_depth_map(s, c) } else { ndfd_map(s, c) },
        Fam::Lightning => lightning(s, c),
        Fam::Meso => meso(s, c),
        Fam::Cpc => cpc_outlook(s, c),
        Fam::DroughtOutlook => drought_outlook(s, c),
        Fam::Imagery => imagery(s, c),
        Fam::ColdCriteria => cold_criteria(s, c),
        Fam::AdvWarn => adv_warn(s, c),
        Fam::Mrms => mrms_rain(s, c),
        Fam::SnowDay => snow_day(s, c),
    }
}

fn cpc_outlook(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    let precip = t == "CPC precipitation outlook";
    let period = match (t, s.period) {
        ("Season outlook" | "Winter outlook", _) => "Next 3 months",
        (_, p) => p,
    };
    let (issued, valid, values) = super::cpc::live_values(&c.settings, precip, period)?;
    let legend: &[(&str, &str)] = if precip { &[("Below normal", "#B97532"), ("Near normal", "#A0A0A0"), ("Above normal", "#338B58"), ("Equal chances", "#FFFFFF")] } else { &[("Below normal", "#389FDC"), ("Near normal", "#A0A0A0"), ("Above normal", "#DA5731"), ("Equal chances", "#FFFFFF")] };
    let what = if precip { "precipitation" } else { "temperature" };
    let valid = cut(format!("{period} • {valid}"), 88);
    let mut sc = scene(s, c, "Favoured category (probability)", legend, &format!("CPC {period} {what} outlook"), &valid, "NOAA Climate Prediction Center • county-centre samples");
    let all = crate::map::boundaries::counties_named()?;
    let counties = board::selected(&all, &sc.scope);
    let mut fill = std::collections::BTreeMap::new();
    let mut rows = Vec::new();
    for county in &counties {
        if let Some((k, label)) = values.get(&county.fips) {
            fill.insert(county.fips.clone(), (*k).min(3));
            rows.push((county.name.clone(), label.clone()));
        }
    }
    if counties.is_empty() || fill.len() * 10 < counties.len() * 8 {
        return None;
    }
    rows.sort();
    rows.dedup_by(|a, b| a.1 == b.1);
    sc.panels[0].summary_title = "Favoured".into();
    sc.panels[0].summary = Some(rows.into_iter().take(7).map(|(a, b)| (cut(a, 98), cut(b, 38))).collect());
    sc.panels[0].counties = Some(fill);
    let mut f = frame(format!("CPC {what} outlook"), &valid, format!("Chance the period's {what} is above, near or below normal • Not an amount"), "%");
    f.scene = Some(sc);
    input(s, "NOAA Climate Prediction Center", format!("Issued {issued}"), vec![f])
}

fn drought_outlook(s: Spec, c: &LiveCtx) -> Option<Input> {
    let h = &c.data.hazards;
    let (shapes, target) = match s.period { "Next month" => (&h.drought_month, &h.drought_month_target), "Next 3 months" => (&h.drought_season, &h.drought_season_target), _ => return None };
    if shapes.is_empty() && target.is_empty() {
        return None;
    }
    let legend: &[(&str, &str)] = &[("Drought persists", "#9B6C3D"), ("Drought improves", "#D2B48C"), ("Drought removal likely", "#4BA04B"), ("Drought development likely", "#FFDE63")];
    let b = scope_box(&default_scope(s, &c.settings));
    let mut zones = Vec::new();
    for sh in shapes {
        let cat = (sh.value.round() as i64).clamp(1, 4) as usize - 1;
        zones_from(&sh.rings, cat, b, &mut zones);
    }
    let valid = cut(format!("{} • {}", s.period, if target.is_empty() { "current outlook" } else { target }), 88);
    let mut sc = scene(s, c, "Drought outlook", legend, "CPC drought outlook", &valid, if zones.is_empty() { "No drought change expected in this area" } else { "NOAA Climate Prediction Center" });
    sc.panels[0].zones = Some(zones);
    let mut f = frame("Drought outlook", &valid, "Where drought is expected to persist, improve, end or develop", "");
    f.scene = Some(sc);
    input(s, "NOAA Climate Prediction Center", if h.drought_outlook_issued.is_empty() { format!("Checked {}", when(c.now)) } else { format!("Issued {}", h.drought_outlook_issued) }, vec![f])
}

fn text_card(s: Spec, i: usize) -> Option<Input> {
    let (title, source, lines) = REFERENCE_TEXT[i];
    let mut f = frame(title, "Reference", "General guidance • Follow local officials and the NWS during an event", "");
    f.bullets = lines.iter().take(4).map(|l| cut(l, 350)).collect();
    input(s, source, "Reference • reviewed 2026", vec![f])
}

fn current(s: Spec, c: &LiveCtx) -> Option<Input> {
    let o = c.data.overview.as_ref()?;
    let cur = &o.current;
    cur.temperature_f?;
    let t = base_title(s.title);
    let station = cur.station_label.clone().or(cur.station_identifier.clone()).unwrap_or_else(|| area_name(c));
    let obs = parse_time(&cur.timestamp).map(when).unwrap_or_else(|| "Latest report".into());
    let wind = match (cur.wind_speed_mph, &cur.wind_direction_cardinal) {
        (Some(v), _) if v < 1. => "Calm".to_string(),
        (Some(v), Some(dir)) => format!("{dir} {v:.0} mph{}", cur.wind_gust_mph.map(|g| format!(" • Gust {g:.0}")).unwrap_or_default()),
        (Some(v), None) => format!("{v:.0} mph"),
        _ => "Not reported".into(),
    };
    let sky = cur.text_description.clone().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| "Not reported".into());
    let es = t.ends_with("(Spanish)");
    let values: Vec<Datum> = match t {
        "Heat index now" => vec![d("Temperature", f0(cur.temperature_f, "°F")), d("Heat index", cur.heat_index_f.map(|v| format!("{v:.0}°F")).unwrap_or_else(|| "Not in effect (below 80°F)".into())), d("Humidity", f0(cur.relative_humidity, "%")), d("Dew point", f0(cur.dewpoint_f, "°F"))],
        "Wind chill now" => vec![d("Temperature", f0(cur.temperature_f, "°F")), d("Wind chill", cur.wind_chill_f.map(|v| format!("{v:.0}°F")).unwrap_or_else(|| "Not in effect".into())), d("Wind", &wind)],
        "Visibility now" => vec![d("Visibility", cur.visibility_miles.map(|v| format!("{v:.1} mi")).unwrap_or_else(|| "Not reported".into())), d("Sky", &sky), d("Humidity", f0(cur.relative_humidity, "%"))],
        "Sky conditions now" => vec![d("Sky", &sky), d("Temperature", f0(cur.temperature_f, "°F")), d("Visibility", cur.visibility_miles.map(|v| format!("{v:.1} mi")).unwrap_or_else(|| "Not reported".into()))],
        "Dew point and humidity" => vec![d("Dew point", f0(cur.dewpoint_f, "°F")), d("Humidity", f0(cur.relative_humidity, "%")), d("Comfort", match cur.dewpoint_f { Some(v) if v >= 70. => "Oppressive", Some(v) if v >= 65. => "Humid", Some(v) if v >= 60. => "Sticky", Some(v) if v >= 50. => "Comfortable", Some(_) => "Dry", None => "Not reported" })],
        "Pressure now" => vec![d("Pressure", cur.barometric_pressure_in_hg.map(|v| format!("{v:.2} inHg")).unwrap_or_else(|| "Not reported".into())), d("Sky", &sky), d("Wind", &wind)],
        "Observation dashboard" => vec![d("Temperature", f0(cur.temperature_f, "°F")), d("Wind", &wind), d("Pressure", cur.barometric_pressure_in_hg.map(|v| format!("{v:.2} inHg")).unwrap_or_else(|| "Not reported".into())), d("Humidity", f0(cur.relative_humidity, "%")), d("Visibility", cur.visibility_miles.map(|v| format!("{v:.1} mi")).unwrap_or_else(|| "Not reported".into())), d("Dew point", f0(cur.dewpoint_f, "°F"))],
        _ if es => vec![d("Condiciones", &sky), d("Temperatura", f0(cur.temperature_f, "°F")), d("Sensación térmica", f0(cur.feels_like_f().or(cur.temperature_f), "°F")), d("Humedad", f0(cur.relative_humidity, "%")), d("Punto de rocío", f0(cur.dewpoint_f, "°F")), d("Viento", &wind)],
        _ => vec![d("Conditions", &sky), d("Temperature", f0(cur.temperature_f, "°F")), d("Feels like", f0(cur.feels_like_f().or(cur.temperature_f), "°F")), d("Humidity", f0(cur.relative_humidity, "%")), d("Dew point", f0(cur.dewpoint_f, "°F")), d("Wind", &wind)],
    };
    let mut f = frame(format!("{station} observation"), &obs, "Conditions at the reporting station • Conditions vary across the area", "°F • % • mph");
    f.values = values;
    input(s, format!("NWS observation • {station}"), obs, vec![f])
}

fn parse_vis(v: &str) -> Option<f32> {
    let v = v.trim().trim_end_matches('+').trim_end_matches("SM");
    if let Some((a, b)) = v.split_once('/') {
        let (whole, num) = a.split_once(' ').map(|(w, n)| (w.parse::<f32>().ok(), n)).unwrap_or((Some(0.), a));
        return Some(whole? + num.parse::<f32>().ok()? / b.parse::<f32>().ok()?);
    }
    v.parse().ok()
}

fn obs_map(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    let scope = default_scope(s, &c.settings);
    let b = scope_box(&scope)?;
    let now = c.now.timestamp();
    let metars: Vec<_> = c.data.metars.iter().filter(|m| in_box(b, 0.15, m.lon, m.lat) && now - m.obs_time < 3 * 3600).collect();
    let temp_legend: &[(&str, &str)] = &[("Below 0°F", "#7951DB"), ("0 to 19°F", "#466AE0"), ("20 to 31°F", "#58C3DC"), ("32 to 49°F", "#7BD6CB"), ("50 to 69°F", "#B8E0C1"), ("70 to 84°F", "#FFE066"), ("85 to 94°F", "#FF8C32"), ("95°F+", "#D92F59")];
    let temp_edges = [0., 20., 32., 50., 70., 85., 95.];
    let wind_legend: &[(&str, &str)] = &[("Calm to 4 mph", "#B8E0C1"), ("5 to 14 mph", "#7BD6CB"), ("15 to 24 mph", "#FFE066"), ("25 to 34 mph", "#FFBA42"), ("35 to 49 mph", "#F65336"), ("50 mph+", "#BD258C")];
    let wind_edges = [5., 15., 25., 35., 50.];
    let kt = |v: f32| v * 1.150_78;
    let (legend, title, unit): (&[(&str, &str)], &str, &str) = match t {
        "Dew point comfort map" => (&[("Dry (below 50°F)", "#B8E0C1"), ("Comfortable 50s", "#7BD6CB"), ("Sticky 60 to 64°F", "#FFE066"), ("Humid 65 to 69°F", "#FFBA42"), ("Oppressive 70°F+", "#F65336")], "Dew point", "°F"),
        "Wind now map" | "Gusts reported" => (wind_legend, if t == "Gusts reported" { "Wind gusts" } else { "Wind" }, "mph"),
        "Visibility now" | "Visibility map" | "Reduced visibility" => (&[("Under 1/4 mile", "#BD258C"), ("1/4 to 1 mile", "#F65336"), ("1 to 3 miles", "#FFBA42"), ("3 to 5 miles", "#FFE066"), ("5 miles+", "#B8E0C1")], "Visibility", "miles"),
        "Flight conditions map" => (&[("VFR", "#00CC66"), ("MVFR", "#3399FF"), ("IFR", "#FF3333"), ("LIFR", "#FF33FF")], "Flight category", "Ceiling / visibility"),
        "Feels-like temperature map" => (temp_legend, "Feels-like temperature", "°F"),
        _ => (temp_legend, "Temperature", "°F"),
    };
    let mut points = Vec::new();
    let mut summary: Vec<(f32, String, String)> = Vec::new();
    for m in &metars {
        let (value, label, cat) = match t {
            "Dew point comfort map" => {
                let v = m.dew_f?;
                (v, format!("{v:.0}°F"), bin(v, &[50., 60., 65., 70.]))
            }
            "Wind now map" => {
                let v = kt(m.wind_kt.unwrap_or(0.));
                (v, if v < 1. { "Calm".into() } else { format!("{} {v:.0}", m.wind_dir.map(cardinal).unwrap_or("VRB")) }, bin(v, &wind_edges))
            }
            "Gusts reported" => {
                let v = kt(m.gust_kt.unwrap_or(0.));
                if v <= 0. {
                    continue;
                }
                (v, format!("{v:.0} mph"), bin(v, &wind_edges))
            }
            "Visibility now" | "Visibility map" | "Reduced visibility" => {
                let v = parse_vis(&m.visibility)?;
                (v, format!("{} mi", m.visibility.trim()), 4 - bin(v, &[0.25, 1., 3., 5.]))
            }
            "Flight conditions map" => {
                let cat = ["VFR", "MVFR", "IFR", "LIFR"].iter().position(|v| m.flight_category.eq_ignore_ascii_case(v))?;
                (cat as f32, m.flight_category.clone(), cat)
            }
            "Feels-like temperature map" => {
                let tf = m.temp_f?;
                let w = kt(m.wind_kt.unwrap_or(0.));
                let rh = m.dew_f.map(|td| relative_humidity_f(tf, td));
                let v = feels_like(tf, w, rh);
                (v, format!("{v:.0}°F"), bin(v, &temp_edges))
            }
            _ => {
                let v = m.temp_f?;
                (v, format!("{v:.0}°F"), bin(v, &temp_edges))
            }
        };
        points.push(board::ReportPoint { id: m.id.clone(), lon: m.lon, lat: m.lat, label: cut(format!("{} {label}", m.id), 88), category: cat.min(legend.len() - 1), value: None });
        summary.push((value, m.id.clone(), label));
    }
    if points.is_empty() {
        return None;
    }
    let newest = metars.iter().map(|m| m.obs_time).max().unwrap_or(now);
    let valid = format!("Observed {}", when(local(newest)));
    let mut sc = scene(s, c, &format!("{title} • {unit}"), legend, title, &valid, "Airport weather stations (METAR) • latest report within 3 hours");
    let high_first = !matches!(t, "Visibility now" | "Visibility map" | "Reduced visibility" | "Flight conditions map");
    summary.sort_by(|a, b| if high_first { b.0.total_cmp(&a.0) } else { a.0.total_cmp(&b.0) });
    sc.panels[0].summary_title = "Stations".into();
    sc.panels[0].summary = Some(summary.iter().take(7).map(|(_, id, l)| (id.clone(), cut(l, 38))).collect());
    points.truncate(if s.scope == "National" { 400 } else { 120 });
    sc.panels[0].points = Some(points);
    let mut f = frame(format!("{title} at reporting stations"), &valid, "Airport stations only • Values between stations are not shown", unit);
    f.scene = Some(sc);
    input(s, "NWS/FAA airport observations (METAR)", valid, vec![f])
}

/// Relative humidity (%) from temperature and dew point (°F), Magnus formula.
fn relative_humidity_f(t: f32, td: f32) -> f32 {
    let c = |f: f32| (f - 32.) * 5. / 9.;
    let (t, td) = (c(t), c(td));
    let e = |x: f32| (17.625 * x / (243.04 + x)).exp();
    (100. * e(td) / e(t)).clamp(0., 100.)
}
/// NWS feels-like: wind chill at 50°F or colder with wind over 3 mph, heat index at 80°F or
/// warmer (needs humidity), otherwise the air temperature.
fn feels_like(t: f32, wind_mph: f32, rh: Option<f32>) -> f32 {
    if t <= 50. && wind_mph > 3. {
        let v = wind_mph.powf(0.16);
        return 35.74 + 0.6215 * t - 35.75 * v + 0.4275 * t * v;
    }
    if t >= 80. {
        if let Some(rh) = rh {
            let hi = -42.379 + 2.049_015_2 * t + 10.143_331 * rh - 0.224_755_4 * t * rh - 0.006_837_83 * t * t - 0.054_817_17 * rh * rh + 0.001_228_74 * t * t * rh + 0.000_852_82 * t * rh * rh - 0.000_001_99 * t * t * rh * rh;
            return hi.max(t);
        }
    }
    t
}

/// NWS event names behind an alert card title.
fn alert_events(t: &str) -> Option<(&'static [&'static str], Option<&'static str>)> {
    Some(match t {
        "Tornado warning card" => (&["Tornado Warning"], None),
        "Tornado emergency card" => (&["Tornado Warning"], Some("TORNADO EMERGENCY")),
        "PDS tornado warning card" => (&["Tornado Warning"], Some("PARTICULARLY DANGEROUS SITUATION")),
        "Severe thunderstorm warning card" => (&["Severe Thunderstorm Warning"], None),
        "Destructive severe thunderstorm card" => (&["Severe Thunderstorm Warning"], Some("DESTRUCTIVE")),
        "Special weather statement card" => (&["Special Weather Statement"], None),
        "Flash flood warning card" => (&["Flash Flood Warning"], None),
        "Flash flood emergency card" => (&["Flash Flood Warning"], Some("FLASH FLOOD EMERGENCY")),
        "Winter storm warning card" => (&["Winter Storm Warning"], None),
        "Winter weather advisory card" => (&["Winter Weather Advisory"], None),
        "Ice storm warning card" => (&["Ice Storm Warning"], None),
        "Blizzard warning card" => (&["Blizzard Warning"], None),
        "Frost and freeze warning card" => (&["Freeze Warning", "Frost Advisory", "Freeze Watch"], None),
        "Heat advisory / extreme heat warning card" => (&["Extreme Heat Warning", "Excessive Heat Warning", "Heat Advisory", "Extreme Heat Watch"], None),
        "Red flag warning card" => (&["Red Flag Warning", "Fire Weather Watch"], None),
        "Dense fog advisory card" => (&["Dense Fog Advisory", "Freezing Fog Advisory"], None),
        "Wind advisory / high wind warning card" => (&["High Wind Warning", "Wind Advisory", "High Wind Watch"], None),
        "Tornado watch card" => (&["Tornado Watch"], None),
        "Weather alert day" => (&["Tornado Warning", "Severe Thunderstorm Warning", "Flash Flood Warning", "Winter Storm Warning", "Ice Storm Warning", "Blizzard Warning", "Tornado Watch", "Severe Thunderstorm Watch"], None),
        _ => return None,
    })
}

fn alerts_for<'a>(s: Spec, c: &'a LiveCtx) -> Vec<&'a crate::data::Alert> {
    let d = &c.data;
    let scope = default_scope(s, &c.settings);
    let state = scope.states.first().cloned().unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    let unique = |a: &&crate::data::Alert| seen.insert(if a.id.is_empty() { format!("{}|{}", a.event, a.area_desc) } else { a.id.clone() });
    match s.scope {
        "State" => d.map_alerts.iter().chain(d.local_alerts.iter()).filter(|a| a.fips.iter().any(|f| f.starts_with(&state))).filter(unique).collect(),
        "National" | "Multi-state" | "Region" => {
            let b = scope_box(&scope);
            let all = crate::map::boundaries::counties_named();
            let fips: std::collections::HashSet<String> = all.as_ref().map(|all| board::selected(all, &scope).iter().map(|c| c.fips.clone()).collect()).unwrap_or_default();
            d.map_alerts
                .iter()
                .chain(d.local_alerts.iter())
                .filter(|a| s.scope == "National" || a.fips.iter().any(|f| fips.contains(f)) || b.is_some_and(|b| a.polygons.iter().flatten().any(|&(x, y)| in_box(b, 0.0, x, y))))
                .filter(unique)
                .collect()
        }
        _ => d.local_alerts.iter().filter(unique).collect(),
    }
}

fn alert_card(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    let (events, phrase) = alert_events(t)?;
    let mut found: Vec<&crate::data::Alert> = alerts_for(s, c)
        .into_iter()
        .filter(|a| !a.message_type.eq_ignore_ascii_case("Cancel"))
        .filter(|a| events.iter().any(|e| a.event.eq_ignore_ascii_case(e)))
        .filter(|a| phrase.is_none_or(|p| a.description.to_ascii_uppercase().contains(p) || a.headline.to_ascii_uppercase().contains(p)))
        .collect();
    found.sort_by_key(|a| events.iter().position(|e| a.event.eq_ignore_ascii_case(e)).unwrap_or(9));
    let checked_at = when(c.now);
    let label = events[0];
    let mut f;
    if let Some(a) = found.first() {
        let until = parse_time(&a.expires).map(when).unwrap_or_else(|| "Until further notice".into());
        let issued = parse_time(&a.sent).map(when).unwrap_or_else(|| checked_at.clone());
        f = frame(&a.event, format!("Until {until}"), cut(&a.area_desc, 390), "");
        f.values = vec![d("Alert", &a.event), d("Areas", &a.area_desc), d("Until", &until), d("Issued", &issued), d("Severity", if a.severity.is_empty() { "Not given" } else { &a.severity }), d("From", &a.sender)];
        if found.len() > 1 {
            f.values.truncate(5);
            f.values.push(d("Also in effect", format!("{} more", found.len() - 1)));
        }
        let first_sentence = |v: &str| cut(v.split_inclusive(". ").next().unwrap_or(v).replace('\n', " "), 340);
        if !a.headline.trim().is_empty() {
            f.bullets.push(cut(&a.headline, 340));
        }
        if !a.instruction.trim().is_empty() {
            f.bullets.push(first_sentence(&a.instruction));
        }
        if let Some(m) = &a.motion_text {
            f.bullets.push(cut(m, 340));
        }
        f.bullets.truncate(3);
        input(s, format!("NWS • {}", cut(&a.sender, 200)), issued, vec![f])
    } else {
        let area = match s.scope { "State" => format!("{} (statewide)", crate::winter::state_code(&default_scope(s, &c.settings).states.first().cloned().unwrap_or_default())), "National" => "the nation".into(), _ => area_name(c) };
        f = frame(format!("No {label} in effect"), format!("Checked {checked_at}"), "No active alert of this type • Checked against current NWS alerts", "");
        f.values = vec![d("Status", "None in effect"), d("Alert type", events.join(" / ")), d("Area", &area), d("Checked", &checked_at)];
        f.bullets = vec![cut(format!("There is no {} in effect for {area} right now.", label.to_lowercase()), 340)];
        input(s, "NWS alerts", checked_at, vec![f])
    }
}

fn alert_map(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    let wanted: &[&str] = match t {
        "Tornado watch map" => &["Tornado Watch"],
        "Severe thunderstorm watch map" => &["Severe Thunderstorm Watch"],
        "Flood watch map" => &["Flood Watch", "Flash Flood Watch"],
        "All active watches nationally" => &["Tornado Watch", "Severe Thunderstorm Watch", "Flood Watch", "Flash Flood Watch", "Winter Storm Watch", "High Wind Watch", "Fire Weather Watch", "Extreme Cold Watch"],
        "Watches and MDs together" => &["Tornado Watch", "Severe Thunderstorm Watch"],
        "Cold weather advisory vs extreme cold warning" => &["Cold Weather Advisory", "Extreme Cold Warning", "Extreme Cold Watch", "Wind Chill Advisory", "Wind Chill Warning"],
        "Burn ban counties" => &["Red Flag Warning", "Fire Weather Watch"],
        _ => &[],
    };
    let alerts: Vec<_> = alerts_for(s, c).into_iter().filter(|a| !a.message_type.eq_ignore_ascii_case("Cancel")).filter(|a| wanted.is_empty() || wanted.iter().any(|w| a.event.eq_ignore_ascii_case(w))).collect();
    // Legend: one band per event, most severe (NWS order) first, at most 8.
    let mut events: Vec<(String, &'static str)> = Vec::new();
    for a in &alerts {
        if !events.iter().any(|(e, _)| e == &a.event) {
            events.push((a.event.clone(), a.color()));
        }
    }
    if let Some(order) = (!wanted.is_empty()).then_some(wanted) {
        events.sort_by_key(|(e, _)| order.iter().position(|w| e.eq_ignore_ascii_case(w)).unwrap_or(99));
    }
    events.truncate(8);
    let legend_owned: Vec<(String, String)> = if events.is_empty() {
        vec![(if wanted.is_empty() { "No active alerts".to_string() } else { format!("No {}", wanted[0].to_lowercase()) }, "#3C5A78".to_string())]
    } else {
        events.iter().map(|(e, col)| (e.clone(), col.to_string())).collect()
    };
    let legend: Vec<(&str, &str)> = legend_owned.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let valid = format!("Active as of {}", when(c.now));
    let mut sc = scene(s, c, "Active NWS alerts • colours follow the NWS hazard map", &legend, t, &valid, if events.is_empty() { "No matching alerts are in effect for this area" } else { "Counties under each alert • Storm-based warnings drawn as issued" });
    let mut counties = std::collections::BTreeMap::new();
    let mut zones = Vec::new();
    let b = scope_box(&sc.scope);
    for a in &alerts {
        let Some(cat) = events.iter().position(|(e, _)| e == &a.event) else { continue };
        if !a.fips.is_empty() && (a.county_based || a.polygons.is_empty()) {
            for f in &a.fips {
                let e = counties.entry(f.clone()).or_insert(cat);
                *e = (*e).min(cat);
            }
        } else {
            zones_from(&a.polygons, cat, b, &mut zones);
        }
    }
    if t == "Watches and MDs together" {
        // Mesoscale discussions as outlines need a legend band of their own.
        let _ = &c.data.mesoscale;
    }
    sc.panels[0].counties = Some(counties);
    if !zones.is_empty() {
        sc.panels[0].zones = Some(zones);
    }
    sc.panels[0].summary_title = "In effect".into();
    sc.panels[0].summary = Some(events.iter().take(7).map(|(e, _)| (e.clone(), format!("{}", alerts.iter().filter(|a| &a.event == e).count()))).collect());
    let mut f = frame(t, &valid, "Alert areas from the NWS • Check weather.gov for the full text", "");
    f.scene = Some(sc);
    input(s, "NWS alerts (api.weather.gov)", valid, vec![f])
}

fn wind_text(p: &crate::data::Period) -> String {
    match (&p.wind_direction, &p.wind_speed) {
        (Some(d), Some(v)) => format!("{d} {v}"),
        (None, Some(v)) => v.clone(),
        _ => "Not given".into(),
    }
}
fn day_rows(c: &LiveCtx) -> Vec<(String, String, Option<f64>, Option<f64>, Option<f64>, String, String)> {
    // (day, conditions, high, low, rain chance, wind, detailed)
    let Some(o) = c.data.overview.as_ref() else { return Vec::new() };
    let p = &o.forecast;
    let mut out = Vec::new();
    let mut i = 0;
    while i < p.len() {
        let a = &p[i];
        let date = parse_time(&a.start_time).map(|t| t.format("%a %b %-d").to_string()).unwrap_or_else(|| a.name.clone());
        if a.is_daytime {
            let n = p.get(i + 1).filter(|n| !n.is_daytime);
            let pop = match (a.precipitation_probability, n.and_then(|n| n.precipitation_probability)) { (Some(x), Some(y)) => Some(x.max(y)), (x, y) => x.or(y) };
            out.push((date, a.short_forecast.clone(), a.temperature, n.and_then(|n| n.temperature), pop, wind_text(a), a.detailed_forecast.clone()));
            i += if n.is_some() { 2 } else { 1 };
        } else {
            out.push((format!("{} night", date), a.short_forecast.clone(), None, a.temperature, a.precipitation_probability, wind_text(a), a.detailed_forecast.clone()));
            i += 1;
        }
    }
    out
}
fn deg(v: Option<f64>) -> String {
    v.map(|v| format!("{v:.0}°F")).unwrap_or_else(|| "—".into())
}
fn pct(v: Option<f64>) -> String {
    format!("{:.0}%", v.unwrap_or(0.))
}

fn daily(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    if dayparts(s) {
        return dayparts_frame(s, c);
    }
    let rows = day_rows(c);
    let n = daily_count(s);
    if rows.len() < n {
        return None;
    }
    let mut f = frame(format!("{} forecast", area_name(c)), "", "High / low °F • Rain chance is the highest of the day and night", "°F • % • mph");
    f.columns = ["Date", "Conditions", "High", "Low", "Rain chance", "Wind"].map(str::to_string).to_vec();
    f.rows = rows.iter().take(n).map(|r| vec![r.0.clone(), cut(&r.1, 60), deg(r.2), deg(r.3), pct(r.4), cut(&r.5, 40)]).collect();
    f.valid = format!("{} to {}", rows[0].0, rows[n - 1].0);
    let _ = t;
    input(s, "NWS forecast (api.weather.gov)", format!("Updated {}", when(c.now)), vec![f])
}

fn dayparts_frame(s: Spec, c: &LiveCtx) -> Option<Input> {
    let h = &c.data.home_hourly;
    let day = match s.period { "Tomorrow" => 1, "Day 3" => 2, _ => 0 };
    let date = c.now.date_naive() + chrono::Duration::days(day);
    let parts = [("Morning", 6, 12), ("Afternoon", 12, 18), ("Evening", 18, 24)];
    let mut rows = Vec::new();
    for (name, a, b) in parts {
        let hours: Vec<_> = h.iter().filter(|x| { let t = local(x.t); t.date_naive() == date && (a..b).contains(&(t.format("%H").to_string().parse::<i32>().unwrap_or(-1))) }).collect();
        if hours.is_empty() {
            return None;
        }
        let mid = hours[hours.len() / 2];
        let temp = hours.iter().map(|x| x.temp).sum::<f32>() / hours.len() as f32;
        let wind = hours.iter().map(|x| x.wind_mph).fold(0., f32::max);
        let pop = hours.iter().map(|x| x.pop).fold(0., f32::max);
        rows.push(vec![name.to_string(), cut(&mid.short, 60), format!("{temp:.0}°F"), format!("{:.0}°F", feels_like(temp, wind, None)), format!("{pop:.0}%"), format!("Up to {wind:.0} mph")]);
    }
    let mut f = frame(format!("{} • {}", area_name(c), date.format("%a %b %-d")), date.format("%A, %B %-d").to_string(), "Average temperature for each part of the day • Highest rain chance and wind", "°F • % • mph");
    f.columns = ["Day part", "Conditions", "Temperature", "Feels like", "Rain chance", "Wind"].map(str::to_string).to_vec();
    f.rows = rows;
    input(s, "NWS hourly forecast (api.weather.gov)", format!("Updated {}", when(c.now)), vec![f])
}

fn day_table(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    let rows = day_rows(c);
    if rows.is_empty() {
        return None;
    }
    let mut f = frame(format!("{} • {}", area_name(c), t), "", "NWS point forecast for the home location", "°F • %");
    let take = |n: usize| rows.iter().take(n).collect::<Vec<_>>();
    let std_cols = ["Day", "Conditions", "High", "Low", "Rain chance", "Wind"].map(str::to_string).to_vec();
    let std_row = |r: &&(String, String, Option<f64>, Option<f64>, Option<f64>, String, String)| vec![r.0.clone(), cut(&r.1, 60), deg(r.2), deg(r.3), pct(r.4), cut(&r.5, 40)];
    match t {
        "Tonight / tomorrow" => {
            let p = &c.data.overview.as_ref()?.forecast;
            f.columns = ["Period", "Conditions", "Temperature", "Rain chance", "Wind"].map(str::to_string).to_vec();
            f.rows = p.iter().take(3).map(|p| vec![p.name.clone(), cut(&p.short_forecast, 60), deg(p.temperature), pct(p.precipitation_probability), cut(wind_text(p), 40)]).collect();
        }
        "Day planner (one day)" => {
            let p = &c.data.overview.as_ref()?.forecast;
            let idx = match s.period { "Tomorrow" => 1, "Day 3" => 2, _ => 0 };
            let days = rows.get(idx)?;
            f.columns = ["Item", "Forecast"].map(str::to_string).to_vec();
            f.rows = vec![vec!["Day".into(), days.0.clone()], vec!["Conditions".into(), cut(&days.1, 170)], vec!["High".into(), deg(days.2)], vec!["Low".into(), deg(days.3)], vec!["Rain chance".into(), pct(days.4)], vec!["Wind".into(), cut(&days.5, 170)]];
            let _ = p;
        }
        "Weekend planner" | "Workweek planner" => {
            let weekend = t == "Weekend planner";
            let sel: Vec<_> = rows.iter().filter(|r| { let w = &r.0[..3.min(r.0.len())]; (w == "Sat" || w == "Sun") == weekend && !r.0.ends_with("night") }).take(5).collect();
            if sel.is_empty() {
                return None;
            }
            f.columns = std_cols;
            f.rows = sel.iter().map(std_row).collect();
        }
        "Rain chances by day" => {
            f.columns = ["Day", "Rain chance", "Conditions"].map(str::to_string).to_vec();
            f.rows = take(7).iter().map(|r| vec![r.0.clone(), pct(r.4), cut(&r.1, 60)]).collect();
        }
        "Spanish 3-day" => {
            f.columns = ["Día", "Condiciones", "Máxima", "Mínima", "Lluvia"].map(str::to_string).to_vec();
            f.rows = take(3).iter().map(|r| vec![r.0.clone(), cut(&r.1, 60), deg(r.2), deg(r.3), pct(r.4)]).collect();
            f.note = "Pronóstico del NWS para la ubicación principal".into();
        }
        "Temperature vs normal by day" => {
            let n = c.data.climate.normals.as_ref()?;
            f.columns = ["Day", "High", "Normal high", "Low", "Normal low", "Difference"].map(str::to_string).to_vec();
            f.rows = rows.iter().filter(|r| r.2.is_some()).take(7).enumerate().map(|(i, r)| {
                let date = c.now.date_naive() + chrono::Duration::days(i as i64);
                let idx = crate::climate::DayNormals::index(date);
                let nh = n.hi.get(idx).copied();
                let nl = n.lo.get(idx).copied();
                vec![r.0.clone(), deg(r.2), nh.map(|v| format!("{v:.0}°F")).unwrap_or_default(), deg(r.3), nl.map(|v| format!("{v:.0}°F")).unwrap_or_default(), match (r.2, nh) { (Some(h), Some(nh)) => format!("{:+.0}°F", h - nh as f64), _ => "—".into() }]
            }).collect();
            f.note = format!("Normals: {} ({})", cut(&n.source, 120), n.years);
        }
        "Best day of the week" => {
            let mut scored: Vec<_> = rows.iter().filter(|r| r.2.is_some()).take(7).map(|r| { let h = r.2.unwrap_or(60.); let score = 100. - (h - 72.).abs() - r.4.unwrap_or(0.) * 0.6; (score, r) }).collect();
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));
            f.columns = ["Rank", "Day", "Conditions", "High", "Rain chance"].map(str::to_string).to_vec();
            f.rows = scored.iter().take(5).enumerate().map(|(i, (_, r))| vec![(i + 1).to_string(), r.0.clone(), cut(&r.1, 60), deg(r.2), pct(r.4)]).collect();
            f.note = "Ranked by closeness to 72°F and lowest rain chance • NWS forecast".into();
        }
        _ => {
            f.columns = std_cols;
            f.rows = take(7).iter().map(std_row).collect();
        }
    }
    if f.rows.is_empty() {
        return None;
    }
    f.valid = format!("{} to {}", rows[0].0, rows[rows.len().min(7) - 1].0);
    input(s, "NWS forecast (api.weather.gov)", format!("Updated {}", when(c.now)), vec![f])
}

fn hourly(s: Spec, page: usize, c: &LiveCtx) -> Option<Input> {
    let h: Vec<_> = c.data.home_hourly.iter().filter(|x| x.t + 3600 > c.now.timestamp()).collect();
    let hours = hourly_count(s);
    let want = hours.unwrap_or_else(|| s.period.split_whitespace().find_map(|v| v.parse().ok()).unwrap_or(8).min(8));
    if h.len() < want {
        return None;
    }
    let (first, last) = if hours.is_some() { (page * 8, (page * 8 + 8).min(want)) } else { (0, want.min(8)) };
    if first >= last {
        return None;
    }
    let mut f = frame(format!("{} • hour by hour", area_name(c)), "", "Hourly NWS forecast • Feels like uses the NWS wind chill where it applies", "°F • % • mph");
    f.columns = ["Hour", "Temperature", "Feels like", "Rain chance", "Wind", "Conditions"].map(str::to_string).to_vec();
    f.rows = h[first..last].iter().map(|x| vec![local(x.t).format("%a %-I %p").to_string(), format!("{:.0}°F", x.temp), format!("{:.0}°F", feels_like(x.temp, x.wind_mph, None)), format!("{:.0}%", x.pop), format!("{:.0} mph", x.wind_mph), cut(&x.short, 60)]).collect();
    if let Some(total) = hours {
        f.page = page;
        f.first_hour = first;
        f.total_hours = total;
    }
    f.valid = format!("{} to {}", local(h[first].t).format("%a %-I %p"), local(h[last - 1].t).format("%a %-I %p"));
    input(s, "NWS hourly forecast (api.weather.gov)", format!("Updated {}", when(c.now)), vec![f])
}

fn grid_tf(g: &crate::grid::WxGrid, t: i64) -> Option<f32> {
    let times = &g.times;
    if times.is_empty() || t < times[0] || t > *times.last()? {
        return None;
    }
    let i = times.partition_point(|x| *x <= t).saturating_sub(1).min(times.len() - 1);
    let next = times.get(i + 1).copied().unwrap_or(times[i] + 3600);
    Some(i as f32 + ((t - times[i]) as f32 / (next - times[i]).max(1) as f32).clamp(0., 1.))
}

fn hour_line(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    let n: usize = s.period.split_whitespace().find_map(|v| v.parse().ok()).unwrap_or(24).min(96);
    let now = c.now.timestamp() / 3600 * 3600;
    let (name, unit, color, labels, values): (&str, &str, &str, Vec<String>, Vec<Option<f32>>) = match t {
        "Feels-like timeline" | "Arctic outbreak timeline" => {
            let h: Vec<_> = c.data.home_hourly.iter().filter(|x| x.t >= now).take(n).collect();
            if h.len() < n.min(6) {
                return None;
            }
            (if t == "Feels-like timeline" { "Feels like" } else { "Temperature" }, "°F", "#70D5EF", h.iter().map(|x| local(x.t).format("%a %-I %p").to_string()).collect(), h.iter().map(|x| Some(if t == "Feels-like timeline" { feels_like(x.temp, x.wind_mph, None).round() } else { x.temp })).collect())
        }
        _ => {
            let g = c.data.grid.as_ref()?;
            let (lat, lon) = (c.settings.home.lat, c.settings.home.lon);
            let var = if t == "Cloud cover timeline" { crate::grid::Var::Cloud } else { crate::grid::Var::Pressure };
            let stamps: Vec<i64> = (0..n as i64).map(|i| now + i * 3600).collect();
            let vals: Vec<Option<f32>> = stamps.iter().map(|ts| grid_tf(g, *ts).and_then(|tf| g.sample(var, tf, lat, lon)).filter(|v| v.is_finite())).collect();
            if vals.iter().flatten().count() < n / 2 {
                return None;
            }
            let vals = if var == crate::grid::Var::Cloud { vals.into_iter().map(|v| v.map(|v| v.clamp(0., 100.))).collect() } else { vals };
            (if var == crate::grid::Var::Cloud { "Sky cover" } else { "Pressure" }, if var == crate::grid::Var::Cloud { "%" } else { "mb" }, "#70D5EF", stamps.iter().map(|ts| local(*ts).format("%a %-I %p").to_string()).collect(), vals)
        }
    };
    if let Some(need) = cloud_hours(s) {
        if labels.len() != need {
            return None;
        }
    }
    let mut f = frame(format!("{} • {name}", area_name(c)), format!("{} to {}", labels.first()?, labels.last()?), format!("Hourly {name} at the home location"), unit);
    f.series = vec![Series { name: name.into(), unit: unit.into(), color: color.into(), labels: labels.iter().map(|l| cut(l, 60)).collect(), values }];
    let src = if matches!(t, "Feels-like timeline" | "Arctic outbreak timeline") { "NWS hourly forecast".to_string() } else { format!("NOAA {} model grid", c.data.grid.as_ref().map(|g| g.model.label()).unwrap_or("GFS")) };
    input(s, src, format!("Updated {}", when(c.now)), vec![f])
}

fn period_window(period: &str, now: chrono::DateTime<chrono::Local>) -> Option<(i64, i64, String)> {
    use chrono::TimeZone;
    let midnight = |d: chrono::NaiveDate| chrono::Local.from_local_datetime(&d.and_hms_opt(0, 0, 0)?).earliest().map(|t| t.timestamp());
    let today = now.date_naive();
    let n = now.timestamp();
    let p = period.to_ascii_lowercase();
    let num: Option<i64> = p.split_whitespace().find_map(|v| v.parse().ok());
    Some(if p.starts_with("next") && p.contains("hour") {
        (n, n + num? * 3600, period.to_string())
    } else if p.starts_with("next") && p.contains("day") {
        (n, n + num? * 86400, period.to_string())
    } else if p == "today" {
        (n, midnight(today + chrono::Duration::days(1))?, "Rest of today".into())
    } else if p == "tonight" {
        let start = midnight(today)? + 18 * 3600;
        (start.max(n), midnight(today + chrono::Duration::days(1))? + 7 * 3600, "Tonight".into())
    } else if p == "tomorrow" {
        (midnight(today + chrono::Duration::days(1))?, midnight(today + chrono::Duration::days(2))?, "Tomorrow".into())
    } else if p == "day 3" {
        (midnight(today + chrono::Duration::days(2))?, midnight(today + chrono::Duration::days(3))?, "Day 3".into())
    } else if p == "now" {
        (n, n + 60, "Now".into())
    } else if p == "storm total" {
        // CWXB-248: a forecast storm total is the next 72 hours of the model run (labelled so).
        (n, n + 72 * 3600, "Storm total (next 72 hours)".into())
    } else {
        return None;
    })
}

fn grid_map(s: Spec, c: &LiveCtx) -> Option<Input> {
    use crate::grid::Var;
    let t = base_title(s.title);
    let g = c.data.grid.as_ref()?;
    let (start, end, label) = period_window(s.period, c.now)?;
    let (t0, t1) = (grid_tf(g, start)?, grid_tf(g, end.min(*g.times.last()?))?);
    if *g.times.last()? < end - 3 * 3600 {
        return None; // the model run doesn't reach the end of the period
    }
    #[derive(Clone, Copy, PartialEq)]
    enum M { High, HighLow, TempAt, Gust, Wind, Snow, Rain, Ice, SnowIce, Freezing, PType, Arrival, Changeover }
    let m = match t { "Highs map" => M::High, "Highs and lows map (combined)" => M::HighLow, "Futurecast temperatures" => M::TempAt, "Peak gust forecast map" => M::Gust, "Wind flow map" => M::Wind, "Snow totals forecast map" => M::Snow, "Ice accumulation map" => M::Ice, "Snow and ice combined map" => M::SnowIce, "Freezing line now" => M::Freezing, "Rain / snow line now" => M::PType, "Rain arrival times by town" => M::Arrival, "Snow vs rain line map" => M::Changeover, _ => M::Rain };
    let steps: Vec<f32> = { let n = ((t1 - t0).ceil() as usize).max(1); (0..=n).map(|i| (t0 + i as f32).min(t1)).collect() };
    // Hours each step stands for (model output is hourly early on and 3-hourly later).
    let step_hours = |tf: f32| -> f32 { let i = (tf.floor().max(0.) as usize).min(g.times.len() - 1); g.times.get(i + 1).map(|n| (n - g.times[i]) as f32 / 3600.).unwrap_or(1.).clamp(0.25, 6.) };
    let kind_at = |tf: f32, lat: f64, lon: f64| -> Option<usize> {
        let (rate, kind) = g.precip(tf, lat, lon)?;
        Some(if rate < 0.01 { 0 } else { match kind { crate::grid::PrecipKind::Rain => 1, crate::grid::PrecipKind::Mix => 2, _ => 3 } })
    };
    let value = |lat: f64, lon: f64| -> Option<(f32, Option<f32>)> {
        if lon < g.west || lon > g.east || lat < g.south || lat > g.north {
            return None;
        }
        let series = |v: Var| steps.iter().filter_map(|tf| g.sample(v, *tf, lat, lon)).filter(|v| v.is_finite()).collect::<Vec<_>>();
        match m {
            M::High => series(Var::Temp).into_iter().reduce(f32::max).map(|v| (v, None)),
            M::HighLow => { let s = series(Var::Temp); Some((s.iter().copied().reduce(f32::max)?, s.iter().copied().reduce(f32::min))) }
            M::TempAt => g.sample(Var::Temp, t1, lat, lon).map(|v| (v, None)),
            M::Gust => series(Var::Gust).into_iter().reduce(f32::max).map(|v| (v, None)),
            M::Wind => { let w = series(Var::Wind); let i = w.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?.0; let tf = steps.get(i).copied().unwrap_or(t0); let dir = match (g.sample(Var::U, tf, lat, lon), g.sample(Var::V, tf, lat, lon)) { (Some(u), Some(v)) => Some((270. - v.atan2(u).to_degrees()).rem_euclid(360.)), _ => None }; Some((w[i], dir)) }
            M::Snow | M::Rain => { let v = if m == M::Snow { Var::SnowAcc } else { Var::RainAcc }; let a = g.sample(v, t0, lat, lon)?; let b = g.sample(v, t1, lat, lon)?; Some(((b - a).max(0.), None)) }
            M::Ice | M::SnowIce => {
                let ice: f32 = steps.iter().filter_map(|tf| match g.precip(*tf, lat, lon) { Some((rate, crate::grid::PrecipKind::Mix)) => Some(rate * step_hours(*tf)), _ => None }).sum();
                if m == M::Ice { return Some((ice, None)); }
                let snow = (g.sample(Var::SnowAcc, t1, lat, lon)? - g.sample(Var::SnowAcc, t0, lat, lon)?).max(0.);
                Some((snow, Some(ice)))
            }
            M::Freezing => g.sample(Var::Temp, t0, lat, lon).map(|v| (v, None)),
            M::PType => kind_at(t0, lat, lon).map(|k| (k as f32, None)),
            M::Arrival => {
                let first = steps.iter().position(|tf| kind_at(*tf, lat, lon).is_some_and(|k| k > 0));
                let hours = first.map(|i| (g.times[(steps[i].floor() as usize).min(g.times.len() - 1)] - start).max(0) as f32 / 3600.);
                Some((hours.unwrap_or(-1.), None))
            }
            M::Changeover => {
                let mut n = [0usize; 4];
                for tf in &steps { if let Some(k) = kind_at(*tf, lat, lon) { n[k] += 1; } }
                let k = if n[1] + n[2] + n[3] == 0 { 0 } else { (1..4).max_by_key(|k| n[*k]).unwrap_or(1) };
                Some((k as f32, None))
            }
        }
    };
    let temp: &[(&str, &str)] = &[("Below 10°F", "#7951DB"), ("10 to 19°F", "#466AE0"), ("20 to 31°F", "#58C3DC"), ("32 to 44°F", "#7BD6CB"), ("45 to 59°F", "#B8E0C1"), ("60 to 74°F", "#FFE066"), ("75 to 89°F", "#FF8C32"), ("90°F+", "#D92F59")];
    let temp_edges = [10., 20., 32., 45., 60., 75., 90.];
    let wind: &[(&str, &str)] = &[("Under 10 mph", "#B8E0C1"), ("10 to 19 mph", "#7BD6CB"), ("20 to 29 mph", "#FFE066"), ("30 to 39 mph", "#FFBA42"), ("40 to 57 mph", "#F65336"), ("58 mph+", "#BD258C")];
    let wind_edges = [10., 20., 30., 40., 58.];
    let (legend, legend_title, name): (&[(&str, &str)], String, &str) = match m {
        M::High | M::HighLow => (temp, "Forecast high • °F".into(), "High temperature"),
        M::TempAt => (temp, "Temperature • °F".into(), "Temperature"),
        M::Gust => (wind, "Peak wind gust • mph".into(), "Peak gust"),
        M::Wind => (wind, "Peak sustained wind • mph".into(), "Wind"),
        M::Snow => (&[], "Snowfall • inches".into(), "Snowfall"),
        M::Rain => (&[], "Rainfall • inches".into(), "Rainfall"),
        M::Ice => (&[("Under 0.10 in", "#E0C3F0"), ("0.10 to 0.24 in", "#C27FE0"), ("0.25 to 0.49 in", "#9B3FC9"), ("0.50 in+", "#6A1B9A")], "Freezing rain / mix liquid • inches".into(), "Ice (freezing rain)"),
        M::SnowIce => (&[], "Snowfall • inches (ice listed by town)".into(), "Snow and ice"),
        M::Freezing => (&[("Above freezing", "#7BD6CB"), ("At or below 32°F", "#466AE0")], "Temperature now • 32°F line".into(), "Freezing line"),
        M::PType | M::Changeover => (&[("Dry", "#3C5A78"), ("Rain", "#37BE83"), ("Mix / freezing rain", "#C27FE0"), ("Snow", "#70C8FF")], "Precipitation type".into(), if m == M::PType { "Rain / snow line now" } else { "Main precipitation type" }),
        M::Arrival => (&[("No rain expected", "#3C5A78"), ("Within 3 hours", "#F65336"), ("3 to 6 hours", "#FFBA42"), ("6 to 12 hours", "#FFE066"), ("12 hours+", "#7BD6CB")], "When precipitation starts • hours from now".into(), "Rain arrival"),
    };
    let valid = format!("{label} • {} to {}", local(start).format("%a %-I %p"), local(end).format("%a %-I %p"));
    let model = g.model.label();
    let mut sc = scene(s, c, &legend_title, legend, name, &valid, &format!("NOAA {model} model • County centres fill the map; town values labelled"));
    if sc.palette == board::Palette::Category && sc.legend.is_empty() {
        let stops = if m == M::Rain { crate::grid::RAIN_TOTAL_STOPS } else { crate::grid::SNOW_TOTAL_STOPS };
        sc.legend = stops.iter().map(|(n, c)| board::Band { label: format!("{n} in"), color: format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]) }).collect();
    }
    if matches!(m, M::Ice | M::Freezing | M::PType | M::Changeover | M::Arrival) && s.palette != 0 {
        return None; // these use their own category legends
    }
    let all = crate::map::boundaries::counties_named()?;
    let counties = board::selected(&all, &sc.scope);
    let mut fill = std::collections::BTreeMap::new();
    let mut sampled = 0;
    let band = |v: f32| -> Option<usize> {
        match m {
            M::Snow | M::SnowIce => crate::grid::SNOW_TOTAL_STOPS.iter().rposition(|(min, _)| v >= *min),
            M::Rain => crate::grid::RAIN_TOTAL_STOPS.iter().rposition(|(min, _)| v >= *min),
            M::Ice => (v >= 0.01).then(|| bin(v, &[0.1, 0.25, 0.5])),
            M::Freezing => Some(usize::from(v <= 32.)),
            M::PType | M::Changeover => Some(v as usize),
            M::Arrival => Some(if v < 0. { 0 } else { 1 + bin(v, &[3., 6., 12.]) }),
            M::Gust | M::Wind => Some(bin(v, &wind_edges)),
            _ => Some(bin(v, &temp_edges)),
        }
    };
    for county in &counties {
        let (lon, lat) = board::centre(county);
        if let Some((v, _)) = value(lat, lon) {
            sampled += 1;
            if let Some(b) = band(v) {
                fill.insert(county.fips.clone(), b);
            }
        }
    }
    if counties.is_empty() || sampled * 10 < counties.len() * 8 {
        return None; // the grid doesn't cover this area
    }
    let regional = sc.scope.bbox.is_some();
    let mut points = Vec::new();
    let mut summary = Vec::new();
    for town in towns(&sc.scope, if s.scope == "County" { 6 } else { 14 }) {
        let Some((v, extra)) = value(town.lat, town.lon) else { continue };
        let name = if regional { format!("{}, {}", town.name, town.state) } else { town.name.clone() };
        let text = match m {
            M::HighLow => format!("{v:.0}° / {:.0}°", extra.unwrap_or(v)),
            M::Snow | M::Rain => format!("{v:.1} in"),
            M::Ice => format!("{v:.2} in"),
            M::SnowIce => format!("{v:.1} in snow • {:.2} in ice", extra.unwrap_or(0.)),
            M::Gust | M::Wind => format!("{}{v:.0} mph", extra.map(|d| format!("{} ", cardinal(d))).unwrap_or_default()),
            M::PType | M::Changeover => ["Dry", "Rain", "Mix", "Snow"][(v as usize).min(3)].to_string(),
            M::Arrival => if v < 0. { "No rain".into() } else { format!("Starts {}", local(start + (v * 3600.) as i64).format("%a %-I %p")) },
            _ => format!("{v:.0}°F"),
        };
        let valued = matches!(m, M::Snow | M::Rain | M::SnowIce);
        points.push(board::ReportPoint { id: format!("town:{}:{}", town.name, town.lon.to_bits()), lon: town.lon, lat: town.lat, label: cut(format!("{name} {text}"), 88), category: if valued { 0 } else { band(v).unwrap_or(0).min(legend.len().saturating_sub(1)) }, value: valued.then_some(v.max(0.)) });
        summary.push((v, name, text));
    }
    summary.sort_by(|a, b| b.0.total_cmp(&a.0));
    if m == M::SnowIce {
        // Ice of 0.10 in or more is hatched over the snow bands (the graphic's contract).
        let mut hatch = Vec::new();
        for county in &counties {
            let (lon, lat) = board::centre(county);
            if let Some((_, Some(ice))) = value(lat, lon) {
                if ice >= 0.10 && fill.contains_key(&county.fips) {
                    hatch.push(county.fips.clone());
                }
            }
        }
        sc.palette = board::Palette::Category;
        sc.legend.push(board::Band { label: "Pink / hatch: ice >=0.10 in".into(), color: "#F49AC8".into() });
        sc.panels[0].ice_hatch_counties = Some(hatch);
    }
    // CWXB-248: nothing forecast is said plainly, not left as an empty map.
    if matches!(m, M::Snow | M::SnowIce | M::Ice) && fill.is_empty() {
        sc.panels[0].detail = match m {
            M::Ice => "No ice expected in this period".into(),
            M::SnowIce => "No snow or ice expected in this period".into(),
            _ => "No snow expected in this period".into(),
        };
    }
    sc.panels[0].counties = Some(fill);
    sc.panels[0].points = Some(points);
    sc.panels[0].summary_title = "Towns".into();
    sc.panels[0].summary = Some(summary.into_iter().take(7).map(|(_, n, v)| (cut(n, 98), cut(v, 38))).collect());
    let mut f = frame(name, &valid, format!("Model forecast (NOAA {model}) • Not an official NWS forecast"), if matches!(m, M::Snow | M::Rain | M::Ice | M::SnowIce) { "in" } else if matches!(m, M::Gust | M::Wind) { "mph" } else { "°F" });
    f.scene = Some(sc);
    input(s, format!("NOAA {model} model"), format!("Run of {}", when(local(g.fetched_at))), vec![f])
}

/// CWXB-248: snow over a period from every NOAA model grid on hand: a town table of low / likely /
/// high, or a county map of the likely amount (median) with each town's range or each model's
/// amount. Needs at least two models; the grids are fetched in the background on first use.
fn model_snow(s: Spec, c: &LiveCtx) -> Option<Input> {
    super::catalog_model_graphics::request_snow_models();
    let (start, end, label) = period_window(s.period, c.now)?;
    let grids: Vec<_> = super::catalog_model_graphics::model_grids(c.data.grid.as_ref())
        .into_iter()
        .filter(|g| g.times.last().is_some_and(|last| *last >= end - 3 * 3600))
        .collect();
    if grids.len() < 2 {
        return None;
    }
    let amount = |g: &crate::grid::WxGrid, lat: f64, lon: f64| -> Option<f32> {
        if lon < g.west || lon > g.east || lat < g.south || lat > g.north {
            return None;
        }
        let (t0, t1) = (grid_tf(g, start)?, grid_tf(g, end.min(*g.times.last()?))?);
        let a = g.sample(crate::grid::Var::SnowAcc, t0, lat, lon)?;
        let b = g.sample(crate::grid::Var::SnowAcc, t1, lat, lon)?;
        let v = (b - a).max(0.);
        v.is_finite().then_some(v)
    };
    // (model, amount) for every model that covers the point, sorted by amount.
    let at = |lat: f64, lon: f64| -> Vec<(&'static str, f32)> {
        let mut v: Vec<_> = grids.iter().filter_map(|g| amount(g, lat, lon).map(|a| (g.model.label(), a))).collect();
        v.sort_by(|a, b| a.1.total_cmp(&b.1));
        v
    };
    let median = |v: &[(&str, f32)]| -> f32 {
        let n = v.len();
        if n % 2 == 1 { v[n / 2].1 } else { (v[n / 2 - 1].1 + v[n / 2].1) / 2. }
    };
    let names: Vec<&str> = grids.iter().map(|g| g.model.label()).collect();
    let models = names.join(", ");
    let valid = format!("{label} • {} to {}", local(start).format("%a %-I %p"), local(end).format("%a %-I %p"));
    let note = format!("Range of NOAA models ({models}) • Not an official NWS forecast");
    let issued = format!("Runs of {}", when(local(grids.iter().map(|g| g.fetched_at).max()?)));
    let t = base_title(s.title);
    if s.kind == Kind::Table {
        let scope = default_scope(s, &c.settings);
        let mut f = frame("Snow range", &valid, &note, "in");
        f.columns = ["Town", "Low (in)", "Likely (in)", "High (in)"].map(str::to_string).to_vec();
        let mut places = towns(&scope, 8);
        if s.scope == "Point (home)" {
            places.truncate(0);
        }
        let mut rows = Vec::new();
        if s.scope == "Point (home)" || places.is_empty() {
            let v = at(c.settings.home.lat, c.settings.home.lon);
            if v.len() >= 2 {
                rows.push(vec![cut(c.settings.home_label.clone(), 60), format!("{:.1}", v[0].1), format!("{:.1}", median(&v)), format!("{:.1}", v[v.len() - 1].1)]);
            }
        }
        for town in places {
            let v = at(town.lat, town.lon);
            if v.len() >= 2 {
                rows.push(vec![cut(town.name.clone(), 60), format!("{:.1}", v[0].1), format!("{:.1}", median(&v)), format!("{:.1}", v[v.len() - 1].1)]);
            }
        }
        if rows.is_empty() {
            return None;
        }
        // The range bars' axis: the next round amount above the highest "high".
        let top = rows.iter().filter_map(|r| r[3].parse::<f32>().ok()).fold(0.0f32, f32::max);
        f.amount_axis_max = [1., 2., 4., 6., 8., 12., 18., 24., 36., 48., 72.].into_iter().find(|v| *v >= top).unwrap_or(top.ceil().max(1.));
        f.rows = rows;
        return input(s, format!("NOAA models: {models}"), issued, vec![f]);
    }
    let compare = t == "Model snow comparison";
    let name = if compare { "Model snow comparison" } else { "Best / likely / worst case snow" };
    let mut sc = scene(s, c, "Likely snowfall (middle of the models) • inches", &[], name, &valid, &format!("NOAA models ({models}) • County centres fill the map"));
    sc.legend = crate::grid::SNOW_TOTAL_STOPS.iter().map(|(n, col)| board::Band { label: format!("{n} in"), color: format!("#{:02X}{:02X}{:02X}", col[0], col[1], col[2]) }).collect();
    let all = crate::map::boundaries::counties_named()?;
    let counties = board::selected(&all, &sc.scope);
    let mut fill = std::collections::BTreeMap::new();
    let mut sampled = 0;
    for county in &counties {
        let (lon, lat) = board::centre(county);
        let v = at(lat, lon);
        if v.len() >= 2 {
            sampled += 1;
            if let Some(b) = crate::grid::SNOW_TOTAL_STOPS.iter().rposition(|(min, _)| median(&v) >= *min) {
                fill.insert(county.fips.clone(), b);
            }
        }
    }
    if counties.is_empty() || sampled * 10 < counties.len() * 8 {
        return None;
    }
    let regional = sc.scope.bbox.is_some();
    let mut points = Vec::new();
    let mut summary = Vec::new();
    for town in towns(&sc.scope, if s.scope == "County" { 6 } else { 14 }) {
        let v = at(town.lat, town.lon);
        if v.len() < 2 {
            continue;
        }
        let mid = median(&v);
        let place = if regional && !town.state.is_empty() { format!("{}, {}", town.name, town.state) } else { town.name.clone() };
        let text = if compare {
            v.iter().map(|(m, a)| format!("{m} {a:.1}")).collect::<Vec<_>>().join(" • ")
        } else {
            format!("{:.1}-{:.1} in, likely {mid:.1}", v[0].1, v[v.len() - 1].1)
        };
        points.push(board::ReportPoint { id: format!("town:{}:{}", town.name, town.lon.to_bits()), lon: town.lon, lat: town.lat, label: cut(format!("{place} {text}"), 88), category: 0, value: Some(mid.max(0.)) });
        summary.push((mid, place, text));
    }
    summary.sort_by(|a, b| b.0.total_cmp(&a.0));
    if fill.is_empty() {
        sc.panels[0].detail = "No snow expected in this period by any of the models".into();
    }
    sc.panels[0].counties = Some(fill);
    sc.panels[0].points = Some(points);
    sc.panels[0].summary_title = "Towns".into();
    sc.panels[0].summary = Some(summary.into_iter().take(7).map(|(_, n, v)| (cut(n, 98), cut(v, 38))).collect());
    let mut f = frame(name, &valid, &note, "in");
    f.scene = Some(sc);
    input(s, format!("NOAA models: {models}"), issued, vec![f])
}

fn report_hours(period: &str) -> Option<i64> {
    // CWXB-248: "Storm total" reports = the past 72 hours (said so on the graphic).
    match period { "Past 24 hours" => Some(24), "Past 48 hours" => Some(48), "Past 72 hours" | "Storm total" => Some(72), "Past 7 days" => Some(168), _ => None }
}

fn report_kind(t: &str) -> (&'static [&'static str], &'static str) {
    match t {
        "Peak wind gusts reported" => (&["G", "D", "M", "N", "W"], "Wind"),
        "Largest hail reported" => (&["H"], "Hail"),
        "Snow totals observed map" | "Snow totals leaderboard" => (&["S"], "Snow"),
        "Rain totals observed" | "Rain gauge leaderboard" => (&["R"], "Rain"),
        "Flood reports and rainfall" => (&["F", "E", "R"], "Flood / rain"),
        _ => (&["T", "C", "H", "G", "D", "M", "N", "W", "F", "E"], "Severe"),
    }
}

/// The start of a report period (Unix time) and how it reads on the graphic ("Past 48 hours",
/// "Nov 1 to …"). Month and year to date start at local midnight on the 1st / January 1.
fn report_window(period: &str, now: chrono::DateTime<chrono::Local>) -> Option<(i64, String)> {
    use chrono::Datelike;
    if let Some(h) = report_hours(period) {
        let period = if period == "Storm total" { "Storm total (past 72 hours)" } else { period };
        return Some((now.timestamp() - h * 3600, format!("{period} to {}", when(now))));
    }
    let (y, m) = match period { "Month to date" => (now.year(), now.month()), "Year to date" => (now.year(), 1), _ => return None };
    let since = super::report_archive::month_start(y, m)?;
    Some((since, format!("{} to {}", local(since).format("%b %-d"), when(now))))
}

fn reports_in(s: Spec, c: &LiveCtx, kinds: &[&str], since: i64) -> Option<(board::Scope, Vec<crate::data::StormReport>)> {
    let scope = default_scope(s, &c.settings);
    let b = scope_box(&scope)?;
    let now = c.now.timestamp();
    let keep = |r: &&crate::data::StormReport| r.time >= since && kinds.contains(&r.kind.as_str()) && in_box(b, 0.0, r.lon, r.lat);
    if now - since <= 24 * 3600 {
        return Some((scope, c.data.reports.iter().filter(keep).cloned().collect()));
    }
    // Longer periods come from the rolling 7-day snapshot or the monthly archive, and only where
    // they cover the whole area.
    let cover = super::report_feed::covered(c.settings.home)?;
    if b[0] < cover[0] || b[1] < cover[1] || b[2] > cover[2] || b[3] > cover[3] {
        return None;
    }
    if now - since <= 168 * 3600 {
        let snap = super::report_feed::current(c.settings.home, now, ((now - since) / 3600) as u16)?;
        return Some((scope, snap.reports.iter().filter(keep).cloned().collect()));
    }
    let list = super::report_archive::reports_since(c.settings.home, since, now)?;
    Some((scope, list.iter().filter(keep).cloned().collect()))
}
fn magnitude(r: &crate::data::StormReport) -> Option<f32> {
    r.magnitude.trim().split_whitespace().next()?.parse::<f32>().ok().filter(|v| v.is_finite() && *v >= 0.)
}

fn reports_map(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    let (since, valid) = report_window(s.period, c.now)?;
    let (kinds, what) = report_kind(t);
    let (_, mut list) = reports_in(s, c, kinds, since)?;
    // A year of reports is thousands of dots: keep the 3,000 that matter most (tornadoes first,
    // then the biggest magnitudes) so the map stays readable; the headline keeps the full count.
    let total = list.len();
    const MAX_POINTS: usize = 3000;
    if total > MAX_POINTS {
        let weight = |r: &crate::data::StormReport| (matches!(r.kind.as_str(), "T" | "C") as u8, magnitude(r).unwrap_or(0.));
        list.sort_by(|a, b| { let (ka, ma) = weight(a); let (kb, mb) = weight(b); kb.cmp(&ka).then(mb.total_cmp(&ma)) });
        list.truncate(MAX_POINTS);
    }
    let typed = what == "Severe" || what == "Flood / rain";
    let legend: Vec<(&str, &str)> = if what == "Severe" { vec![("Tornado", "#E61E28"), ("Hail", "#28C850"), ("Wind / damage", "#2878F0"), ("Flooding", "#2EC4D6")] } else if what == "Flood / rain" { vec![("Flooding", "#2EC4D6"), ("Heavy rain", "#2878F0")] } else { vec![] };
    let legend_title = if what == "Severe" { "Report type".to_string() } else { format!("{what} • reported") };
    let mut sc = scene(s, c, &legend_title, &legend, t, &valid, "NWS Local Storm Reports • reports can lag or be revised");
    if sc.palette == board::Palette::Category && legend.is_empty() {
        sc.legend = bands_of(&[("Reported", "#70D5EF")]);
    }
    let mut points = Vec::new();
    let mut summary: Vec<(f32, String, String)> = Vec::new();
    for (i, r) in list.iter().enumerate() {
        let cat = if what == "Severe" { match r.kind.as_str() { "T" | "C" => 0, "H" => 1, "F" | "E" => 3, _ => 2 } } else if typed { if matches!(r.kind.as_str(), "F" | "E") { 0 } else { 1 } } else { 0 };
        let mag = magnitude(r);
        let text = match (what, mag) { ("Hail", Some(v)) => format!("{v:.2} in hail"), ("Wind", Some(v)) => format!("{v:.0} mph"), ("Snow" | "Rain", Some(v)) => format!("{v:.1} in"), _ => r.text.clone() };
        points.push(board::ReportPoint { id: format!("lsr:{i}:{}", r.time), lon: r.lon, lat: r.lat, label: cut(format!("{} {text}", r.city), 88), category: cat, value: if matches!(what, "Snow" | "Rain") { mag } else { None } });
        summary.push((mag.unwrap_or(0.), cut(&r.city, 98), cut(&text, 38)));
    }
    summary.sort_by(|a, b| b.0.total_cmp(&a.0));
    sc.panels[0].headline = cut(if total > list.len() { format!("{total} reports (strongest {} shown)", list.len()) } else { format!("{} report{}", total, if total == 1 { "" } else { "s" }) }, 58);
    sc.panels[0].summary_title = "Reports".into();
    sc.panels[0].summary = Some(if summary.is_empty() { vec![("None reported".to_string(), s.period.to_lowercase())] } else { summary.into_iter().take(7).map(|(_, a, b)| (a, b)).collect() });
    sc.panels[0].points = Some(points);
    let mut f = frame(t, &valid, if list.is_empty() { "No reports of this type in this period" } else { "Reports from spotters, officials and the public via the NWS" }, "");
    f.scene = Some(sc);
    input(s, "NWS Local Storm Reports (via IEM)", valid, vec![f])
}

fn reports_table(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    let (since, valid) = report_window(s.period, c.now)?;
    let (kinds, what) = report_kind(t);
    let (_, mut list) = reports_in(s, c, kinds, since)?;
    let mut f = frame(t, &valid, "NWS Local Storm Reports • reports can lag or be revised", "");
    if t == "Local storm reports list" {
        list.sort_by_key(|r| -r.time);
        f.columns = ["Time", "Type", "Location", "Magnitude", "Source"].map(str::to_string).to_vec();
        f.rows = list.iter().take(8).map(|r| vec![local(r.time).format("%a %-I:%M %p").to_string(), cut(&r.text, 60), cut(format!("{} {}", r.city, r.county), 120), cut(&r.magnitude, 40), cut(&r.source, 60)]).collect();
    } else {
        list.sort_by(|a, b| magnitude(b).unwrap_or(0.).total_cmp(&magnitude(a).unwrap_or(0.)));
        f.columns = ["Rank", "Location", &format!("{what} (in)"), "Time", "Source"].map(|v| v.to_string()).to_vec();
        f.rows = list.iter().filter(|r| magnitude(r).is_some()).take(8).enumerate().map(|(i, r)| vec![(i + 1).to_string(), cut(format!("{} {}", r.city, r.county), 120), format!("{:.1}", magnitude(r).unwrap_or(0.)), local(r.time).format("%a %-I:%M %p").to_string(), cut(&r.source, 60)]).collect();
    }
    if f.rows.is_empty() {
        f.columns = vec!["Status".into()];
        f.rows = vec![vec![format!("No {} reports, {}", what.to_lowercase(), s.period.to_lowercase())]];
    }
    input(s, "NWS Local Storm Reports (via IEM)", valid, vec![f])
}

fn spc_day(period: &str) -> Option<u8> {
    match period { "Day 1" | "Today" => Some(1), "Day 2" | "Tomorrow" => Some(2), "Day 3" => Some(3), _ => None }
}

/// SPC Days 4-8 on one map: every day's 15% and 30% areas (chance of severe storms within 25
/// miles), with the headline naming the strongest day. SPC often outlines nothing this far out
/// ("predictability too low"); the map then says so instead of looking empty by mistake.
fn spc48(s: Spec, c: &LiveCtx) -> Option<Input> {
    let days = &c.data.spc_day48;
    if days.is_empty() {
        return None;
    }
    let b = scope_box(&default_scope(s, &c.settings));
    // The catalog contract fixes this legend (SPC Day 4-8 colours).
    let legend = [("No delineated area", "#23435B"), ("15%", "#FFFF00"), ("30%", "#E69800")];
    let mut zones = Vec::new();
    let mut best: Option<(i32, &str)> = None;
    for d in days {
        for a in d.areas("severe") {
            let cat = if a.rank >= 30 { 2 } else { 1 };
            let before = zones.len();
            zones_from(&a.rings, cat, b, &mut zones);
            if zones.len() > before && best.is_none_or(|(r, _)| a.rank > r) {
                best = Some((a.rank, d.label.as_str()));
            }
        }
    }
    let first = days.first().map(|d| d.label.split(" • ").next().unwrap_or("").to_string()).unwrap_or_default();
    let last = days.last().map(|d| d.label.split(" • ").next().unwrap_or("").to_string()).unwrap_or_default();
    let valid = cut(format!("{first} to {last}"), 88);
    // SPC's own words when nothing is outlined ("Predictability too low", "Potential too low").
    let quiet = days.iter().find_map(|d| d.label.split_once(" • ").map(|(_, n)| n.to_string())).unwrap_or_else(|| "No severe area outlined".into());
    let title = "SPC severe outlook, days 4-8";
    let mut sc = scene(s, c, "Chance within 25 miles of a point", &legend, title, &valid, if zones.is_empty() { "No 15% area outlined for this area" } else { "Official SPC outlook areas" });
    sc.panels[0].headline = cut(match best {
        Some((r, day)) => format!("Highest: {r}% on {}", day.split(" • ").next().unwrap_or(day)),
        None => quiet,
    }, 58);
    sc.panels[0].zones = Some(zones);
    let mut f = frame(title, &valid, "NOAA Storm Prediction Center Day 4-8 outlook • Issued once a day", "%");
    f.scene = Some(sc);
    input(s, "NOAA Storm Prediction Center (spc.noaa.gov)", valid, vec![f])
}

fn spc(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    if s.period == "Days 4-8" || t == "Days 4-8 severe outlook" {
        return spc48(s, c);
    }
    let day_n = spc_day(s.period).or(if t == "Storms possible today" { Some(1) } else { None })?;
    let day = c.data.spc.iter().find(|d| d.day == day_n)?;
    let layer = match t { "Tornado probability map" => "tornado", "Hail probability map" => "hail", "Wind probability map" => "wind", _ => "categorical" };
    let b = scope_box(&default_scope(s, &c.settings));
    let valid = cut(format!("Day {day_n} • {}", day.label), 88);
    let mut zones = Vec::new();
    let (legend_owned, title): (Vec<(String, String)>, String) = if layer == "categorical" {
        let mut legend: Vec<(&str, &str)> = vec![("General thunder", "#C0E8C0"), ("Marginal", "#66A366"), ("Slight", "#FFE066"), ("Enhanced", "#FFA347"), ("Moderate", "#F05050"), ("High", "#FF66FF")];
        if day_n == 3 {
            legend.pop();
        }
        for a in day.areas("categorical") {
            let l = a.label.to_ascii_uppercase();
            let cat = ["TSTM", "MRGL", "SLGT", "ENH", "MDT", "HIGH"].iter().position(|k| l.contains(k));
            let Some(cat) = cat.filter(|c| *c < legend.len()) else { continue };
            zones_from(&a.rings, cat, b, &mut zones);
        }
        (legend.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), "SPC severe weather outlook".into())
    } else {
        let mut legend: Vec<(String, String)> = Vec::new();
        for a in day.areas(layer) {
            if a.is_intensity() {
                continue;
            }
            let label = if a.label.contains('%') { a.label.clone() } else { a.label.parse::<f32>().map(|v| format!("{:.0}%", if v < 1. { v * 100. } else { v })).unwrap_or_else(|_| a.label.clone()) };
            let cat = match legend.iter().position(|(l, _)| l == &label) { Some(i) => i, None => { if legend.len() >= 8 { continue; } legend.push((label, if a.fill.starts_with('#') { a.fill.clone() } else { "#FFE066".into() })); legend.len() - 1 } };
            zones_from(&a.rings, cat, b, &mut zones);
        }
        if legend.is_empty() {
            legend.push(("Less than 2%".into(), "#3C5A78".into()));
        }
        (legend, format!("SPC {layer} probability"))
    };
    // "County risk map": every county in the view filled with the highest SPC category at its
    // centre (the on-air risk map's rule), plus an explicit "No severe risk" class, instead of
    // the outline polygons the other SPC maps draw.
    let county_fill = layer == "categorical" && t == "County risk map";
    let mut legend_owned = legend_owned;
    let mut county_fills: Option<std::collections::BTreeMap<String, usize>> = None;
    if county_fill {
        legend_owned.push(("No severe risk".into(), "#2E4258".into()));
        let none = legend_owned.len() - 1;
        let scope = default_scope(s, &c.settings);
        if let Some(all) = crate::map::boundaries::counties_named() {
            let cats = ["TSTM", "MRGL", "SLGT", "ENH", "MDT", "HIGH"];
            let fills = board::selected(&all, &scope)
                .into_iter()
                .filter_map(|county| {
                    // coverage::centre returns (lat, lon).
                    let (lat, lon) = crate::coverage::centre(&county.rings)?;
                    let cat = day
                        .areas("categorical")
                        .iter()
                        .filter(|a| a.rings.iter().any(|r| crate::data::point_in_ring(r, lon, lat)))
                        .filter_map(|a| {
                            let l = a.label.to_ascii_uppercase();
                            cats.iter().position(|k| l.contains(k)).filter(|i| *i < none)
                        })
                        .max()
                        .unwrap_or(none);
                    Some((county.fips.clone(), cat))
                })
                .collect::<std::collections::BTreeMap<_, _>>();
            if !fills.is_empty() {
                county_fills = Some(fills);
            }
        }
    }
    let legend: Vec<(&str, &str)> = legend_owned.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let mut sc = scene(s, c, if layer == "categorical" { "Risk of severe storms" } else { "Chance within 25 miles of a point" }, &legend, &title, &valid, if zones.is_empty() { "No risk area outlined for this area" } else { "Official SPC outlook areas" });
    if county_fill {
        // Missing county outlines (first run, nothing downloaded yet) stays unavailable.
        let fills = county_fills?;
        let none = legend.len() - 1;
        let highest = fills.values().copied().filter(|v| *v != none).max();
        sc.panels[0].headline = cut(match highest { Some(i) => format!("Highest: {}", legend[i].0), None => "No severe risk in these counties".into() }, 58);
        sc.panels[0].detail = cut("Each county shows the SPC category at its centre", 125);
        sc.panels[0].counties = Some(fills);
    } else {
        let highest = zones.iter().map(|z| z.category).max();
        sc.panels[0].headline = cut(match highest { Some(i) => format!("Highest: {}", legend[i].0), None => "No severe risk outlined".into() }, 58);
        sc.panels[0].zones = Some(zones);
    }
    let mut f = frame(&title, &valid, "NOAA Storm Prediction Center outlook • Updated several times a day", if layer == "categorical" { "" } else { "%" });
    f.scene = Some(sc);
    input(s, "NOAA Storm Prediction Center (spc.noaa.gov)", valid, vec![f])
}

/// Tornado history maps from the SPC archive (CWXB-64): strongest on record in the state,
/// all-time counts by county, and the last complete year's tornadoes by rating.
fn tornado_history_map(s: Spec, c: &LiveCtx) -> Option<Input> {
    use chrono::Datelike;
    let rows = super::tornado_history::records()?;
    let t = base_title(s.title);
    let scope = default_scope(s, &c.settings);
    let national = s.scope == "National";
    let st: Option<u8> = scope.states.first().and_then(|v| v.parse().ok());
    let in_scope = |r: &&super::tornado_history::Record| if national { r.whole() } else { st.is_some_and(|st| r.in_state(st)) };
    let last_year = rows.iter().map(|r| r.date.year()).max()?;
    let first_year = rows.iter().map(|r| r.date.year()).min()?;
    let place = if national { "United States".to_string() } else { st.and_then(|st| crate::winter::STATES.iter().find(|x| x.0.parse::<u8>().ok() == Some(st)).map(|x| x.2.to_string())).unwrap_or_else(|| "Home state".into()) };
    let ef = |m: i8| if (0..=5).contains(&m) { m as usize } else { 6 };
    let rating = |r: &super::tornado_history::Record| if r.mag < 0 { "Unrated".to_string() } else if r.date.year() >= 2007 { format!("EF{}", r.mag) } else { format!("F{}", r.mag) };
    let point = |i: usize, r: &super::tornado_history::Record| board::ReportPoint { id: format!("tor-{i}"), lon: r.start.0, lat: r.start.1, label: rating(r), category: ef(r.mag), value: None };
    match t {
        "Strongest tornadoes on record" => {
            if national { return None; }
            let mut list: Vec<_> = rows.iter().filter(|r| in_scope(r) && r.mag >= 4).collect();
            list.sort_by(|a, b| b.mag.cmp(&a.mag).then(b.fatalities.cmp(&a.fatalities)).then(b.date.cmp(&a.date)));
            if list.is_empty() { return None; }
            let valid = format!("{first_year}–{last_year}");
            let mut sc = scene(s, c, "Rating", &reference::EF, &format!("Strongest tornadoes • {place}"), &valid, "F4/EF4 and F5/EF5 tornadoes, where each one started");
            sc.panels[0].headline = cut(format!("{} violent tornadoes since {first_year}", list.len()), 58);
            sc.panels[0].points = Some(list.iter().enumerate().map(|(i, r)| point(i, r)).collect());
            sc.panels[0].summary_title = "Strongest".into();
            sc.panels[0].summary = Some(list.iter().take(7).map(|r| (r.date.format("%b %-d, %Y").to_string(), cut(format!("{} • {} deaths • {:.0} mi", rating(r), r.fatalities, r.length_mi), 38))).collect());
            let mut f = frame(&format!("Strongest tornadoes on record • {place}"), &valid, "SPC tornado archive • (E)F4 and (E)F5 • complete years", "");
            f.scene = Some(sc);
            input(s, "NOAA Storm Prediction Center tornado archive", valid, vec![f])
        }
        "Tornadoes by county map" => {
            if national { return None; }
            let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
            for r in rows.iter().filter(|r| in_scope(r)) {
                for co in &r.counties { *counts.entry(co.clone()).or_default() += 1; }
            }
            if counts.is_empty() { return None; }
            let legend = [("1–4", "#FFF3B0"), ("5–9", "#FFD166"), ("10–19", "#FF9F43"), ("20–39", "#F05050"), ("40 or more", "#A23B72")];
            let bin = |n: usize| match n { 0..=4 => 0, 5..=9 => 1, 10..=19 => 2, 20..=39 => 3, _ => 4 };
            let valid = format!("{first_year}–{last_year}");
            let mut sc = scene(s, c, "Tornadoes since 1950", &legend, &format!("Tornadoes by county • {place}"), &valid, "Each tornado counted in every county it touched");
            let mut top: Vec<_> = counts.iter().collect();
            top.sort_by(|a, b| b.1.cmp(a.1));
            let name = |fips: &str| crate::map::boundaries::counties_named().and_then(|all| all.iter().find(|x| x.fips == fips).map(|x| x.name.clone())).unwrap_or_else(|| fips.to_string());
            sc.panels[0].headline = cut(top.first().map(|(f, n)| format!("Most: {} County ({n})", name(f))).unwrap_or_default(), 58);
            sc.panels[0].summary_title = "Most tornadoes".into();
            sc.panels[0].summary = Some(top.iter().take(7).map(|(f, n)| (cut(format!("{} County", name(f)), 98), n.to_string())).collect());
            sc.panels[0].counties = Some(counts.iter().map(|(k, v)| (k.clone(), bin(*v))).collect());
            let mut f = frame(&format!("Tornadoes by county • {place}"), &valid, "SPC tornado archive • complete years", "tornadoes");
            f.scene = Some(sc);
            input(s, "NOAA Storm Prediction Center tornado archive", valid, vec![f])
        }
        "Tornado alley vs Dixie alley" => {
            // Where tornadoes happen: every county's all-time count, nationwide.
            let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
            for r in rows.iter().filter(|r| r.whole() || r.sg == 2) {
                for co in &r.counties { *counts.entry(co.clone()).or_default() += 1; }
            }
            if counts.is_empty() { return None; }
            let legend = [("1–9", "#FFF3B0"), ("10–24", "#FFD166"), ("25–49", "#FF9F43"), ("50–99", "#F05050"), ("100 or more", "#A23B72")];
            let bin = |n: usize| match n { 0..=9 => 0, 10..=24 => 1, 25..=49 => 2, 50..=99 => 3, _ => 4 };
            let valid = format!("{first_year}–{last_year}");
            let mut sc = scene(s, c, "Tornadoes since 1950", &legend, "Tornado Alley and Dixie Alley", &valid, "Tornado Alley: the Plains, most active in spring. Dixie Alley: the Deep South, active late fall to spring and often at night.");
            sc.panels[0].headline = "Where tornadoes happen most".into();
            sc.panels[0].counties = Some(counts.iter().map(|(k, v)| (k.clone(), bin(*v))).collect());
            let mut f = frame("Tornado Alley vs Dixie Alley", &valid, "SPC tornado archive • tornadoes per county, complete years", "tornadoes");
            f.scene = Some(sc);
            input(s, "NOAA Storm Prediction Center tornado archive", valid, vec![f])
        }
        "Tornado count vs average" => {
            let years = (last_year - first_year + 1).max(1) as f64;
            let all = rows.iter().filter(|r| in_scope(r)).count() as f64;
            let average = all / years;
            let (list, year, label): (Vec<board::ReportPoint>, i32, String) = if s.period == "This year" {
                let postal = st.and_then(|st| crate::winter::STATES.iter().find(|x| x.0.parse::<u8>().ok() == Some(st)).map(|x| x.1))?;
                let year = c.now.year();
                let jan1 = super::report_archive::month_start(year, 1)?;
                let reports = super::report_archive::reports_since(c.settings.home, jan1, c.now.timestamp())?;
                let pts = reports.iter().filter(|r| r.kind == "T" && r.county.trim_end().ends_with(&format!(", {postal}"))).enumerate().map(|(i, r)| board::ReportPoint { id: format!("lsr-{i}"), lon: r.lon, lat: r.lat, label: cut(&r.city, 40), category: 6, value: None }).collect::<Vec<_>>();
                let n = pts.len();
                (pts, year, format!("{n} tornado reports so far in {year} • average year {average:.0} tornadoes"))
            } else {
                let pts = rows.iter().filter(|r| r.date.year() == last_year && in_scope(r)).enumerate().map(|(i, r)| point(i, r)).collect::<Vec<_>>();
                let n = pts.len() as f64;
                let pct = if average > 0. { (n / average - 1.) * 100. } else { 0. };
                (pts, last_year, format!("{n:.0} in {last_year} • {:.0}% {} the {average:.0} average", pct.abs(), if pct >= 0. { "above" } else { "below" }))
            };
            let valid = format!("{year} vs {first_year}–{last_year} average");
            let mut sc = scene(s, c, "Rating", &reference::EF, &format!("Tornadoes vs average • {place}"), &valid, if s.period == "This year" { "This year: preliminary NWS reports • Average: SPC archive" } else { "SPC tornado archive, complete years" });
            sc.panels[0].headline = cut(label, 58);
            sc.panels[0].points = Some(list);
            let mut f = frame(&format!("Tornadoes vs average • {place}"), &valid, "Count compared with the long-term yearly average", "");
            f.scene = Some(sc);
            input(s, "NOAA Storm Prediction Center tornado archive", valid, vec![f])
        }
        "Tornado anniversary card" => {
            // On this date: the strongest tornado in the home state on today's month and day.
            let today = c.now.date_naive();
            let st = st.or_else(|| default_scope(s, &c.settings).states.first().and_then(|v| v.parse().ok()))?;
            // Today's date first; otherwise the strongest within a week either side ("this week in history").
            let gap = |d: chrono::NaiveDate| { let a = d.with_year(today.year()).map(|x| (x - today).num_days().abs()).unwrap_or(99); a.min(365 - a) };
            let pick = |days: i64| rows.iter().filter(|r| r.in_state(st) && gap(r.date) <= days).max_by(|a, b| a.mag.cmp(&b.mag).then(a.fatalities.cmp(&b.fatalities)).then(a.length_mi.total_cmp(&b.length_mi)));
            let best = pick(0).or_else(|| pick(7))?;
            let years_ago = today.year() - best.date.year();
            let county = best.counties.first().and_then(|f| crate::map::boundaries::counties_named().and_then(|all| all.iter().find(|x| &x.fips == f).map(|x| format!("{} County", x.name)))).unwrap_or_else(|| place.clone());
            let valid = format!("{} • {years_ago} years ago", best.date.format("%B %-d, %Y"));
            let mut f = frame("Tornado anniversary", &valid, &format!("On this date in {place}"), "");
            f.values = vec![
                Datum { label: "Date".into(), value: best.date.format("%B %-d, %Y").to_string() },
                Datum { label: "Rating".into(), value: rating(best) },
                Datum { label: "Where".into(), value: county },
                Datum { label: "Path length".into(), value: format!("{:.1} miles", best.length_mi) },
                Datum { label: "Deaths / injuries".into(), value: format!("{} / {}", best.fatalities, best.injuries) },
                Datum { label: "Years ago".into(), value: years_ago.to_string() },
            ];
            input(s, "NOAA Storm Prediction Center tornado archive", valid, vec![f])
        }
        "Year-to-date tornado tally map" if s.period == "This year" => {
            // Preliminary: NWS local storm reports since January 1 (several reports can describe
            // one tornado; the SPC archive confirms them after the year ends).
            let postal = st.and_then(|st| crate::winter::STATES.iter().find(|x| x.0.parse::<u8>().ok() == Some(st)).map(|x| x.1))?;
            let year = c.now.year();
            let jan1 = super::report_archive::month_start(year, 1)?;
            let reports = super::report_archive::reports_since(c.settings.home, jan1, c.now.timestamp())?;
            let list: Vec<_> = reports.iter().filter(|r| r.kind == "T" && r.county.trim_end().ends_with(&format!(", {postal}"))).collect();
            let valid = format!("{year} so far • preliminary reports");
            let mut sc = scene(s, c, "Rating", &reference::EF, &format!("{year} tornado reports • {place}"), &valid, "NWS tornado reports so far this year (preliminary; one tornado can have several reports)");
            sc.panels[0].headline = cut(if list.is_empty() { format!("No tornado reports yet in {year}") } else { format!("{} tornado reports in {year}", list.len()) }, 58);
            sc.panels[0].points = Some(list.iter().enumerate().map(|(i, r)| board::ReportPoint { id: format!("lsr-{i}"), lon: r.lon, lat: r.lat, label: cut(&r.city, 40), category: 6, value: None }).collect());
            let mut by_month = [0usize; 12];
            for r in &list {
                if let Some(d) = chrono::DateTime::from_timestamp(r.time, 0) { by_month[d.with_timezone(&chrono::Local).month0() as usize] += 1; }
            }
            sc.panels[0].summary_title = "By month".into();
            sc.panels[0].summary = Some(by_month.iter().enumerate().filter(|(_, n)| **n > 0).map(|(m, n)| (chrono::NaiveDate::from_ymd_opt(year, m as u32 + 1, 1).map(|d| d.format("%B").to_string()).unwrap_or_default(), n.to_string())).collect());
            let mut f = frame(&format!("{year} tornado reports • {place}"), &valid, "NWS local storm reports (IEM archive) • preliminary", "");
            f.scene = Some(sc);
            input(s, "NWS local storm reports via Iowa Environmental Mesonet", valid, vec![f])
        }
        "Year-to-date tornado tally map" if s.period == "Last year" => {
            let list: Vec<_> = rows.iter().filter(|r| r.date.year() == last_year && in_scope(r)).collect();
            if list.is_empty() { return None; }
            let mut by = [0usize; 7];
            for r in &list { by[ef(r.mag)] += 1; }
            let valid = format!("{last_year} • complete year");
            let mut sc = scene(s, c, "Rating", &reference::EF, &format!("{last_year} tornadoes • {place}"), &valid, "Every tornado of the year, where it started, by rating");
            sc.panels[0].headline = cut(format!("{} tornadoes in {last_year}", list.len()), 58);
            sc.panels[0].points = Some(list.iter().enumerate().map(|(i, r)| point(i, r)).collect());
            sc.panels[0].summary_title = "By rating".into();
            sc.panels[0].summary = Some(reference::EF.iter().enumerate().filter(|(i, _)| by[*i] > 0).map(|(i, (l, _))| (l.to_string(), by[i].to_string())).collect());
            let mut f = frame(&format!("{last_year} tornado tally • {place}"), &valid, "SPC tornado archive • complete year", "");
            f.scene = Some(sc);
            input(s, "NOAA Storm Prediction Center tornado archive", valid, vec![f])
        }
        _ => None,
    }
}

/// "Tornado confirmed" callout (CWXB-64): the active tornado warning nearest home whose text says
/// the tornado is observed or confirmed, with the storm's track for the next hour and the towns
/// ahead of it with arrival times. Nothing confirmed = "Data not available yet".
fn tornado_confirmed(s: Spec, c: &LiveCtx) -> Option<Input> {
    let home = (c.settings.home.lon, c.settings.home.lat);
    let confirmed = |a: &&crate::data::Alert| {
        let e = a.event.to_ascii_lowercase();
        let d = a.description.to_ascii_uppercase();
        e.contains("tornado") && e.contains("warning") && !a.message_type.eq_ignore_ascii_case("cancel")
            && (d.contains("TORNADO...OBSERVED") || d.contains("CONFIRMED TORNADO") || d.contains("TORNADO EMERGENCY") || d.contains("SOURCE...WEATHER SPOTTERS CONFIRMED") || d.contains("SOURCE...LAW ENFORCEMENT CONFIRMED") || d.contains("SOURCE...EMERGENCY MANAGEMENT CONFIRMED") || d.contains("SOURCE...PUBLIC CONFIRMED"))
    };
    let dist = |a: (f64, f64), b: (f64, f64)| { let k = ((a.1 + b.1) / 2.).to_radians().cos(); (((a.0 - b.0) * k).powi(2) + (a.1 - b.1).powi(2)).sqrt() * 69.0 };
    let warning = c.data.map_alerts.iter().chain(c.data.local_alerts.iter()).filter(confirmed).filter_map(|a| a.motion().map(|m| (a, m))).min_by(|x, y| dist((x.1.lon, x.1.lat), home).total_cmp(&dist((y.1.lon, y.1.lat), home)))?;
    let (alert, m) = warning;
    // One hour ahead along the warning's motion.
    let step = |minutes: f64| {
        let miles = m.speed_mph * minutes / 60.;
        let h = m.heading_deg.to_radians();
        let lat = m.lat + miles * h.cos() / 69.0;
        let lon = m.lon + miles * h.sin() / (69.0 * m.lat.to_radians().cos().max(0.2));
        [lon, lat]
    };
    let track: Vec<[f64; 2]> = (0..=6).map(|i| step(i as f64 * 10.)).collect();
    let mut ahead: Vec<(f64, crate::places::Place)> = alert.places_inside().into_iter().filter_map(|p| {
        // Minutes until the storm's track passes the town (projection onto the motion), ahead only.
        let h = m.heading_deg.to_radians();
        let dx = (p.lon - m.lon) * 69.0 * m.lat.to_radians().cos();
        let dy = (p.lat - m.lat) * 69.0;
        let along = dx * h.sin() + dy * h.cos();
        (along > 0. && m.speed_mph > 1.).then(|| (along / m.speed_mph * 60., p))
    }).collect();
    ahead.sort_by(|a, b| a.0.total_cmp(&b.0));
    ahead.truncate(7);
    if ahead.is_empty() {
        return None;
    }
    let valid = alert.expires.as_deref().and_then(|e| chrono::DateTime::parse_from_rfc3339(e).ok()).map(|e| format!("Until {}", e.with_timezone(&chrono::Local).format("%-I:%M %p"))).unwrap_or_else(|| "Now".into());
    let mut sc = scene(s, c, "Rating", &reference::EF, "Tornado confirmed", &valid, "NWS tornado warning • observed tornado");
    sc.panels[0].headline = cut(format!("Moving {} at {:.0} mph", compass(m.heading_deg), m.speed_mph), 58);
    let mut f = frame("Tornado confirmed", &valid, &cut(&alert.area_desc, 160), "");
    f.track = track;
    f.ahead = ahead.iter().enumerate().map(|(i, (min, p))| board::ReportPoint { id: format!("ahead-{i}"), lon: p.lon, lat: p.lat, label: cut(format!("{} • {:.0} min", p.name, min.max(1.)), 88), category: 6, value: Some(*min as f32) }).collect();
    // The map shows the warning area and the towns ahead.
    let mut zones = Vec::new();
    zones_from(&alert.polygons, 3, None, &mut zones);
    sc.panels[0].zones = Some(zones);
    sc.panels[0].points = Some(f.ahead.clone());
    f.values = vec![
        Datum { label: "Rating".into(), value: "Not yet rated (survey after the storm)".into() },
        Datum { label: "Peak wind".into(), value: "Not yet surveyed".into() },
        Datum { label: "Location".into(), value: cut(format!("Near {}", ahead.first().map(|x| x.1.name.clone()).unwrap_or_else(|| alert.area_desc.clone())), 80) },
    ];
    f.scene = Some(sc);
    input(s, "National Weather Service tornado warning", valid, vec![f])
}

fn compass(deg: f64) -> &'static str {
    const D: [&str; 8] = ["north", "northeast", "east", "southeast", "south", "southwest", "west", "northwest"];
    D[(((deg % 360.) + 360.) % 360. / 45.).round() as usize % 8]
}

/// WPC Winter Storm Severity Index map (CWXB-66): overall expected impact, Days 1-3.
fn wssi(s: Spec, c: &LiveCtx) -> Option<Input> {
    let i = winter_day(s.period)?;
    let legend = [("Winter weather area", "#9FC5E8"), ("Minor", "#FFE066"), ("Moderate", "#FFA347"), ("Major", "#F05050"), ("Extreme", "#B05CE6")];
    let b = scope_box(&default_scope(s, &c.settings));
    let mut zones = Vec::new();
    for a in &c.data.wssi[i] {
        let cat = (a.rank as usize).saturating_sub(1).min(legend.len() - 1);
        zones_from(&a.rings, cat, b, &mut zones);
    }
    let window = c.data.wssi_valid[i].trim();
    let valid = cut(if window.is_empty() { format!("Day {}", i + 1) } else { format!("Day {} • {window}", i + 1) }, 88);
    let mut sc = scene(s, c, "Expected winter storm impacts", &legend, "Winter Storm Severity Index", &valid, if zones.is_empty() { "No winter impacts expected in this area" } else { "WPC impact areas • overall severity" });
    let highest = zones.iter().map(|z| z.category).max();
    sc.panels[0].headline = cut(match highest { Some(k) => format!("Highest: {}", legend[k].0), None => "No winter impacts expected".into() }, 58);
    sc.panels[0].zones = Some(zones);
    let mut f = frame("Winter Storm Severity Index", &valid, "How much a winter storm may disrupt daily life (snow, ice, blowing snow, snow load)", "");
    f.scene = Some(sc);
    input(s, "NOAA Weather Prediction Center (WSSI)", valid, vec![f])
}

fn ero(s: Spec, c: &LiveCtx) -> Option<Input> {
    let i = match s.period { "Day 1" | "Today" => 0, "Day 2" | "Tomorrow" => 1, "Day 3" => 2, "Day 4" => 3, "Day 5" => 4, _ => return None };
    let mut legend = vec![("Below marginal", "#23435B"), ("Marginal", "#00CC00"), ("Slight", "#FFFF00"), ("Moderate", "#FF0000"), ("High", "#FF00FF")];
    if no_high_risk_period(s) {
        legend.pop();
    }
    let b = scope_box(&default_scope(s, &c.settings));
    let mut zones = Vec::new();
    for a in &c.data.ero[i] {
        let l = a.label.to_ascii_uppercase();
        let cat = ["MRGL", "SLGT", "MDT", "HIGH"].iter().position(|k| l.contains(k)).or_else(|| ["MARGINAL", "SLIGHT", "MODERATE", "HIGH"].iter().position(|k| l.contains(k))).map(|v| v + 1);
        let Some(cat) = cat.filter(|c| *c < legend.len()) else { continue };
        zones_from(&a.rings, cat, b, &mut zones);
    }
    let valid = format!("Day {} • issued by WPC", i + 1);
    let mut sc = scene(s, c, "Risk of flooding rain", &legend, "Excessive Rainfall Outlook", &valid, if zones.is_empty() { "No flooding rain risk outlined for this area" } else { "Official WPC risk areas" });
    sc.panels[0].zones = Some(zones);
    let mut f = frame("Flooding rain risk", &valid, "NOAA Weather Prediction Center Excessive Rainfall Outlook", "");
    f.scene = Some(sc);
    input(s, "NOAA Weather Prediction Center (wpc.ncep.noaa.gov)", valid, vec![f])
}

fn rivers(s: Spec, c: &LiveCtx) -> Option<Input> {
    let scope = default_scope(s, &c.settings);
    let b = scope_box(&scope)?;
    let legend: &[(&str, &str)] = &[("Below flood stage", "#37BE83"), ("Action stage", "#FFE066"), ("Minor flooding", "#FF8C32"), ("Moderate flooding", "#F05050"), ("Major flooding", "#BD258C"), ("No current reading", "#7A8A99")];
    let cat = |st: &str| match st { "action" => 1, "minor" => 2, "moderate" => 3, "major" => 4, "no_flooding" => 0, _ => 5 };
    let list: Vec<_> = c.data.rivers.iter().filter(|r| in_box(b, 0.3, r.lon, r.lat)).collect();
    if list.is_empty() {
        return None;
    }
    let valid = format!("Latest readings • {}", when(c.now));
    let mut sc = scene(s, c, "River gauge status", legend, "River levels", &valid, "NWS river gauges (NWPS) • stage in feet");
    sc.panels[0].points = Some(list.iter().map(|r| board::ReportPoint { id: r.lid.clone(), lon: r.lon, lat: r.lat, label: cut(format!("{} {}", r.location, r.observed.map(|v| format!("{v:.1} ft")).unwrap_or_default()), 88), category: cat(&r.status), value: None }).collect());
    let mut worst = list.clone();
    worst.sort_by_key(|r| std::cmp::Reverse(cat(&r.status) % 5));
    sc.panels[0].summary_title = "Gauges".into();
    sc.panels[0].summary = Some(worst.iter().take(7).map(|r| (cut(&r.location, 98), cut(r.observed.map(|v| format!("{v:.1} ft / flood {}", r.flood.map(|f| format!("{f:.0}")).unwrap_or("—".into()))).unwrap_or("No reading".into()), 38))).collect());
    let mut f = frame("River levels", &valid, "Stage compared with each gauge's flood stage", "ft");
    f.scene = Some(sc);
    input(s, "NWS National Water Prediction Service", valid, vec![f])
}

fn outages(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    let o = &c.data.outages;
    if o.updated == 0 {
        return None;
    }
    let all = crate::map::boundaries::counties_named()?;
    let scope = default_scope(s, &c.settings);
    let selected = board::selected(&all, &scope);
    let legend: &[(&str, &str)] = &[("None reported", "#37BE83"), ("Under 1%", "#B8E0C1"), ("1 to 4%", "#FFE066"), ("5 to 9%", "#FFBA42"), ("10 to 24%", "#F65336"), ("25%+", "#BD258C")];
    let valid = format!("Updated {}", when(local(o.updated)));
    let mut sc = scene(s, c, "Share of customers without power", legend, t, &valid, "Utility outage reports by county");
    let mut fill = std::collections::BTreeMap::new();
    let mut summary = Vec::new();
    for county in &o.counties {
        let Some(m) = selected.iter().find(|c| c.name.eq_ignore_ascii_case(county.name.trim_end_matches(" County"))) else { continue };
        let p = if county.served > 0 { county.out as f32 * 100. / county.served as f32 } else { 0. };
        let cat = if county.out == 0 { 0 } else { 1 + bin(p, &[1., 5., 10., 25.]) };
        fill.insert(m.fips.clone(), cat);
        let v = match t { "Restoration estimates" => if county.etr.is_empty() { "No estimate".into() } else { county.etr.clone() }, "Restoration progress" => format!("{} of peak {} restored", county.peak.saturating_sub(county.out), county.peak), _ => format!("{} out ({p:.1}%)", county.out) };
        summary.push((county.out, county.name.clone(), v));
    }
    summary.sort_by_key(|v| std::cmp::Reverse(v.0));
    if t == "Outages by utility" {
        sc.panels[0].summary_title = "By utility".into();
        sc.panels[0].summary = Some(o.utilities.iter().take(7).map(|(u, out, served)| (cut(u, 98), cut(format!("{out} of {served}"), 38))).collect());
    } else if t == "Critical facilities affected" {
        sc.panels[0].summary_title = "Facilities".into();
        sc.panels[0].summary = Some(o.facilities.iter().take(7).map(|f| (cut(&f.name, 98), cut(format!("{} • {}", f.kind, f.county), 38))).collect());
    } else {
        sc.panels[0].summary_title = "Counties".into();
        sc.panels[0].summary = Some(summary.iter().take(7).map(|(_, n, v)| (cut(n, 98), cut(v, 38))).collect());
    }
    sc.panels[0].headline = cut(format!("{} customers out", o.total_out), 58);
    sc.panels[0].counties = Some(fill);
    let mut f = frame(t, &valid, "Outage counts as reported by utilities", "customers");
    f.scene = Some(sc);
    input(s, "Utility outage reports", valid, vec![f])
}

fn outage_line(s: Spec, c: &LiveCtx) -> Option<Input> {
    let h = &c.data.outages.history;
    if h.len() < 2 {
        return None;
    }
    let pts: Vec<_> = h.iter().rev().take(96).rev().collect();
    let mut f = frame("Customers without power", format!("{} to {}", when(local(pts[0].0)), when(local(pts[pts.len() - 1].0))), "Customers out over time, as reported by utilities", "customers");
    f.series = vec![Series { name: "Customers out".into(), unit: "customers".into(), color: "#FFBA42".into(), labels: pts.iter().map(|(t, _)| local(*t).format("%a %-I %p").to_string()).collect(), values: pts.iter().map(|(_, v)| Some(*v as f32)).collect() }];
    input(s, "Utility outage reports", format!("Updated {}", when(local(c.data.outages.updated))), vec![f])
}

fn quake(s: Spec, c: &LiveCtx) -> Option<Input> {
    let (lat, lon) = (c.settings.home.lat, c.settings.home.lon);
    let dist = |q: &crate::quakes::Quake| { let k = 69.0; ((q.lat - lat).powi(2) + ((q.lon - lon) * lat.to_radians().cos()).powi(2)).sqrt() * k };
    let q = match s.scope { "National" => c.data.quakes.iter().max_by(|a, b| a.mag.total_cmp(&b.mag)), _ => c.data.quakes.iter().filter(|q| dist(q) < 500.).max_by_key(|q| q.time) }?;
    let at = when(local(q.time));
    let mut f = frame(format!("M{:.1} earthquake", q.mag), &at, "USGS earthquake catalogue • magnitude may be revised", "");
    f.values = vec![d("Magnitude", format!("{:.1}", q.mag)), d("Location", &q.place), d("Depth", format!("{:.0} km ({:.0} mi)", q.depth_km, q.depth_km * 0.621)), d("Time", &at), d("Distance from home", format!("{:.0} miles", dist(q))), d("Felt reports", q.felt.map(|v| v.to_string()).unwrap_or_else(|| "None yet".into()))];
    input(s, "USGS Earthquake Hazards Program", at, vec![f])
}

fn climate(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    let cl = &c.data.climate;
    let today = c.now.date_naive();
    if t == "Rain this month" {
        let v = cl.mtd_precip?;
        use chrono::Datelike;
        let normal = cl.normals.as_ref().and_then(|n| n.month_precip.get(today.month0() as usize).copied());
        let mut f = frame("Rain this month", format!("{} 1 to {}", today.format("%B"), today.format("%b %-d")), "Model analysis of rain since the 1st • Normal is the whole-month NOAA normal", "in");
        f.values = vec![d("So far this month", format!("{v:.2} in")), d("Normal for the month", normal.map(|n| format!("{n:.2} in")).unwrap_or_else(|| "Not available".into())), d("Location", area_name(c))];
        return input(s, "NOAA analysis and NCEI normals", format!("Updated {}", when(c.now)), vec![f]);
    }
    let n = cl.normals.as_ref()?;
    let station = if n.station.is_empty() { area_name(c) } else { n.station.clone() };
    let records = if n.records_station.is_empty() { station.clone() } else { n.records_station.clone() };
    let idx = crate::climate::DayNormals::index(today);
    let doy_date = |i: u32| chrono::NaiveDate::from_yo_opt(2025, i + 1).map(|d| d.format("%b %-d").to_string()).unwrap_or_default();
    let mut f = frame(t, today.format("%B %-d").to_string(), format!("Normals {} • {}", n.years, cut(&station, 100)), "°F");
    match t {
        "First 90 / last 90 / first freeze stats" | "Frost and freeze dates" => {
            let (last, first) = (n.last_freeze?, n.first_freeze?);
            if s.kind == Kind::Cards {
                f.values = vec![d("Median last spring freeze", doy_date(last)), d("Median first fall freeze", doy_date(first)), d("Growing season", n.growing_days.map(|v| format!("{v} days")).unwrap_or_default()), d("Station", &station)];
            } else {
                f.columns = ["Statistic", "Median date"].map(str::to_string).to_vec();
                f.rows = vec![vec!["Last spring freeze (32°F)".into(), doy_date(last)], vec!["First fall freeze (32°F)".into(), doy_date(first)], vec!["Growing season".into(), n.growing_days.map(|v| format!("{v} days")).unwrap_or_default()]];
            }
            f.valid = format!("Normals {}", n.years);
        }
        "Normal high / low through the year" => {
            f.columns = ["Month", "Normal high", "Normal low", "Normal precip"].map(str::to_string).to_vec();
            f.rows = [0u32, 2, 4, 6, 8, 10].iter().map(|m| { let date = chrono::NaiveDate::from_ymd_opt(2025, m + 1, 15).unwrap(); let i = crate::climate::DayNormals::index(date); vec![date.format("%B").to_string(), n.hi.get(i).map(|v| format!("{v:.0}°F")).unwrap_or_default(), n.lo.get(i).map(|v| format!("{v:.0}°F")).unwrap_or_default(), n.month_precip.get(*m as usize).map(|v| format!("{v:.2} in")).unwrap_or_default()] }).collect();
            f.valid = format!("Normals {}", n.years);
        }
        _ => {
            let hi = n.hi.get(idx).copied();
            let lo = n.lo.get(idx).copied();
            let rh = n.rec_hi.get(idx).copied();
            let rl = n.rec_lo.get(idx).copied();
            let cur = c.data.overview.as_ref().and_then(|o| o.current.temperature_f);
            f.columns = ["Item", "Value", "Year", "Station"].map(str::to_string).to_vec();
            f.rows = match t {
                "Record high" => vec![vec!["Record high".into(), rh.map(|v| format!("{:.0}°F", v.0)).unwrap_or_default(), rh.map(|v| v.1.to_string()).unwrap_or_default(), cut(&records, 170)], vec!["Normal high".into(), hi.map(|v| format!("{v:.0}°F")).unwrap_or_default(), n.years.clone(), cut(&station, 170)]],
                "Record low" => vec![vec!["Record low".into(), rl.map(|v| format!("{:.0}°F", v.0)).unwrap_or_default(), rl.map(|v| v.1.to_string()).unwrap_or_default(), cut(&records, 170)], vec!["Normal low".into(), lo.map(|v| format!("{v:.0}°F")).unwrap_or_default(), n.years.clone(), cut(&station, 170)]],
                _ => vec![vec!["Normal high".into(), hi.map(|v| format!("{v:.0}°F")).unwrap_or_default(), n.years.clone(), cut(&station, 170)], vec!["Normal low".into(), lo.map(|v| format!("{v:.0}°F")).unwrap_or_default(), n.years.clone(), cut(&station, 170)], vec!["Record high".into(), rh.map(|v| format!("{:.0}°F", v.0)).unwrap_or_default(), rh.map(|v| v.1.to_string()).unwrap_or_default(), cut(&records, 170)], vec!["Record low".into(), rl.map(|v| format!("{:.0}°F", v.0)).unwrap_or_default(), rl.map(|v| v.1.to_string()).unwrap_or_default(), cut(&records, 170)], vec!["Now".into(), cur.map(|v| format!("{v:.0}°F")).unwrap_or_default(), today.format("%Y").to_string(), "Latest observation".into()]],
            };
            if f.rows.iter().all(|r| r[1].is_empty()) {
                return None;
            }
        }
    }
    let src = if n.source.is_empty() { "NOAA NCEI normals".to_string() } else { n.source.clone() };
    input(s, src, format!("Normals {}", n.years), vec![f])
}

fn astro(s: Spec, c: &LiveCtx) -> Option<Input> {
    use chrono::Datelike;
    let t = base_title(s.title);
    let (lat, lon) = (c.settings.home.lat, c.settings.home.lon);
    let today = c.now.date_naive();
    let tm = |v: chrono::DateTime<chrono::Local>| v.format("%-I:%M %p").to_string();
    let (rise, set) = crate::astro::sun_times(today, lat, lon)?;
    let len = crate::astro::daylight_minutes(today, lat, lon)?;
    let (age, illum) = crate::astro::moon(c.now.with_timezone(&chrono::Utc));
    let phase = crate::astro::moon_phase_name(age);
    let (full, new) = crate::astro::next_full_and_new(c.now.with_timezone(&chrono::Utc));
    let mut f = frame(format!("{} • {t}", area_name(c)), today.format("%A, %B %-d").to_string(), "Times for the home location", "");
    match t {
        "Sunrise and sunset week" => {
            f.columns = ["Day", "Sunrise", "Sunset", "Daylight"].map(str::to_string).to_vec();
            f.rows = (0..7).filter_map(|i| { let day = today + chrono::Duration::days(i); let (r, s) = crate::astro::sun_times(day, lat, lon)?; Some(vec![day.format("%a %b %-d").to_string(), tm(r), tm(s), crate::astro::duration_text((s - r).num_minutes())]) }).collect();
            f.valid = format!("{} to {}", today.format("%b %-d"), (today + chrono::Duration::days(6)).format("%b %-d"));
        }
        "Daylight gained / lost" => {
            let y = crate::astro::daylight_minutes(today - chrono::Duration::days(1), lat, lon)?;
            let w = crate::astro::daylight_minutes(today - chrono::Duration::days(7), lat, lon)?;
            f.values = vec![d("Daylight today", crate::astro::duration_text(len)), d("Since yesterday", format!("{:+} min", len - y)), d("Since a week ago", format!("{:+} min", len - w)), d("Sunrise", tm(rise)), d("Sunset", tm(set))];
        }
        "Golden hour" => {
            f.values = vec![d("Morning golden hour", format!("{} to {}", tm(rise), tm(rise + chrono::Duration::minutes(60)))), d("Evening golden hour", format!("{} to {}", tm(set - chrono::Duration::minutes(60)), tm(set))), d("Sunrise", tm(rise)), d("Sunset", tm(set))];
            f.note = "Approximate: the hour after sunrise and before sunset • Clouds affect the light".into();
        }
        "Full moon name" => {
            const NAMES: [&str; 12] = ["Wolf Moon", "Snow Moon", "Worm Moon", "Pink Moon", "Flower Moon", "Strawberry Moon", "Buck Moon", "Sturgeon Moon", "Harvest Moon", "Hunter's Moon", "Beaver Moon", "Cold Moon"];
            f.values = vec![d("Next full moon", full.format("%A, %B %-d").to_string()), d("Traditional name", NAMES[full.month0() as usize]), d("Moon now", format!("{phase} • {:.0}% lit", illum * 100.))];
            f.note = "Traditional North American full moon names (Old Farmer's Almanac usage)".into();
        }
        "Daylight saving time" => {
            let nth_sunday = |y: i32, m: u32, n: u32| { let first = chrono::NaiveDate::from_ymd_opt(y, m, 1).unwrap(); let off = (7 - first.weekday().num_days_from_sunday()) % 7; first + chrono::Duration::days((off + 7 * (n - 1)) as i64) };
            let y = today.year();
            let mut next: Vec<(chrono::NaiveDate, &str)> = vec![(nth_sunday(y, 3, 2), "Clocks spring forward 1 hour (2 AM)"), (nth_sunday(y, 11, 1), "Clocks fall back 1 hour (2 AM)"), (nth_sunday(y + 1, 3, 2), "Clocks spring forward 1 hour (2 AM)")];
            next.retain(|(d, _)| *d >= today);
            let (date, what) = next.first()?;
            f.values = vec![d("Next change", date.format("%A, %B %-d, %Y").to_string()), d("What happens", *what), d("Days away", ((*date - today).num_days()).to_string())];
            f.note = "US federal rule: second Sunday in March, first Sunday in November".into();
        }
        "Solstice / equinox" => {
            // NOAA/USNO dates (UTC) for 2026-2027.
            const EVENTS: [(i32, u32, u32, &str); 8] = [(2026, 3, 20, "Spring (March) equinox"), (2026, 6, 21, "Summer (June) solstice"), (2026, 9, 23, "Fall (September) equinox"), (2026, 12, 21, "Winter (December) solstice"), (2027, 3, 20, "Spring (March) equinox"), (2027, 6, 21, "Summer (June) solstice"), (2027, 9, 23, "Fall (September) equinox"), (2027, 12, 22, "Winter (December) solstice")];
            let (y, m, dd, what) = EVENTS.iter().find(|(y, m, dd, _)| chrono::NaiveDate::from_ymd_opt(*y, *m, *dd).is_some_and(|x| x >= today))?;
            let date = chrono::NaiveDate::from_ymd_opt(*y, *m, *dd)?;
            f.values = vec![d("Next", *what), d("Date", date.format("%A, %B %-d, %Y").to_string()), d("Days away", (date - today).num_days().to_string()), d("Daylight today", crate::astro::duration_text(len))];
            f.note = "Dates from the US Naval Observatory".into();
        }
        "Night sky tonight" | "Stargazing forecast" => {
            let sky: Option<f32> = c.data.home_hourly.iter().filter(|h| !h.is_day && h.t > c.now.timestamp()).take(6).map(|h| if h.short.to_ascii_lowercase().contains("clear") { 1. } else if h.short.to_ascii_lowercase().contains("partly") { 0.5 } else { 0. }).reduce(|a, b| a + b);
            f.values = vec![d("Sunset", tm(set)), d("Moon", format!("{phase} • {:.0}% lit", illum * 100.)), d("Tonight's sky", c.data.home_hourly.iter().find(|h| !h.is_day && h.t > c.now.timestamp()).map(|h| h.short.clone()).unwrap_or_else(|| "Forecast not available".into())), d("Stargazing", match sky { Some(v) if v >= 4. && illum < 0.5 => "Good: mostly clear and a dim moon", Some(v) if v >= 3. => "Fair: some clear spells", Some(_) => "Poor: clouds likely", None => "Forecast not available" })];
        }
        _ => {
            f.values = vec![d("Sunrise", tm(rise)), d("Sunset", tm(set)), d("Daylight", crate::astro::duration_text(len)), d("Moon", phase), d("Moon lit", format!("{:.0}%", illum * 100.)), d("Next full moon", full.format("%b %-d").to_string())];
            let _ = new;
        }
    }
    input(s, "Astronomical calculation for the home location", format!("Calculated {}", when(c.now)), vec![f])
}

fn moon_calendar(s: Spec, c: &LiveCtx) -> Option<Input> {
    use chrono::Datelike;
    let today = c.now.date_naive();
    let first = today.with_day(1)?;
    let next = if first.month() == 12 { chrono::NaiveDate::from_ymd_opt(first.year() + 1, 1, 1)? } else { chrono::NaiveDate::from_ymd_opt(first.year(), first.month() + 1, 1)? };
    let days = (next - first).num_days() as u8;
    let mut f = frame(format!("Moon phases • {}", first.format("%B %Y")), first.format("%B %Y").to_string(), "Moon at local noon each day", "");
    f.first_weekday = first.weekday().num_days_from_sunday() as u8;
    f.days = (1..=days).map(|day| { let date = first.with_day(day as u32).unwrap(); let at = date.and_hms_opt(17, 0, 0).unwrap().and_utc(); let (age, _) = crate::astro::moon(at); MoonDay { day, phase: Some((age / 29.530_588_853) as f32), label: crate::astro::moon_phase_name(age).into() } }).collect();
    input(s, "Astronomical calculation", format!("Calculated {}", when(c.now)), vec![f])
}

fn tropical(s: Spec, c: &LiveCtx) -> Option<Input> {
    let tr = &c.data.hazards.tropical;
    let at = when(c.now);
    let mut f;
    if tr.storm.trim().is_empty() || tr.points.is_empty() {
        f = frame("No active storm tracked", format!("Checked {at}"), "No storm in the NHC advisory feed the app follows", "");
        f.values = vec![d("Status", "No active tropical storm or hurricane advisories"), d("Checked", &at)];
    } else {
        let p = &tr.points[0];
        f = frame(&tr.storm, &at, "Latest NHC advisory position • Check nhc.noaa.gov for the full forecast", "mph");
        f.values = vec![d("Storm", &tr.storm), d("Position", format!("{:.1}°N {:.1}°W", p.lat, -p.lon)), d("Maximum wind", format!("{:.0} mph", p.wind_mph)), d("Category", &p.category), d("Forecast points", tr.points.len().to_string())];
    }
    input(s, "NOAA National Hurricane Center", at, vec![f])
}

fn season_names(s: Spec) -> Option<Input> {
    // WMO Atlantic list for 2026 (the 2020 list with Laura replaced by Leah).
    const NAMES: [&str; 21] = ["Arthur", "Bertha", "Cristobal", "Dolly", "Edouard", "Fay", "Gonzalo", "Hanna", "Isaias", "Josephine", "Kyle", "Leah", "Marco", "Nana", "Omar", "Paulette", "Rene", "Sally", "Teddy", "Vicky", "Wilfred"];
    let mut f = frame("2026 Atlantic hurricane names", "2026 season", "World Meteorological Organization list, used in order as storms are named", "");
    f.columns = ["Names", "", ""].map(str::to_string).to_vec();
    f.columns = vec!["A to F".into(), "G to M".into(), "N to W".into()];
    f.rows = (0..7).map(|i| vec![NAMES[i].into(), NAMES[i + 7].into(), NAMES[i + 14].into()]).collect();
    input(s, "NOAA National Hurricane Center / WMO", "2026 season", vec![f])
}

fn closings(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    let cat = match t { "Business closings" => "business", "Government closings" => "government", "Event cancellations" => "events", _ => "schools" };
    let list: Vec<_> = c.data.community.closings.iter().filter(|x| if cat == "schools" { x.category.is_empty() || x.category == "schools" } else { x.category == cat }).collect();
    let at = if c.data.community.updated > 0 { when(local(c.data.community.updated)) } else { when(c.now) };
    let mut f = frame(t, format!("As of {at}"), "Entered by the station from official notices", "");
    if s.kind == Kind::Cards {
        if list.is_empty() {
            f.values = vec![d("Status", "No cancellations reported"), d("As of", &at)];
        } else {
            f.values = list.iter().take(6).map(|x| d(&x.name, &x.status)).collect();
        }
    } else {
        f.columns = vec!["Name".into(), "Status".into()];
        f.rows = if list.is_empty() { vec![vec!["None reported".into(), String::new()]] } else { list.iter().take(8).map(|x| vec![cut(&x.name, 170), cut(&x.status, 170)]).collect() };
    }
    input(s, "Station community board", at, vec![f])
}

fn centers(s: Spec, c: &LiveCtx) -> Option<Input> {
    let list = &c.data.community.centers;
    let at = if c.data.community.updated > 0 { when(local(c.data.community.updated)) } else { when(c.now) };
    if s.kind == Kind::Map {
        return None;
    }
    let mut f = frame(base_title(s.title), format!("As of {at}"), "Entered by the station from official notices", "");
    if list.is_empty() {
        f.values = vec![d("Status", "None listed right now"), d("As of", &at)];
    } else {
        f.values = list.iter().take(6).map(|x| d(&format!("{} ({})", x.name, x.kind), format!("{} • {}", x.address, x.hours))).collect();
    }
    input(s, "Station community board", at, vec![f])
}

fn drought(s: Spec, c: &LiveCtx) -> Option<Input> {
    let h = &c.data.hazards;
    let legend: &[(&str, &str)] = &[("D0 Abnormally dry", "#FFFF00"), ("D1 Moderate drought", "#FCD37F"), ("D2 Severe drought", "#FFAA00"), ("D3 Extreme drought", "#E60000"), ("D4 Exceptional drought", "#730000")];
    let b = scope_box(&default_scope(s, &c.settings));
    let mut zones = Vec::new();
    for sh in &h.drought {
        let cat = (sh.value.round() as i64).clamp(0, 4) as usize;
        zones_from(&sh.rings, cat, b, &mut zones);
    }
    let valid = format!("Valid {}", crate::hazards::drought_valid_date(c.now.date_naive()).format("%b %-d, %Y"));
    let mut sc = scene(s, c, "Drought category", legend, "US Drought Monitor", &valid, if zones.is_empty() { "No drought or dryness in this area" } else { "Weekly map from the National Drought Mitigation Center, USDA and NOAA" });
    sc.panels[0].zones = Some(zones);
    let mut f = frame("US Drought Monitor", &valid, "Updated every Thursday, valid the Tuesday before", "");
    f.scene = Some(sc);
    input(s, "US Drought Monitor (droughtmonitor.unl.edu)", valid, vec![f])
}

fn fires(s: Spec, c: &LiveCtx) -> Option<Input> {
    let b = scope_box(&default_scope(s, &c.settings));
    let mut zones = Vec::new();
    let mut points = Vec::new();
    for (i, w) in c.data.hazards.wildfires.iter().enumerate() {
        zones_from(&w.rings, 0, b, &mut zones);
        if let Some(&(x, y)) = w.rings.first().and_then(|r| r.first()) {
            if b.is_none_or(|b| in_box(b, 0., x, y)) {
                points.push(board::ReportPoint { id: format!("fire:{i}"), lon: x, lat: y, label: cut(&w.label, 88), category: 0, value: None });
            }
        }
    }
    let valid = format!("As of {}", when(c.now));
    let mut sc = scene(s, c, "Active wildfire", &[("Wildfire perimeter", "#F65336")], "Active wildfires", &valid, if zones.is_empty() { "No active wildfire perimeters in this area" } else { "Reported fire perimeters" });
    sc.panels[0].zones = Some(zones);
    sc.panels[0].points = Some(points.into_iter().take(40).collect());
    let mut f = frame("Active wildfires", &valid, "Perimeters as reported by fire agencies (NIFC)", "");
    f.scene = Some(sc);
    input(s, "National Interagency Fire Center", valid, vec![f])
}

/// SPC fire weather Day 3 or Days 4-8 (probability outlooks): critical wind / low humidity at 40%
/// and 70%, and dry thunderstorms. Days 4-8 overlays all five days; the headline names the day
/// with the highest chance, or SPC's own note when nothing is outlined.
fn fire_outlook_days(s: Spec, c: &LiveCtx) -> Option<Input> {
    let want: &[u8] = if s.period == "Day 3" { &[3] } else { &[4, 5, 6, 7, 8] };
    let days: Vec<_> = c.data.hazards.fire_days.iter().filter(|(d, _)| want.contains(d)).collect();
    if days.is_empty() {
        return None;
    }
    let legend: &[(&str, &str)] = &[("Wind / low humidity 40%", "#FFB366"), ("Wind / low humidity 70%", "#FF3333"), ("Dry thunderstorms", "#B97A57")];
    let b = scope_box(&default_scope(s, &c.settings));
    let mut zones = Vec::new();
    let mut best: Option<(f32, u8, String)> = None;
    let mut note = String::new();
    for (day, shapes) in &days {
        for sh in shapes {
            // SPC sends "Probability Too Low" as a CONUS-wide polygon with value 0: a note, not an area.
            if sh.rings.is_empty() || sh.value <= 0. {
                if note.is_empty() && !sh.label.trim().is_empty() {
                    note = sh.label.trim().to_string();
                }
                continue;
            }
            let cat = if sh.label.starts_with("Dry") { 2 } else if sh.value >= 70. { 1 } else { 0 };
            let before = zones.len();
            zones_from(&sh.rings, cat, b, &mut zones);
            if zones.len() > before && best.as_ref().is_none_or(|(v, _, _)| sh.value > *v) {
                best = Some((sh.value, *day, sh.label.clone()));
            }
        }
    }
    let day_name = |d: u8| (c.now + chrono::Duration::days(d as i64 - 1)).format("%a %b %-d").to_string();
    let valid = if want.len() == 1 { format!("Day 3 • {}", day_name(3)) } else { format!("{} to {}", day_name(4), day_name(8)) };
    let title = if want.len() == 1 { "SPC fire weather outlook, day 3" } else { "SPC fire weather outlook, days 4-8" };
    let mut sc = scene(s, c, "Chance of critical fire weather", legend, title, &valid, if zones.is_empty() { "No fire weather area outlined for this area" } else { "Official SPC outlook areas" });
    sc.panels[0].headline = cut(match best {
        Some((_, d, label)) => format!("Highest: {label} on {}", day_name(d)),
        None if !note.is_empty() => {
            let mut n = note.to_lowercase();
            if let Some(f) = n.get_mut(0..1) {
                f.make_ascii_uppercase();
            }
            n
        }
        None => "No fire weather area outlined".into(),
    }, 58);
    sc.panels[0].zones = Some(zones);
    let mut f = frame("Fire weather outlook", &valid, "NOAA Storm Prediction Center fire weather outlook • Issued once a day", "%");
    f.scene = Some(sc);
    input(s, "NOAA Storm Prediction Center", valid, vec![f])
}

fn winter_day(period: &str) -> Option<usize> {
    match period { "Today" | "Day 1" => Some(0), "Tomorrow" | "Day 2" => Some(1), "Day 3" => Some(2), _ => None }
}

/// WPC winter weather probabilities (PWPF) for Today, Tomorrow or Day 3. "Probability of
/// 1 / 4 / 6 / 8 inches" shows the chance of 4 inches or more (WPC's map service publishes 4, 8
/// and 12 inches); "Winter weather probabilities" adds the chance of a quarter inch of ice.
fn winter_prob(s: Spec, c: &LiveCtx) -> Option<Input> {
    let t = base_title(s.title);
    let day = winter_day(s.period)?;
    let layers = &c.data.winter_prob[day];
    let snow_only = t == "Probability of 1 / 4 / 6 / 8 inches";
    let mut legend: Vec<(&str, &str)> = vec![("10-39%", "#9EC9FF"), ("40-69%", "#4A7BD0"), ("70-100%", "#7A2BB5")];
    if !snow_only {
        legend = vec![("Snow 4 in+: 10-39%", "#9EC9FF"), ("Snow 4 in+: 40-69%", "#4A7BD0"), ("Snow 4 in+: 70%+", "#7A2BB5"), ("Ice 0.25 in+: 10%+", "#FF66CC")];
    }
    let b = scope_box(&default_scope(s, &c.settings));
    let mut zones = Vec::new();
    let mut best = 0;
    for a in &layers[0] {
        let before = zones.len();
        zones_from(&a.rings, (a.rank.clamp(1, 3) - 1) as usize, b, &mut zones);
        if zones.len() > before {
            best = best.max(a.rank);
        }
    }
    let mut ice = false;
    if !snow_only {
        for a in &layers[3] {
            let before = zones.len();
            zones_from(&a.rings, 3, b, &mut zones);
            ice |= zones.len() > before;
        }
    }
    // WPC days run 00Z to 00Z (7 PM to 7 PM Eastern).
    let valid = format!("{} • WPC 24-hour period (00Z to 00Z)", s.period);
    let legend_title = if snow_only { "Snow >= 4 in • chance".to_string() } else { "Chance of 4 in+ snow or 0.25 in+ ice".to_string() };
    let title = if snow_only { "Chance of 4 inches of snow or more" } else { "WPC winter weather probabilities" };
    let mut sc = scene(s, c, &legend_title, &legend, title, &valid, if zones.is_empty() { "No winter chances outlined for this area" } else { "Official WPC probability areas" });
    sc.panels[0].headline = cut(match (best, ice) {
        (0, false) => "Under a 10% chance of 4 inches".to_string(),
        (0, true) => "Ice possible; under 10% chance of 4 in snow".to_string(),
        (r, i) => format!("Up to {} chance of 4 in+{}", ["10-39%", "40-69%", "70%+"][(r.clamp(1, 3) - 1) as usize], if i { ", ice possible" } else { "" }),
    }, 58);
    sc.panels[0].zones = Some(zones);
    let mut f = frame(title, &valid, "NOAA Weather Prediction Center probabilistic winter precipitation forecast", "%");
    if snow_only {
        f.snow_threshold_in = 4;
    }
    f.scene = Some(sc);
    input(s, "NOAA Weather Prediction Center (wpc.ncep.noaa.gov)", valid, vec![f])
}

fn fire_outlook(s: Spec, c: &LiveCtx) -> Option<Input> {
    if matches!(s.period, "Day 3" | "Days 4-8") {
        return fire_outlook_days(s, c);
    }
    if !matches!(s.period, "Day 1" | "Today") {
        return None;
    }
    let legend: &[(&str, &str)] = &[("Elevated", "#FFB366"), ("Critical", "#FF3333"), ("Extremely critical", "#FF00FF")];
    let b = scope_box(&default_scope(s, &c.settings));
    let mut zones = Vec::new();
    for sh in &c.data.hazards.fire_outlook {
        let l = sh.label.to_ascii_uppercase();
        // Notes such as "No Areas" or "Too Low" are not risk areas.
        if l.contains("TOO LOW") || l.contains("NO AREA") {
            continue;
        }
        let cat = if l.contains("EXTR") { 2 } else if l.contains("CRIT") { 1 } else { 0 };
        zones_from(&sh.rings, cat, b, &mut zones);
    }
    let valid = format!("Day 1 • {}", when(c.now));
    let mut sc = scene(s, c, "Fire weather risk", legend, "SPC fire weather outlook", &valid, if zones.is_empty() { "No fire weather risk outlined in this area" } else { "Official SPC outlook areas" });
    sc.panels[0].zones = Some(zones);
    let mut f = frame("Fire weather outlook", &valid, "NOAA Storm Prediction Center fire weather outlook", "");
    f.scene = Some(sc);
    input(s, "NOAA Storm Prediction Center", valid, vec![f])
}

fn lightning(s: Spec, c: &LiveCtx) -> Option<Input> {
    let b = scope_box(&default_scope(s, &c.settings))?;
    let now_ms = c.now.timestamp_millis();
    let window = match s.period { "Past 24 hours" => 24 * 60, "Past hour" | "Past 1 hour" => 60, _ => 15 };
    let strikes: Vec<_> = c.data.lightning.iter().filter(|x| in_box(b, 0., x.lon, x.lat) && now_ms - x.time_ms <= window * 60_000).collect();
    let legend: &[(&str, &str)] = &[("Past 5 minutes", "#FFF066"), ("5 to 10 minutes", "#FFA640"), ("10 to 15 minutes", "#FF5544"), ("Older", "#B05030")];
    let valid = format!("Strikes to {}", when(c.now));
    let mut sc = scene(s, c, "Strike age • minutes", legend, "Lightning", &valid, if strikes.is_empty() { "No strikes detected in this area" } else { "Detected strikes; not every strike is detected" });
    sc.panels[0].headline = cut(format!("{} strikes", strikes.len()), 58);
    sc.panels[0].points = Some(strikes.iter().take(3000).enumerate().map(|(i, x)| { let age = (now_ms - x.time_ms) / 60_000; board::ReportPoint { id: format!("l{i}:{}", x.time_ms), lon: x.lon, lat: x.lat, label: String::new(), category: (age / 5).clamp(0, 3) as usize, value: None } }).collect());
    let mut f = frame("Lightning", &valid, "Strike locations from the lightning feed", "");
    f.scene = Some(sc);
    input(s, "Lightning detection feed", valid, vec![f])
}

fn meso(s: Spec, c: &LiveCtx) -> Option<Input> {
    let b = scope_box(&default_scope(s, &c.settings));
    let mut zones = Vec::new();
    let mut names = Vec::new();
    for m in &c.data.mesoscale {
        let before = zones.len();
        zones_from(&m.rings, 0, b, &mut zones);
        if zones.len() > before {
            names.push(m.name.clone());
        }
    }
    let valid = format!("Active as of {}", when(c.now));
    let mut sc = scene(s, c, "SPC mesoscale discussion", &[("Discussion area", "#3399FF")], "Mesoscale discussions", &valid, if zones.is_empty() { "No active mesoscale discussions in this area" } else { "Areas SPC forecasters are watching closely" });
    sc.panels[0].zones = Some(zones);
    sc.panels[0].summary_title = "Active".into();
    sc.panels[0].summary = Some(names.iter().take(7).map(|n| (cut(n, 98), String::new())).collect());
    let mut f = frame("Mesoscale discussions", &valid, "NOAA Storm Prediction Center", "");
    f.scene = Some(sc);
    input(s, "NOAA Storm Prediction Center", valid, vec![f])
}

include!("catalog_live_text.rs");
include!("catalog_live_images.rs");
include!("catalog_live_cold.rs");
include!("catalog_live_mrms.rs");
include!("catalog_live_aq.rs");
include!("catalog_live_ndfd.rs");

/// Winter advisories and winter warnings now, as two county maps with one shared legend.
fn adv_warn(s: Spec, c: &LiveCtx) -> Option<Input> {
    const ADVISORIES: [&str; 4] = ["Winter Weather Advisory", "Cold Weather Advisory", "Freezing Fog Advisory", "Wind Chill Advisory"];
    const WARNINGS: [&str; 4] = ["Winter Storm Warning", "Ice Storm Warning", "Blizzard Warning", "Extreme Cold Warning"];
    let alerts = alerts_for(s, c);
    let legend: &[(&str, &str)] = &[("Not in effect", "#3C5A78"), ("Advisory in effect", "#7B68EE"), ("Warning in effect", "#FF69B4")];
    let valid = format!("Active as of {}", when(c.now));
    let mut frames = Vec::new();
    for (i, (title, list)) in [("Winter advisories", &ADVISORIES[..]), ("Winter warnings", &WARNINGS[..])].into_iter().enumerate() {
        let mut sc = scene(s, c, "Active NWS winter alerts by county", legend, title, &valid, if i == 0 { "Winter weather, cold weather and freezing fog advisories" } else { "Winter storm, ice storm, blizzard and extreme cold warnings" });
        let all = crate::map::boundaries::counties_named()?;
        let mut counties: std::collections::BTreeMap<String, usize> = board::selected(&all, &sc.scope).iter().map(|c| (c.fips.clone(), 0)).collect();
        let mut names = Vec::new();
        for a in alerts.iter().filter(|a| list.iter().any(|e| a.event.eq_ignore_ascii_case(e))) {
            for f in &a.fips {
                if let Some(v) = counties.get_mut(f) {
                    *v = i + 1;
                }
            }
            if !names.contains(&a.event) {
                names.push(a.event.clone());
            }
        }
        sc.panels[0].headline = cut(if names.is_empty() { "None in effect".to_string() } else { names.join(", ") }, 58);
        sc.panels[0].counties = Some(counties);
        let mut f = frame(title, &valid, "County areas from active NWS alerts", "");
        f.scene = Some(sc);
        frames.push(f);
    }
    input(s, "NWS alerts (api.weather.gov)", valid, frames)
}

/// Snow day odds for tomorrow morning (a light-hearted station estimate): overnight snow, ice and
/// the coldest wind chill from 6 PM to 8 AM at each town, from the NOAA model grid.
fn snow_day(s: Spec, c: &LiveCtx) -> Option<Input> {
    use chrono::TimeZone;
    use crate::grid::Var;
    let g = c.data.grid.as_ref()?;
    let today = c.now.date_naive();
    let at = |d: chrono::NaiveDate, h: u32| chrono::Local.from_local_datetime(&d.and_hms_opt(h, 0, 0)?).earliest().map(|t| t.timestamp());
    let start = at(today, 18)?.max(c.now.timestamp());
    let end = at(today + chrono::Duration::days(1), 8)?;
    let (t0, t1) = (grid_tf(g, start)?, grid_tf(g, end)?);
    let steps: Vec<f32> = { let n = ((t1 - t0).ceil() as usize).max(1); (0..=n).map(|i| (t0 + i as f32).min(t1)).collect() };
    let score = |lat: f64, lon: f64| -> Option<(usize, f32, f32, f32)> {
        if lon < g.west || lon > g.east || lat < g.south || lat > g.north {
            return None;
        }
        let snow = (g.sample(Var::SnowAcc, t1, lat, lon)? - g.sample(Var::SnowAcc, t0, lat, lon)?).max(0.);
        let ice: f32 = steps.iter().filter_map(|tf| match g.precip(*tf, lat, lon) { Some((rate, crate::grid::PrecipKind::Mix)) => Some(rate), _ => None }).sum();
        let chill = steps.iter().filter_map(|tf| Some(feels_like(g.sample(Var::Temp, *tf, lat, lon)?, g.sample(Var::Wind, *tf, lat, lon).unwrap_or(0.), None))).reduce(f32::min)?;
        let level = if snow >= 4. || ice >= 0.25 { 3 } else if snow >= 2. || ice >= 0.1 || chill <= -20. { 2 } else if snow >= 0.5 || ice >= 0.01 || chill <= -10. { 1 } else { 0 };
        Some((level, snow, ice, chill))
    };
    const WORDS: [&str; 4] = ["Unlikely", "Delay possible", "Good chance", "Likely"];
    let legend: &[(&str, &str)] = &[("Unlikely", "#3C5A78"), ("Delay possible", "#7BD6CB"), ("Good chance", "#FFBA42"), ("Likely", "#F65336")];
    let valid = format!("Tonight 6 PM to {} 8 AM", (today + chrono::Duration::days(1)).format("%a"));
    let mut sc = scene(s, c, "Snow day odds • station estimate", legend, "Snow day odds", &valid, "For fun • Overnight snow, ice and wind chill from NOAA model data • Schools decide");
    let all = crate::map::boundaries::counties_named()?;
    let counties = board::selected(&all, &sc.scope);
    let mut fill = std::collections::BTreeMap::new();
    for county in &counties {
        let (lon, lat) = board::centre(county);
        fill.insert(county.fips.clone(), score(lat, lon)?.0);
    }
    let mut points = Vec::new();
    let mut summary = Vec::new();
    for town in towns(&sc.scope, 8) {
        let Some((level, snow, ice, chill)) = score(town.lat, town.lon) else { continue };
        points.push(board::ReportPoint { id: format!("town:{}:{}", town.name, town.lon.to_bits()), lon: town.lon, lat: town.lat, label: cut(format!("{} {}", town.name, WORDS[level]), 88), category: level, value: None });
        summary.push((level, town.name.clone(), format!("{snow:.1} in snow • {ice:.2} in ice • {chill:.0}°F")));
    }
    summary.sort_by_key(|v| std::cmp::Reverse(v.0));
    let top = summary.first().map(|v| v.0).or(fill.values().copied().max()).unwrap_or(0);
    sc.panels[0].headline = cut(format!("Snow day: {}", WORDS[top]), 58);
    sc.panels[0].counties = Some(fill);
    sc.panels[0].points = Some(points);
    sc.panels[0].summary_title = "Towns".into();
    sc.panels[0].summary = Some(summary.into_iter().take(7).map(|(_, n, v)| (cut(n, 98), cut(v, 38))).collect());
    let mut f = frame("Snow day odds", &valid, "Light-hearted estimate, not a school announcement • Check your district", "");
    f.scene = Some(sc);
    input(s, format!("Station estimate from NOAA {} model data", g.model.label()), format!("Run of {}", when(local(g.fetched_at))), vec![f])
}

/// A catalog graphic's payload as table rows (Data as CSV export).
pub(super) fn table(template: &str, raw: &str) -> Option<Vec<Vec<String>>> {
    let s = *SPECS.iter().find(|s| s.key == template)?;
    let p = if raw.starts_with("live:") { live_resolve(s, raw)? } else { checked(s, raw)? };
    let mut rows = vec![vec!["Source".to_string(), p.source.clone()], vec!["Issued".to_string(), p.issued.clone()]];
    for f in &p.frames {
        rows.push(vec!["Valid".into(), f.valid.clone()]);
        rows.extend(f.values.iter().map(|d| vec![d.label.clone(), d.value.clone()]));
        if !f.columns.is_empty() {
            rows.push(f.columns.clone());
            rows.extend(f.rows.iter().cloned());
        }
        rows.extend(f.bullets.iter().map(|b| vec![b.clone()]));
        for series in &f.series {
            for (label, value) in series.labels.iter().zip(&series.values) {
                rows.push(vec![series.name.clone(), label.clone(), value.map(|v| format!("{v}")).unwrap_or_default(), series.unit.clone()]);
            }
        }
        if let Some(sc) = &f.scene {
            for panel in &sc.panels {
                for (a, b) in panel.summary.iter().flatten() {
                    rows.push(vec![a.clone(), b.clone()]);
                }
                for r in panel.points.iter().flatten().filter(|r| !r.label.is_empty()).take(500) {
                    rows.push(vec![r.label.clone(), format!("{:.4}", r.lat), format!("{:.4}", r.lon)]);
                }
            }
        }
        if !f.media.is_empty() {
            rows.push(vec!["Image".into(), f.credit.clone()]);
        }
    }
    Some(rows)
}
