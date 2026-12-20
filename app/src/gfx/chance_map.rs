//! "Chance of X" probability maps (CWXB-234): the area around home shaded by the chance of more
//! than a set amount of snow, ice or rain over the next 24 / 48 / 72 hours, in stepped 10% bands,
//! with each town's percentage.
//!
//! Data straight from NOAA, no relay:
//! - Snow and ice: WPC's Probabilistic Winter Precipitation Forecast (PWPF), 2.5 km CONUS GRIB2,
//!   `ftp-wpc.ncep.noaa.gov/pwpf/conus_2.5km/2.5kmpwpf_{24,48,72}hr/p{snow,icez}{h}_ge{T}_latestf{h}.grb`.
//!   These are whole-period totals (the chance of 2"+ over the 72 hours), which the NBM's 1-h and
//!   6-h chances can't give (they don't add up into a storm total).
//! - Rain: the National Blend of Models' QMD file (`noaa-nbm-grib2-pds`, `qmd/blend.tHHz.qmd.fHHH`),
//!   record `APCP:surface:0-N day acc fcst:prob >mm`, fetched by byte range from its `.idx`.
//!
//! A layer spec is `chance:<snow|ice|rain>:<inches>:<hours>`, e.g. `chance:snow:2:72`.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
};

use anyhow::{anyhow, ensure, Context, Result};

/// What the chance is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Snow,
    Ice,
    Rain,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Snow, Kind::Ice, Kind::Rain];

    pub fn key(self) -> &'static str {
        match self {
            Kind::Snow => "snow",
            Kind::Ice => "ice",
            Kind::Rain => "rain",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Snow => "Snow",
            Kind::Ice => "Ice",
            Kind::Rain => "Rain",
        }
    }

    /// Amounts NOAA publishes a chance for (inches, as written in the spec).
    pub fn thresholds(self) -> &'static [&'static str] {
        match self {
            Kind::Snow => &[".1", "1", "2", "4", "6", "8", "12", "18", "24"],
            Kind::Ice => &[".01", ".1", ".25", ".5", "1"],
            Kind::Rain => &[".1", ".25", ".5", "1", "2", "3"],
        }
    }

    /// Who publishes it, for the source tag.
    pub fn source(self) -> &'static str {
        match self {
            Kind::Snow | Kind::Ice => "NOAA WPC",
            Kind::Rain => "NOAA NBM",
        }
    }

    /// Nine stepped colours for 10%, 20% … 90%+.
    pub fn colors(self) -> [&'static str; 9] {
        match self {
            Kind::Snow => ["#CFE6FF", "#A4CDF7", "#78B0EE", "#4F90E0", "#356FCC", "#3E50B6", "#5A3BA6", "#7C2B97", "#A01F84"],
            Kind::Ice => ["#FCD9EC", "#F7B8DA", "#F094C6", "#E671B1", "#D9509B", "#C53585", "#AA2470", "#8C185D", "#6D0E4B"],
            Kind::Rain => ["#D3F3CC", "#AAE4A3", "#80D37D", "#58BF5C", "#3AA94C", "#27913F", "#1A7A35", "#10622B", "#094B21"],
        }
    }
}

/// A parsed `chance:` spec.
#[derive(Debug, Clone, PartialEq)]
pub struct ChanceSpec {
    pub kind: Kind,
    /// Inches, as written ("2", ".25").
    pub threshold: String,
    /// 24, 48 or 72.
    pub hours: u32,
    /// From NOAA's GEFS ensemble (31 runs of the GFS; the share of runs that reach the amount)
    /// instead of WPC / NBM (CWXB-58). Spec text ends in ":gefs".
    pub ensemble: bool,
}

impl ChanceSpec {
    /// Who publishes this chance, for the source tag.
    pub fn source(&self) -> &'static str {
        if self.ensemble { "NOAA GEFS ensemble (31 runs)" } else { self.kind.source() }
    }

    pub fn inches(&self) -> f32 {
        self.threshold.parse().unwrap_or(0.0)
    }

    /// `2"` / `0.25"`.
    pub fn amount(&self) -> String {
        let v = self.inches();
        let text = if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v}") };
        format!("{text}\"")
    }

    /// "Chance of 2\"+ of Snow".
    pub fn title(&self) -> String {
        format!("Chance of {}+ of {}", self.amount(), self.kind.label())
    }

    pub fn to_spec(&self) -> String {
        let tail = if self.ensemble { ":gefs" } else { "" };
        format!("chance:{}:{}:{}{tail}", self.kind.key(), self.threshold, self.hours)
    }
}

/// `chance:snow:2:72` (amount and hours optional: snow 1", 72 h). None for other specs.
pub fn parse(spec: &str) -> Option<ChanceSpec> {
    let mut parts = spec.trim().strip_prefix("chance")?.trim_start_matches(':').split(':').map(str::trim);
    let kind = match parts.next().unwrap_or("snow").to_ascii_lowercase().as_str() {
        "ice" | "freezing" | "zr" => Kind::Ice,
        "rain" | "precip" => Kind::Rain,
        _ => Kind::Snow,
    };
    let want: f32 = parts.next().and_then(|t| t.trim_end_matches(['"', 'i', 'n']).parse().ok()).unwrap_or(1.0);
    // The nearest amount NOAA publishes.
    let threshold = kind
        .thresholds()
        .iter()
        .min_by(|a, b| (a.parse::<f32>().unwrap_or(0.0) - want).abs().total_cmp(&(b.parse::<f32>().unwrap_or(0.0) - want).abs()))
        .copied()
        .unwrap_or("1")
        .to_string();
    let hours = match parts.next().and_then(|h| h.trim_end_matches('h').parse::<u32>().ok()).unwrap_or(72) {
        0..=36 => 24,
        37..=60 => 48,
        _ => 72,
    };
    let ensemble = parts.next().is_some_and(|m| m.eq_ignore_ascii_case("gefs"));
    Some(ChanceSpec { kind, threshold, hours, ensemble })
}

/// The 10%-step band (0 = 10-19% … 8 = 90%+), None under 10%.
pub fn band(percent: f32) -> Option<usize> {
    (percent.is_finite() && percent >= 10.0).then(|| ((percent / 10.0).floor() as usize - 1).min(8))
}

/// Percent shown on a town tag ("<5%" below 5, ">95%" above 95, else to the nearest 5).
pub fn percent_label(percent: f32) -> String {
    if !percent.is_finite() {
        return "--".into();
    }
    if percent < 5.0 {
        "<5%".into()
    } else if percent > 95.0 {
        ">95%".into()
    } else {
        format!("{:.0}%", (percent / 5.0).round() * 5.0)
    }
}

/// Probabilities on a regular lat/lon node grid over the map's box.
#[derive(Debug, Clone)]
pub struct Field {
    /// (west, south, east, north).
    pub bbox: (f64, f64, f64, f64),
    pub nx: usize,
    pub ny: usize,
    /// Percent, row by row from the north edge; NaN outside the data.
    pub values: Vec<f32>,
    /// Model / forecast run (Unix seconds) and the window it covers.
    pub run: i64,
    pub start: i64,
    pub end: i64,
}

impl Field {
    /// Nodes for a box: about 0.03° apart (finer than the 2.5 km source is not needed).
    pub fn nodes(bbox: (f64, f64, f64, f64)) -> (usize, usize, Vec<(f64, f64)>) {
        let (w, s, e, n) = bbox;
        let nx = (((e - w) / 0.03).ceil() as usize + 1).clamp(8, 240);
        let ny = (((n - s) / 0.03).ceil() as usize + 1).clamp(8, 240);
        let mut points = Vec::with_capacity(nx * ny);
        for j in 0..ny {
            for i in 0..nx {
                points.push((n - (n - s) * j as f64 / (ny - 1) as f64, w + (e - w) * i as f64 / (nx - 1) as f64));
            }
        }
        (nx, ny, points)
    }

    /// Percent at a point (bilinear between nodes; NaN nodes skipped).
    pub fn at(&self, lon: f64, lat: f64) -> Option<f32> {
        let (w, s, e, n) = self.bbox;
        let x = (lon - w) / (e - w) * (self.nx - 1) as f64;
        let y = (n - lat) / (n - s) * (self.ny - 1) as f64;
        if !(0.0..=(self.nx - 1) as f64).contains(&x) || !(0.0..=(self.ny - 1) as f64).contains(&y) {
            return None;
        }
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.nx - 1), (y0 + 1).min(self.ny - 1));
        let (dx, dy) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
        let mut total = 0.0;
        let mut weight = 0.0;
        for (i, j, wgt) in [(x0, y0, (1.0 - dx) * (1.0 - dy)), (x1, y0, dx * (1.0 - dy)), (x0, y1, (1.0 - dx) * dy), (x1, y1, dx * dy)] {
            let v = self.values[j * self.nx + i];
            if v.is_finite() {
                total += v * wgt;
                weight += wgt;
            }
        }
        (weight > 0.25).then(|| (total / weight).clamp(0.0, 100.0))
    }
}

/// What a draw finds for a spec.
#[derive(Clone)]
pub enum Lookup {
    Ready(Arc<Field>),
    Loading,
    Failed(String),
}

struct Entry {
    state: Lookup,
    /// When it was asked for (Loading / Failed) or fetched (Ready), Unix seconds.
    at: i64,
}

fn store() -> &'static Mutex<HashMap<String, Entry>> {
    static S: OnceLock<Mutex<HashMap<String, Entry>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn store_key(spec: &ChanceSpec, bbox: (f64, f64, f64, f64)) -> String {
    format!("{}@{:.2},{:.2},{:.2},{:.2}", spec.to_spec(), bbox.0, bbox.1, bbox.2, bbox.3)
}

/// Refetch after an hour (WPC issues twice a day, NBM hourly); retry a failure after 10 minutes.
const FRESH_S: i64 = 3600;
const RETRY_S: i64 = 600;

/// The field for a spec over a box, starting a background fetch when there is none (or it's old).
/// A stale field keeps showing while the new one loads.
pub fn lookup(spec: &ChanceSpec, bbox: (f64, f64, f64, f64)) -> Lookup {
    let s = spec.clone();
    cached(store_key(spec, bbox), FRESH_S, async move { fetch_field(&s, bbox).await })
}

/// A cached field by key (chance maps, MRMS maps): the stored one, starting `fetch` in the
/// background when there is none or it is older than `fresh_s`. A stale field keeps showing while
/// the new one loads; a failure is retried after 10 minutes.
pub fn cached<F>(key: String, fresh_s: i64, fetch: F) -> Lookup
where
    F: std::future::Future<Output = Result<Field>> + Send + 'static,
{
    let now = chrono::Utc::now().timestamp();
    let Ok(mut s) = store().lock() else { return Lookup::Loading };
    let (shown, start) = match s.get(&key) {
        None => (Lookup::Loading, true),
        Some(Entry { state: Lookup::Ready(f), at }) => (Lookup::Ready(f.clone()), now - at > fresh_s),
        Some(Entry { state: Lookup::Failed(e), at }) => (Lookup::Failed(e.clone()), now - at > RETRY_S),
        Some(Entry { state: Lookup::Loading, .. }) => (Lookup::Loading, false),
    };
    if start && !cfg!(test) {
        if matches!(shown, Lookup::Ready(_)) {
            // Keep the old field on screen; only mark the time so this starts one refresh.
            if let Some(e) = s.get_mut(&key) {
                e.at = now;
            }
        } else {
            s.insert(key.clone(), Entry { state: Lookup::Loading, at: now });
        }
        crate::net::runtime().spawn(async move {
            let result = fetch.await;
            let now = chrono::Utc::now().timestamp();
            if let Ok(mut s) = store().lock() {
                match result {
                    Ok(f) => {
                        s.insert(key, Entry { state: Lookup::Ready(Arc::new(f)), at: now });
                    }
                    Err(e) => {
                        log::warn!("graphics map field {key}: {e:#}");
                        // A refresh that fails keeps the field it had.
                        if !matches!(s.get(&key).map(|e| &e.state), Some(Lookup::Ready(_))) {
                            s.insert(key, Entry { state: Lookup::Failed(short_error(&e)), at: now });
                        }
                    }
                }
            }
        });
    }
    shown
}

/// Put a field in the store (tests and sample renders).
#[cfg(test)]
pub fn insert(spec: &ChanceSpec, bbox: (f64, f64, f64, f64), field: Field) {
    insert_key(store_key(spec, bbox), field);
}

#[cfg(test)]
pub fn insert_key(key: String, field: Field) {
    if let Ok(mut s) = store().lock() {
        s.insert(key, Entry { state: Lookup::Ready(Arc::new(field)), at: chrono::Utc::now().timestamp() });
    }
}

fn short_error(e: &anyhow::Error) -> String {
    let text = e.to_string();
    if text.contains("not publish") { text } else { "NOAA data not available right now".into() }
}

/// The WPC file for a winter spec (latest issuance, window ending `hours` after the run).
pub fn wpc_url(spec: &ChanceSpec) -> Option<String> {
    let (prefix, t) = match spec.kind {
        Kind::Snow => ("psnow", match spec.threshold.as_str() {
            // WPC writes the big amounts with ".0".
            "12" | "18" | "24" | "30" => format!("{}.0", spec.threshold),
            t => t.to_string(),
        }),
        Kind::Ice => ("picez", match spec.threshold.as_str() {
            ".1" => ".10".to_string(),
            ".5" => ".50".to_string(),
            t => t.to_string(),
        }),
        Kind::Rain => return None,
    };
    let h = spec.hours;
    Some(format!("https://ftp-wpc.ncep.noaa.gov/pwpf/conus_2.5km/2.5kmpwpf_{h}hr/{prefix}{h}_ge{t}_latestf{h:03}.grb"))
}

/// The byte range of the NBM rain-chance record in a QMD `.idx`: the `0-N day` total over more
/// than `mm`. None when that file doesn't publish the amount.
pub fn nbm_range(index: &str, days: u32, mm: f32) -> Option<(u64, Option<u64>)> {
    let lines: Vec<(u64, &str)> = index.lines().filter_map(|l| Some((l.split(':').nth(1)?.parse().ok()?, l))).collect();
    let period = format!(":APCP:surface:0-{days} day acc fcst:prob >");
    for (k, (start, line)) in lines.iter().enumerate() {
        let Some(rest) = line.split(period.as_str()).nth(1) else { continue };
        let value: f32 = rest.split(':').next().and_then(|v| v.parse().ok()).unwrap_or(f32::NAN);
        if (value - mm).abs() < 0.05 {
            return Some((*start, lines.get(k + 1).map(|(s, _)| s - 1)));
        }
    }
    None
}

const MAX_BYTES: usize = 24 * 1024 * 1024;

pub(crate) async fn get(url: &str, range: Option<String>) -> Result<bytes::Bytes> {
    let mut request = crate::net::http().get(url).timeout(std::time::Duration::from_secs(60));
    if let Some(r) = range {
        request = request.header("Range", r);
    }
    let body = crate::net::check(request.send().await?).await?.bytes().await?;
    ensure!(body.len() <= MAX_BYTES, "NOAA file is larger than expected");
    Ok(body)
}

/// A small text file (a GRIB `.idx`).
pub(crate) async fn get_text(url: &str) -> Result<String> {
    Ok(String::from_utf8_lossy(&get(url, None).await?).into_owned())
}

async fn fetch_field(spec: &ChanceSpec, bbox: (f64, f64, f64, f64)) -> Result<Field> {
    if spec.ensemble {
        return fetch_gefs(spec, bbox).await;
    }
    let (nx, ny, points) = Field::nodes(bbox);
    let hours = i64::from(spec.hours);
    let bytes = match spec.kind {
        Kind::Snow | Kind::Ice => {
            let url = wpc_url(spec).context("no WPC file")?;
            get(&url, None).await.with_context(|| format!("WPC {url}"))?
        }
        Kind::Rain => {
            // The newest QMD run (00/06/12/18 UTC, about 3 hours to publish) that has the record.
            let now = chrono::Utc::now().timestamp();
            let mut found = None;
            let mut cycle = (now - 3 * 3600) - (now - 3 * 3600).rem_euclid(6 * 3600);
            for _ in 0..4 {
                let t = chrono::DateTime::from_timestamp(cycle, 0).context("time")?;
                let (date, hh) = (t.format("%Y%m%d"), t.format("%H"));
                let url = format!("https://noaa-nbm-grib2-pds.s3.amazonaws.com/blend.{date}/{hh}/qmd/blend.t{hh}z.qmd.f{hours:03}.co.grib2");
                if let Ok(index) = get(&format!("{url}.idx"), None).await {
                    let index = String::from_utf8_lossy(&index).to_string();
                    let range = nbm_range(&index, spec.hours / 24, spec.inches() * 25.4)
                        .ok_or_else(|| anyhow!("NOAA does not publish the chance of {} of rain over {} hours", spec.amount(), spec.hours))?;
                    found = Some((url, range));
                    break;
                }
                cycle -= 6 * 3600;
            }
            let (url, (a, b)) = found.context("no NBM run found")?;
            let range = b.map_or(format!("bytes={a}-"), |b| format!("bytes={a}-{b}"));
            get(&url, Some(range)).await?
        }
    };
    let (values, run) = tokio::task::spawn_blocking(move || crate::grid::sample_first_record(&bytes, &points)).await??;
    ensure!(values.iter().any(|v| v.is_finite()), "NOAA data doesn't cover this area");
    let end = run + hours * 3600;
    Ok(Field { bbox, nx, ny, values, run, start: end - hours * 3600, end })
}

/// GEFS members: the control run and 30 perturbed runs.
pub const GEFS_MEMBERS: usize = 31;

fn gefs_member(m: usize) -> String {
    if m == 0 { "gec00".into() } else { format!("gep{m:02}") }
}

/// The byte range in a GEFS member `.idx` from the 6-hour APCP record through the precipitation
/// type shares that follow it (CSNOW, CICEP, CFRZR), and the record names in order.
pub fn gefs_range(index: &str) -> Option<((u64, Option<u64>), Vec<String>)> {
    let lines: Vec<(u64, String)> = index.lines().filter_map(|l| {
        let mut p = l.split(':');
        let _ = p.next();
        let start = p.next()?.parse().ok()?;
        let _ = p.next();
        Some((start, p.next()?.to_string()))
    }).collect();
    let first = lines.iter().position(|(_, name)| name == "APCP")?;
    let mut last = first;
    while lines.get(last + 1).is_some_and(|(_, n)| matches!(n.as_str(), "CRAIN" | "CSNOW" | "CICEP" | "CFRZR")) {
        last += 1;
    }
    let names = lines[first..=last].iter().map(|(_, n)| n.clone()).collect();
    Some(((lines[first].0, lines.get(last + 1).map(|(s, _)| s - 1)), names))
}

/// One member's amount (inches) for a 6-hour bucket: liquid for rain, liquid that fell as freezing
/// rain for ice, and 10:1 snow from the liquid that fell as snow.
pub fn gefs_bucket(kind: Kind, names: &[String], records: &[Vec<f32>], node: usize) -> f32 {
    let get = |name: &str| names.iter().position(|n| n == name).and_then(|i| records.get(i)).and_then(|r| r.get(node)).copied();
    let Some(liquid) = get("APCP").filter(|v| v.is_finite()) else { return f32::NAN };
    let inches = liquid.max(0.0) / 25.4;
    let share = |name: &str| get(name).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(0.0, 1.0);
    match kind {
        Kind::Rain => inches,
        Kind::Ice => inches * share("CFRZR"),
        Kind::Snow => inches * share("CSNOW") * 10.0,
    }
}

/// The share of GEFS runs (percent) that reach the amount over the window, from NOAA's open-data
/// copy of GEFS (0.5°, every 6 hours, no hit limit). 31 members × one 6-hour file each step.
async fn fetch_gefs(spec: &ChanceSpec, bbox: (f64, f64, f64, f64)) -> Result<Field> {
    use futures_util::{stream, StreamExt};
    let (nx, ny, points) = Field::nodes(bbox);
    let hours = i64::from(spec.hours);
    let base = "https://noaa-gefs-pds.s3.amazonaws.com";
    let url = |date: &str, hh: &str, m: usize, lead: i64| format!("{base}/gefs.{date}/{hh}/atmos/pgrb2ap5/{}.t{hh}z.pgrb2a.0p50.f{lead:03}", gefs_member(m));
    // The newest run (about 5 hours to publish) whose last file is out.
    let now = chrono::Utc::now().timestamp();
    let mut cycle = (now - 5 * 3600) - (now - 5 * 3600).rem_euclid(6 * 3600);
    let mut found = None;
    for _ in 0..4 {
        let t = chrono::DateTime::from_timestamp(cycle, 0).context("time")?;
        let (date, hh) = (t.format("%Y%m%d").to_string(), t.format("%H").to_string());
        if get(&format!("{}.idx", url(&date, &hh, GEFS_MEMBERS - 1, hours)), None).await.is_ok() {
            found = Some((date, hh));
            break;
        }
        cycle -= 6 * 3600;
    }
    let (date, hh) = found.context("no GEFS run found")?;
    let leads: Vec<i64> = (1..=hours / 6).map(|k| k * 6).collect();
    let jobs: Vec<(usize, i64)> = (0..GEFS_MEMBERS).flat_map(|m| leads.iter().map(move |&l| (m, l))).collect();
    let points = Arc::new(points);
    let kind = spec.kind;
    let results: Vec<Result<(usize, Vec<f32>)>> = stream::iter(jobs)
        .map(|(m, lead)| {
            let file = url(&date, &hh, m, lead);
            let points = points.clone();
            async move {
                // A dropped connection now and then: try each file up to three times.
                let mut last = None;
                let mut got = None;
                for wait in [0u64, 2, 5] {
                    if wait > 0 {
                        tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
                    }
                    let attempt = async {
                        let index = get(&format!("{file}.idx"), None).await?;
                        let ((a, b), names) = gefs_range(&String::from_utf8_lossy(&index)).context("GEFS file has no precipitation")?;
                        let range = b.map_or(format!("bytes={a}-"), |b| format!("bytes={a}-{b}"));
                        anyhow::Ok((get(&file, Some(range)).await?, names))
                    };
                    match attempt.await {
                        Ok(v) => { got = Some(v); break; }
                        Err(e) => last = Some(e),
                    }
                }
                let Some((bytes, names)) = got else { return Err(last.unwrap_or_else(|| anyhow!("GEFS file not loaded"))) };
                let amounts = tokio::task::spawn_blocking(move || -> Result<Vec<f32>> {
                    let (records, _) = crate::grid::sample_records(&bytes, &points, names.len())?;
                    Ok((0..points.len()).map(|node| gefs_bucket(kind, &names, &records, node)).collect())
                }).await??;
                Ok((m, amounts))
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;
    let nodes = nx * ny;
    let mut totals = vec![vec![0.0f32; nodes]; GEFS_MEMBERS];
    let mut seen = vec![0usize; GEFS_MEMBERS];
    // A run with a missing file is left out (it would count as dry); enough runs must remain.
    for r in results {
        let Ok((m, amounts)) = r else { continue };
        seen[m] += 1;
        for (t, a) in totals[m].iter_mut().zip(amounts) {
            *t += a;
        }
    }
    let complete: Vec<usize> = (0..GEFS_MEMBERS).filter(|&m| seen[m] == leads.len()).collect();
    ensure!(complete.len() >= 20, "Only {} of 31 GEFS runs loaded", complete.len());
    let want = spec.inches() - 1e-4;
    let values = (0..nodes).map(|node| {
        let vals: Vec<f32> = complete.iter().map(|&m| totals[m][node]).filter(|v| v.is_finite()).collect();
        if vals.len() < complete.len() / 2 { return f32::NAN; }
        100.0 * vals.iter().filter(|&&v| v >= want).count() as f32 / vals.len() as f32
    }).collect();
    let run = chrono::NaiveDateTime::parse_from_str(&format!("{date}{hh}0000"), "%Y%m%d%H%M%S").context("run time")?.and_utc().timestamp();
    Ok(Field { bbox, nx, ny, values, run, start: run, end: run + hours * 3600 })
}

/// Bindings for a document with a chance map: `chance.title`, `.what`, `.window`, `.date`,
/// `.source`, `.home`, `.issued`.
pub fn bindings(spec_text: &str, settings: &crate::config::Settings) -> Vec<(String, String)> {
    use chrono::TimeZone;
    let Some(spec) = parse(spec_text) else { return Vec::new() };
    let mut out = vec![
        ("chance.title".to_string(), spec.title()),
        ("chance.what".to_string(), format!("{}+ of {}", spec.amount(), spec.kind.label().to_lowercase())),
        ("chance.source".to_string(), format!("Source: {}", spec.source())),
        ("chance.window".to_string(), format!("Next {} hours", spec.hours)),
        ("chance.date".to_string(), String::new()),
        ("chance.home".to_string(), "--".to_string()),
        ("chance.issued".to_string(), String::new()),
    ];
    let home = (settings.home.lat, settings.home.lon);
    let Some(bbox) = crate::gfx::riskmap::region_bbox(home) else { return out };
    if let Lookup::Ready(f) = lookup(&spec, bbox) {
        let local = |t: i64| chrono::Local.timestamp_opt(t, 0).single();
        let fmt = |t: chrono::DateTime<chrono::Local>| {
            if settings.clock_24h { t.format("%a %H:%M").to_string() } else { t.format("%a %-I %p").to_string() }
        };
        if let (Some(a), Some(b)) = (local(f.start), local(f.end)) {
            out[3].1 = format!("{} to {}", fmt(a), fmt(b));
            out[4].1 = a.format("%Y-%m-%d").to_string();
        }
        if let Some(r) = local(f.run) {
            out[6].1 = format!("Issued {}", fmt(r));
        }
        out[5].1 = f.at(home.1, home.0).map(percent_label).unwrap_or_else(|| "--".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CWXB-249: Map Studio's chance layer shades the map from the same stored field the graphics
    /// use, in the 10% step colours. `CWX_LIVE_PNG_DIR` keeps the picture for review.
    #[test]
    fn map_studio_chance_layer_shades_the_map() {
        let spec = parse("chance:snow:.1:24").unwrap();
        let view = crate::config::GeoView { lat: 38.4, lon: -86.9, zoom: 7.0 };
        let bbox = crate::gfx::riskmap::region_bbox((view.lat.round(), view.lon.round())).unwrap();
        let (nx, ny, points) = Field::nodes(bbox);
        // 0% in the north-west rising to 95% in the south-east.
        let values = points.iter().map(|(lat, lon)| (((lon - bbox.0) / (bbox.2 - bbox.0) + (bbox.3 - lat) / (bbox.3 - bbox.1)) * 47.5) as f32).collect();
        let now = chrono::Utc::now().timestamp();
        insert(&spec, bbox, Field { bbox, nx, ny, values, run: now - 3600, start: now, end: now + 86400 });
        let mut pm = tiny_skia::Pixmap::new(1280, 720).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(30, 40, 55, 255));
        let vp = crate::map::geo::Viewport::new(view, 1280, 720);
        let mut glyphs = crate::gfx::text::GlyphCache::default();
        crate::map::overlays::draw_chance(&mut pm, &mut glyphs, &vp, &spec.to_spec(), &crate::config::Brand::default());
        // South-east of home is high chance: shaded in one of the snow step colours.
        let px = pm.pixel(1100, 300).unwrap();
        assert!(px.blue() > px.red(), "shaded blue/purple for snow: {px:?}");
        if let Some(dir) = std::env::var_os("CWX_LIVE_PNG_DIR").map(std::path::PathBuf::from) {
            std::fs::create_dir_all(&dir).unwrap();
            pm.save_png(dir.join("map-studio-chance-of-snow.png")).unwrap();
        }
    }

    #[test]
    fn specs_snap_to_published_amounts() {
        let s = parse("chance:snow:2:72").unwrap();
        assert_eq!((s.kind, s.threshold.as_str(), s.hours), (Kind::Snow, "2", 72));
        assert_eq!(s.title(), "Chance of 2\"+ of Snow");
        // 5" isn't published for snow: 4" and 6" are as near; the smaller wins.
        assert_eq!(parse("chance:snow:5").unwrap().threshold, "4");
        assert_eq!(parse("chance:ice:0.25:24").unwrap().threshold, ".25");
        assert_eq!(parse("chance:ice:.25:24").unwrap().amount(), "0.25\"");
        assert_eq!(parse("chance:rain:1:30").unwrap().hours, 24);
        assert_eq!(parse("chance:rain:1:48h").unwrap().hours, 48);
        assert_eq!(parse("chance").unwrap().to_spec(), "chance:snow:1:72");
        assert!(parse("tornado:1").is_none());
    }

    #[test]
    fn wpc_file_names_match_the_server() {
        let url = |s| wpc_url(&parse(s).unwrap()).unwrap();
        assert!(url("chance:snow:2:72").ends_with("2.5kmpwpf_72hr/psnow72_ge2_latestf072.grb"));
        assert!(url("chance:snow:12:24").ends_with("2.5kmpwpf_24hr/psnow24_ge12.0_latestf024.grb"));
        assert!(url("chance:snow:.1:48").ends_with("psnow48_ge.1_latestf048.grb"));
        assert!(url("chance:ice:.1:72").ends_with("picez72_ge.10_latestf072.grb"));
        assert!(url("chance:ice:.25:24").ends_with("picez24_ge.25_latestf024.grb"));
        assert!(wpc_url(&parse("chance:rain:1").unwrap()).is_none());
    }

    #[test]
    fn nbm_index_record_found_by_period_and_amount() {
        let idx = "1:0:d=2026121212:APCP:surface:0-3 day acc fcst:prob >2.54:prob fcst 255/255\n\
                   2:5000:d=2026121212:APCP:surface:0-3 day acc fcst:prob >25.4:prob fcst 255/255\n\
                   3:9000:d=2026121212:APCP:surface:1-3 day acc fcst:prob >25.4:prob fcst 255/255\n\
                   4:12000:d=2026121212:APCP:surface:0-3 day acc fcst:prob >50.8:prob fcst 255/255\n";
        assert_eq!(nbm_range(idx, 3, 25.4), Some((5000, Some(8999))));
        assert_eq!(nbm_range(idx, 3, 50.8), Some((12000, None)));
        assert_eq!(nbm_range(idx, 3, 12.7), None);
        assert_eq!(nbm_range(idx, 2, 25.4), None);
    }

    #[test]
    fn bands_and_labels() {
        assert_eq!(band(9.9), None);
        assert_eq!(band(10.0), Some(0));
        assert_eq!(band(55.0), Some(4));
        assert_eq!(band(100.0), Some(8));
        assert_eq!(band(f32::NAN), None);
        assert_eq!(percent_label(3.0), "<5%");
        assert_eq!(percent_label(42.0), "40%");
        assert_eq!(percent_label(43.0), "45%");
        assert_eq!(percent_label(99.0), ">95%");
    }

    #[test]
    fn field_lookup_is_bilinear_and_bounded() {
        let bbox = (-88.0, 37.0, -86.0, 39.0);
        let (nx, ny, points) = Field::nodes(bbox);
        // West-to-east ramp 0..100.
        let values = points.iter().map(|(_, lon)| ((lon + 88.0) / 2.0 * 100.0) as f32).collect();
        let f = Field { bbox, nx, ny, values, run: 0, start: 0, end: 0 };
        assert!((f.at(-87.0, 38.0).unwrap() - 50.0).abs() < 1.0);
        assert!(f.at(-89.0, 38.0).is_none());
        let mut g = f.clone();
        g.values.iter_mut().for_each(|v| *v = f32::NAN);
        assert!(g.at(-87.0, 38.0).is_none());
    }

    /// Visual check (run with --ignored; writes CWX_CHANCE_PNG, default chance-sample.png): the
    /// snow template over a sample field (higher north-west, under 10% far south-east). With
    /// CHANCE_LIVE=1 the real NOAA field is fetched first instead.
    #[test]
    #[ignore]
    fn render_chance_sample() {
        let settings = crate::config::Settings::default();
        let data = crate::data::WxSnapshot { updated_at: Some(chrono::Local::now()), ..Default::default() };
        let key = std::env::var("CHANCE_TEMPLATE").unwrap_or_else(|_| "chance_snow".into());
        let doc = crate::gfx::templates::build(&key).expect("template");
        let spec_text = doc
            .layers
            .iter()
            .find_map(|l| match &l.kind {
                crate::gfx::model::LayerKind::RiskMap { spec } => Some(spec.clone()),
                _ => None,
            })
            .expect("map layer");
        let spec = parse(&spec_text).unwrap();
        let home = (settings.home.lat, settings.home.lon);
        let bbox = crate::gfx::riskmap::region_bbox(home).expect("county outlines (run the app once to cache them)");
        let now = chrono::Utc::now().timestamp();
        let field = if std::env::var("CHANCE_LIVE").is_ok() {
            crate::net::runtime().block_on(fetch_field(&spec, bbox)).expect("live field")
        } else {
            let (nx, ny, points) = Field::nodes(bbox);
            let values = points.iter().map(|(lat, lon)| (55.0 + (lat - home.0) * 30.0 - (lon - home.1) * 22.0) as f32).collect();
            Field { bbox, nx, ny, values, run: now - 6 * 3600, start: now + 3 * 3600, end: now + 75 * 3600 }
        };
        insert(&spec, bbox, field);
        let pm = crate::program::render_graphic(&doc, &settings, &data, crate::gfx::render::SETTLED, 1920, 1080, None);
        let path = std::env::var("CWX_CHANCE_PNG").unwrap_or_else(|_| "chance-sample.png".into());
        std::fs::write(path, crate::ops::pixmap_png(&pm).unwrap()).unwrap();
    }

    /// Live check (run with --ignored; network): fetches WPC 72-h snow 1" and NBM 72-h rain 1"
    /// chances for the default home and prints the home value.
    #[test]
    #[ignore]
    fn live_chance_fields() {
        let home = (38.39, -86.93);
        let bbox = (home.1 - 1.6, home.0 - 1.25, home.1 + 1.6, home.0 + 1.25);
        for s in ["chance:snow:1:72", "chance:ice:.1:72", "chance:rain:1:72", "chance:rain:.5:24"] {
            let spec = parse(s).unwrap();
            match crate::net::runtime().block_on(fetch_field(&spec, bbox)) {
                Ok(f) => println!("{s}: home {:?}, max {:.0}, run {}, nodes {}x{}", f.at(home.1, home.0), f.values.iter().copied().filter(|v| v.is_finite()).fold(0.0, f32::max), f.run, f.nx, f.ny),
                Err(e) => println!("{s}: {e:#}"),
            }
        }
    }

    #[test]
    fn gefs_spec_round_trips_and_reads_its_records() {
        let spec = parse("chance:rain:1:48:gefs").unwrap();
        assert!(spec.ensemble && spec.hours == 48 && spec.kind == Kind::Rain);
        assert_eq!(parse(&spec.to_spec()), Some(spec.clone()));
        assert!(!parse("chance:snow:2:72").unwrap().ensemble);
        assert!(spec.source().contains("GEFS"));
        let idx = "68:13000000:d=2026121500:TMP:2 m above ground:24 hour fcst:ENS=+1\n69:13116236:d=2026121500:APCP:surface:18-24 hour acc fcst:ENS=+1\n70:13207112:d=2026121500:CSNOW:surface:18-24 hour ave fcst:ENS=+1\n71:13219455:d=2026121500:CICEP:surface:18-24 hour ave fcst:ENS=+1\n72:13219754:d=2026121500:CFRZR:surface:18-24 hour ave fcst:ENS=+1\n73:13220000:d=2026121500:CRAIN:surface:18-24 hour ave fcst:ENS=+1\n74:13300000:d=2026121500:CAPE:surface:24 hour fcst:ENS=+1\n";
        let ((a, b), names) = gefs_range(idx).unwrap();
        assert_eq!((a, b), (13116236, Some(13299999)));
        assert_eq!(names, ["APCP", "CSNOW", "CICEP", "CFRZR", "CRAIN"]);
        // 25.4 mm with half of it as snow: 1" of rain, 5" of snow, no ice.
        let records = vec![vec![25.4], vec![0.5], vec![0.0], vec![0.0], vec![0.5]];
        assert!((gefs_bucket(Kind::Rain, &names, &records, 0) - 1.0).abs() < 1e-4);
        assert!((gefs_bucket(Kind::Snow, &names, &records, 0) - 5.0).abs() < 1e-4);
        assert_eq!(gefs_bucket(Kind::Ice, &names, &records, 0), 0.0);
    }

    /// Live check (run with --ignored; network): GEFS ensemble chances for the default home.
    #[test]
    #[ignore]
    fn live_gefs_chance_fields() {
        let home = (38.39, -86.93);
        let bbox = (home.1 - 1.6, home.0 - 1.25, home.1 + 1.6, home.0 + 1.25);
        for s in ["chance:rain:.1:72:gefs", "chance:snow:1:72:gefs"] {
            let spec = parse(s).unwrap();
            let t = std::time::Instant::now();
            let f = crate::net::runtime().block_on(fetch_field(&spec, bbox)).unwrap();
            let finite = f.values.iter().filter(|v| v.is_finite()).count();
            println!("{s}: home {:?}, max {:.0}, run {}, {finite}/{} nodes, {:.1} s", f.at(home.1, home.0), f.values.iter().copied().filter(|v| v.is_finite()).fold(0.0, f32::max), f.run, f.values.len(), t.elapsed().as_secs_f32());
            assert!(finite > f.values.len() / 2);
        }
    }
}
