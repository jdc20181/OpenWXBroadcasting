//! Networking: one Tokio runtime and one pooled HTTP client for the whole app.
//!
//! Radar and most feeds come through the backend (`settings.api_base`): OpenWX Relay, bundled
//! inside the app on 127.0.0.1 or hosted by the station (see `backend.rs`).

use std::{sync::{OnceLock, RwLock, atomic::{AtomicI64, Ordering}}, time::Duration};

use anyhow::{anyhow, Result};

use crate::{
    config::APP_VERSION,
    data::{parse_spc, Alert, Overview, RadarIndex, SpcDay, StormCell, StormCells},
};

pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("cwx-net")
            .enable_all()
            .build()
            .expect("tokio runtime")
    })
}

/// Run a future on the network runtime. The returned handle can be awaited from GPUI tasks.
pub fn spawn<F>(future: F) -> tokio::task::JoinHandle<F::Output>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    runtime().spawn(future)
}

pub fn user_agent() -> String {
    let contact = crate::backend::contact();
    let contact = if contact.is_empty() { "+https://github.com/jdc20181/OpenWXBroadcasting".to_owned() } else { contact };
    format!("OpenWXBroadcasting/{APP_VERSION}+{} ({contact})", crate::config::APP_BUILD)
}

pub fn http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(user_agent())
            .timeout(Duration::from_secs(25))
            .connect_timeout(Duration::from_secs(10))
            .pool_max_idle_per_host(16)
            .gzip(true)
            .build()
            .expect("http client")
    })
}

fn api_base() -> &'static RwLock<String> {
    static BASE: OnceLock<RwLock<String>> = OnceLock::new();
    BASE.get_or_init(|| RwLock::new(String::new()))
}

/// The backend base in use (passed to the data process).
pub fn current_api_base() -> String {
    api_base().read().map(|b| b.clone()).unwrap_or_default()
}

pub fn set_api_base(base: &str) {
    if let Ok(mut current) = api_base().write() {
        *current = base.trim_end_matches('/').to_owned();
    }
}

pub fn proxy_url(base: &str, address: &str) -> String {
    let Ok(upstream) = reqwest::Url::parse(address) else { return address.into() };
    let provider = match upstream.host_str().unwrap_or_default() {
        "api.weather.gov" => "nws",
        "mapservices.weather.noaa.gov" => "noaaMap",
        "api.water.noaa.gov" => "water",
        "www.spc.noaa.gov" => "spc",
        "ftp.nhc.noaa.gov" => "nhc",
        "services.swpc.noaa.gov" => "space",
        "nasstatus.faa.gov" => "faa",
        "droughtmonitor.unl.edu" => "drought",
        "mesonet.agron.iastate.edu" => "iem",
        "server.arcgisonline.com" => "esri",
        "services3.arcgis.com" => "esriServices",
        "tiles.arcgis.com" => "esriTiles",
        "gibs.earthdata.nasa.gov" => "gibs",
        "api.zippopotam.us" => "zip",
        // NOAA NCEI daily station summaries + GHCN station list, and the NWS damage-survey
        // service (the relay allows only the exact paths; there is no direct fallback).
        "www.ncei.noaa.gov" => "ncei",
        "services.dat.noaa.gov" => "dat",
        "api.open-meteo.com" => "meteo",
        "ensemble-api.open-meteo.com" => "ensemble",
        "archive-api.open-meteo.com" => "archive",
        "historical-forecast-api.open-meteo.com" => "historical",
        "geocoding-api.open-meteo.com" => "places",
        _ => return address.into(),
    };
    let Ok(mut relay) = reqwest::Url::parse(&format!(
        "{}/api/weatherbroadcaster/feed", base.trim_end_matches('/')
    )) else { return address.into() };
    let resource = match upstream.query() {
        Some(query) => format!("{}?{query}", upstream.path()),
        None => upstream.path().to_owned(),
    };
    relay.query_pairs_mut().append_pair("provider", provider).append_pair("resource", &resource);
    let mut target = relay.to_string();
    for key in ["z", "x", "y"] {
        target = target.replace(&format!("%257B{key}%257D"), &format!("{{{key}}}"))
            .replace(&format!("%7B{key}%7D"), &format!("{{{key}}}"));
    }
    target
}

pub async fn get_json(url: &str) -> Result<serde_json::Value> {
    Ok(get_logged(url, Duration::from_secs(30)).await?.json().await?)
}

/// Prefer a dedicated broadcaster route, keeping compatibility with older relays.
pub async fn broadcaster_product(path: &str, legacy_upstream: &str, timeout: Duration) -> Result<reqwest::Response> {
    let base = api_base().read().map(|base| base.clone()).unwrap_or_default();
    if base.is_empty() {
        return get_logged(legacy_upstream, timeout).await;
    }
    let url = format!("{base}/api/weatherbroadcaster/{path}");
    let key = breaker_key(&url);
    if let Some(error) = host_down(&key) {
        return Err(error);
    }
    let sent = http().get(&url).header("Accept", "*/*").timeout(timeout).send().await;
    breaker_record(&key, &sent);
    let response = sent.inspect_err(|error| crate::devlog::http_unreachable(&url, error))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return get_logged(legacy_upstream, timeout).await;
    }
    check(response).await
}

/// Breaker key for a relay route: the route without its query, so one dead route doesn't
/// silence the others.
fn breaker_key(url: &str) -> String {
    url.split('?').next().unwrap_or(url).split("://").nth(1).unwrap_or(url).to_owned()
}

/// `broadcaster_product` for an optional feed (airport delays): a failing route is a warning,
/// not an error that stays on the status bar all session.
pub async fn broadcaster_product_optional(path: &str, legacy_upstream: &str, timeout: Duration) -> Result<reqwest::Response> {
    let base = api_base().read().map(|base| base.clone()).unwrap_or_default();
    if base.is_empty() {
        return get_logged(legacy_upstream, timeout).await;
    }
    let url = format!("{base}/api/weatherbroadcaster/{path}");
    // The source is what matters here: skip it (relay and direct) while it is down.
    let source = host_of(legacy_upstream);
    if let Some(error) = host_down(&source) {
        return Err(error);
    }
    match http().get(&url).header("Accept", "*/*").timeout(timeout).send().await {
        // 404: an older relay without the route. 5xx: the relay or its gateway failed. Either
        // way the source is public, so read it directly (like the NOAA feeds).
        Ok(response) if response.status() == reqwest::StatusCode::NOT_FOUND => get_logged(legacy_upstream, timeout).await,
        Ok(response) if response.status().is_server_error() => {
            crate::devlog::relay_fallback(legacy_upstream, &format!("route {path} answered {}", response.status()));
            get_direct(legacy_upstream, timeout).await
        }
        Ok(response) => {
            breaker_note(&source, true);
            check_level(response, true).await
        }
        Err(error) => {
            crate::devlog::relay_fallback(legacy_upstream, &format!("route {path} didn't answer ({error})"));
            get_direct(legacy_upstream, timeout).await
        }
    }
}

/// GET straight from the source (never through the relay), with errors logged as optional.
async fn get_direct(url: &str, timeout: Duration) -> Result<reqwest::Response> {
    let sent = http().get(url).header("Accept", "*/*").timeout(timeout).send().await;
    breaker_record(&host_of(url), &sent);
    check_level(sent?, true).await
}

/// A broadcaster-only relay route with no legacy upstream (404 means the relay is older).
pub async fn broadcaster_route(path: &str, timeout: Duration) -> Result<reqwest::Response> {
    let base = api_base().read().map(|base| base.clone()).unwrap_or_default();
    anyhow::ensure!(!base.is_empty(), "no DCWeather API base configured");
    let url = format!("{base}/api/weatherbroadcaster/{path}");
    let key = breaker_key(&url);
    if let Some(error) = host_down(&key) {
        return Err(error);
    }
    let started = std::time::Instant::now();
    let sent = http().get(&url).header("Accept", "application/json").timeout(timeout).send().await;
    breaker_record(&key, &sent);
    let result = match sent {
        Ok(response) => check(response).await,
        Err(e) => {
            crate::devlog::http_unreachable(&url, &e);
            Err(e.into())
        }
    };
    let ms = started.elapsed().as_millis() as u64;
    match &result {
        Ok(_) => crate::broadcast_ops::record_fetch(&url, ms, true, ""),
        Err(e) => crate::broadcast_ops::record_fetch(&url, ms, false, &e.to_string()),
    }
    result
}

#[derive(Debug)]
pub struct RateLimit {
    host: String,
    pub retry_after: Duration,
}

impl std::fmt::Display for RateLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "rate limited (429 Too Many Requests) by {}. Retry in {}s", self.host, self.retry_after.as_secs())
    }
}

impl std::error::Error for RateLimit {}

fn retry_after(response: &reqwest::Response) -> Duration {
    let seconds = response.headers().get("Retry-After").and_then(|header| header.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok()).unwrap_or(600);
    Duration::from_secs(seconds.clamp(1, 86400))
}

pub async fn get_archive_json(url: &str) -> Result<serde_json::Value> {
    match get_json(url).await {
        Err(error) => {
            if let Some(limit) = error.downcast_ref::<RateLimit>().filter(|limit| limit.retry_after <= Duration::from_secs(65)) {
                tokio::time::sleep(limit.retry_after).await;
                return get_json(url).await;
            }
            Err(error)
        }
        result => result,
    }
}

/// Pass a successful response through; log a failed one (status, URL, body) to the developer
/// log and turn it into an error that names the status.
pub async fn check(response: reqwest::Response) -> Result<reqwest::Response> {
    check_level(response, false).await
}

/// `check` for an optional feed: failures are logged as warnings.
async fn check_level(response: reqwest::Response, optional: bool) -> Result<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let url = response.url().to_string();
    let retry_after = retry_after(&response);
    let html = response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/html"));
    let body = if html { "HTML error page from the gateway".to_owned() } else { response.text().await.unwrap_or_default() };
    if status.is_server_error() && from_station_site(&url) {
        // The site is restarting or its source was slow. Requests are tried again, so one miss is
        // a warning; `breaker_note` logs an error once if the site stays down.
        crate::devlog::site_busy(&url, status);
    } else {
        crate::devlog::http_failure_level(&url, status, &body, optional);
    }
    if status.as_u16() == 429 {
        return Err(RateLimit { host: host_of(&url), retry_after }.into());
    }
    Err(anyhow!("{status} from {url}"))
}

// ---- Dead-host circuit breaker ---------------------------------------------------------------
// After BREAKER_TRIP consecutive no-answer / 5xx failures a host is skipped for BREAKER_SECS:
// no relay try, no direct try, no per-request log line. One warning when it goes down, one info
// line when it answers again.

const BREAKER_TRIP: u32 = 3;
const BREAKER_SECS: i64 = 5 * 60;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BreakerEvent {
    None,
    /// Just went down; retry at this Unix time.
    WentDown(i64),
    /// Answered again after being down.
    CameBack,
}

#[derive(Default)]
pub(crate) struct Breaker {
    hosts: std::collections::HashMap<String, (u32, i64, bool)>, // (fails, down_until, announced)
}

impl Breaker {
    /// Some(retry time) while `host` is down.
    pub(crate) fn down_until(&self, host: &str, now: i64) -> Option<i64> {
        self.hosts.get(host).map(|h| h.1).filter(|&until| now < until)
    }

    pub(crate) fn record(&mut self, host: &str, ok: bool, now: i64) -> BreakerEvent {
        if ok {
            return match self.hosts.remove(host) {
                Some((_, _, true)) => BreakerEvent::CameBack,
                _ => BreakerEvent::None,
            };
        }
        let entry = self.hosts.entry(host.to_owned()).or_insert((0, 0, false));
        entry.0 += 1;
        if entry.0 >= BREAKER_TRIP {
            entry.1 = now + BREAKER_SECS;
            if !entry.2 {
                entry.2 = true;
                return BreakerEvent::WentDown(entry.1);
            }
        }
        BreakerEvent::None
    }
}

fn breaker() -> &'static std::sync::Mutex<Breaker> {
    static B: OnceLock<std::sync::Mutex<Breaker>> = OnceLock::new();
    B.get_or_init(Default::default)
}

/// Error for a host the breaker is skipping (not logged per request).
fn host_down(host: &str) -> Option<anyhow::Error> {
    let now = chrono::Utc::now().timestamp();
    let until = breaker().lock().ok()?.down_until(host, now)?;
    Some(anyhow!("{host} unreachable; retrying at {}", local_hm(until)))
}

fn local_hm(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0).map(|t| t.with_timezone(&chrono::Local).format("%-I:%M %p").to_string()).unwrap_or_default()
}

/// Record a raw send outcome for `host`: no answer or 5xx counts as a failure.
fn breaker_record(host: &str, sent: &std::result::Result<reqwest::Response, reqwest::Error>) {
    breaker_note(host, matches!(sent, Ok(r) if !r.status().is_server_error()));
}

fn breaker_note(host: &str, ok: bool) {
    let event = breaker().lock().map(|mut b| b.record(host, ok, chrono::Utc::now().timestamp())).unwrap_or(BreakerEvent::None);
    match event {
        BreakerEvent::WentDown(until) => {
            log::warn!("{host} unreachable; retrying at {}", local_hm(until));
            if from_station_site(&format!("https://{host}")) {
                crate::devlog::push(crate::devlog::Level::Error, "http", format!("{host} isn't answering; trying again at {}", local_hm(until)));
            }
        }
        BreakerEvent::CameBack => log::info!("{host} answers again"),
        BreakerEvent::None => {}
    }
}

/// The URL is on the station's own site / relay (Settings > site address).
fn from_station_site(url: &str) -> bool {
    let base = current_api_base();
    !base.is_empty() && host_of(url) == host_of(&base)
}

fn host_of(url: &str) -> String {
    url.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or(url).to_string()
}

/// Public files bigger than a relay may pass (older relays capped files at 8 MB): the SPC tornado database
/// (about 9 MB) and full-detail WPC QPF contours (`f=json`, up to about 15 MB). Read directly.
fn too_large_for_relay(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else { return false };
    let path = parsed.path();
    match parsed.host_str() {
        Some("www.spc.noaa.gov") => path.starts_with("/wcm/data/"),
        Some("mapservices.weather.noaa.gov") => {
            path.starts_with("/vector/rest/services/precip/wpc_qpf/")
                && parsed.query_pairs().any(|(key, value)| key == "f" && value == "json")
        }
        _ => false,
    }
}

/// The kind of feed a URL is, for remembering which ones the relay refuses: host, first path
/// segment and last path segment ("api.weather.gov /stations …/latest"), so every station or
/// map tile of one feed counts as one.
fn relay_route_key(url: &str) -> String {
    let Ok(parsed) = reqwest::Url::parse(url) else { return url.to_owned() };
    let mut segments = parsed.path_segments().into_iter().flatten().filter(|s| !s.is_empty());
    let first = segments.next().unwrap_or_default().to_owned();
    let last = segments.last().unwrap_or_default().to_owned();
    format!("{} /{first} …/{last}", parsed.host_str().unwrap_or_default())
}

/// Feeds the relay refused (4xx other than 429) this session. They are read directly from the
/// public source from then on, without asking the relay again or logging a warning each time.
fn relay_refused() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static REFUSED: OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    REFUSED.get_or_init(Default::default)
}

/// GET with failures logged to the developer log.
pub async fn get_logged(url: &str, timeout: Duration) -> Result<reqwest::Response> {
    static METEO_BACKOFF: AtomicI64 = AtomicI64::new(0);
    let meteo = host_of(url).ends_with(".open-meteo.com");
    let now = chrono::Utc::now().timestamp();
    if meteo && now < METEO_BACKOFF.load(Ordering::Relaxed) {
        let remaining = (METEO_BACKOFF.load(Ordering::Relaxed) - now).max(1);
        return Err(RateLimit { host: host_of(url), retry_after: Duration::from_secs(remaining as u64) }.into());
    }
    let source_host = host_of(url);
    if let Some(error) = host_down(&source_host) {
        return Err(error);
    }
    let base = api_base().read().map(|b| b.clone()).unwrap_or_default();
    let route = relay_route_key(url);
    let refused_before = !meteo && relay_refused().lock().is_ok_and(|r| r.contains(&route));
    let target = if too_large_for_relay(url) || refused_before { url.to_owned() } else { proxy_url(&base, url) };
    let started = std::time::Instant::now();
    let send = |address: &str| http().get(address).header("Accept", "*/*").timeout(timeout).send();
    // Public NOAA/NWS feeds go through the relay, but the source is public: when the relay can't
    // serve one (its size cap, a gateway error, no answer), read it directly. Open-Meteo stays
    // relay-only (the relay keeps its request budget).
    let fallback = target != url && !meteo;
    let sent = match send(&target).await {
        // 5xx: the relay or its gateway failed. 4xx (not 429): the relay refused the path, e.g.
        // 400 "Unsupported weather feed path" for a NOAA endpoint its allow-list doesn't have yet.
        Ok(response)
            if fallback && response.status().is_client_error() && response.status() != reqwest::StatusCode::TOO_MANY_REQUESTS =>
        {
            // A path the relay doesn't serve stays unserved this session: remember it and say so
            // once, then read that feed directly without asking the relay first.
            let first_time = relay_refused().lock().is_ok_and(|mut r| r.insert(route.clone()));
            if first_time {
                crate::devlog::relay_refused(&route, url, response.status());
            }
            send(url).await
        }
        Ok(response) if fallback && response.status().is_server_error() => {
            crate::devlog::relay_fallback(url, &format!("answered {}", response.status()));
            send(url).await
        }
        Err(error) if fallback => {
            crate::devlog::relay_fallback(url, &format!("didn't answer ({error})"));
            send(url).await
        }
        other => other,
    };
    breaker_record(&source_host, &sent);
    let result = match sent.inspect_err(|e| crate::devlog::http_unreachable(url, e)) {
        Ok(response) => {
            if meteo && response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
                let seconds = retry_after(&response).as_secs() as i64;
                let relay_budget = response.headers().get("X-Broadcaster-Quota").is_some_and(|value| value == "relay");
                if !relay_budget && seconds >= 600 {
                    METEO_BACKOFF.fetch_max(chrono::Utc::now().timestamp() + seconds, Ordering::Relaxed);
                }
            }
            // A station with no recent report answers 404 for its latest observation: that's a
            // normal "nothing to show" (the ticker skips it), not a fault worth a warning.
            if response.status() == reqwest::StatusCode::NOT_FOUND && url.ends_with("/observations/latest") {
                log::debug!("no recent observation: {url}");
                Err(anyhow!("404 from {url}"))
            } else {
                check(response).await
            }
        }
        Err(e) => Err(e.into()),
    };
    let ms = started.elapsed().as_millis() as u64;
    match &result {
        Ok(_) => crate::broadcast_ops::record_fetch(url, ms, true, ""),
        Err(e) => crate::broadcast_ops::record_fetch(url, ms, false, &e.to_string()),
    }
    result
}

/// LibreWXR frame index, through the site proxy.
pub async fn radar_index(api_base: String) -> Result<RadarIndex> {
    let url = format!(
        "{}/api/radar?path=public/weather-maps.json",
        api_base.trim_end_matches('/')
    );
    Ok(serde_json::from_value(get_json(&url).await?)?)
}

/// Current conditions + forecast.
pub async fn overview(api_base: String, lat: f64, lon: f64) -> Result<Overview> {
    let url = format!(
        "{}/api/weather/overview?lat={lat:.4}&lon={lon:.4}",
        api_base.trim_end_matches('/')
    );
    Ok(serde_json::from_value(get_json(&url).await?)?)
}

/// Storm cells around a point (radius in km).
pub async fn storm_cells(api_base: String, lat: f64, lon: f64, radius_km: f64) -> Result<Vec<StormCell>> {
    let url = format!(
        "{}/api/radar/storm-cells?lat={lat:.4}&lon={lon:.4}&radius={radius_km:.0}&refLat={lat:.4}&refLon={lon:.4}",
        api_base.trim_end_matches('/')
    );
    let cells: StormCells = serde_json::from_value(get_json(&url).await?)?;
    Ok(cells.cells)
}

/// SPC convective outlooks.
pub async fn spc(api_base: String) -> Result<Vec<SpcDay>> {
    let url = format!("{}/api/weather/spc-outlooks", api_base.trim_end_matches('/'));
    let mut days = parse_spc(&get_json(&url).await?);
    add_spc_intensity(&mut days).await;
    Ok(days)
}

/// SPC's hatched intensity areas (Conditional Intensity Groups CIG1-3, older SIGN areas) may not
/// come through the backend, which can keep only the percent areas: read them straight from SPC
/// and add them to each day's tornado / hail / wind (Day 3: severe) layer. Best effort: a file
/// that fails to load just leaves that layer unhatched.
async fn add_spc_intensity(days: &mut [SpcDay]) {
    const D12: [(&str, [&str; 2]); 3] = [("tornado", ["cigtorn", "sigtorn"]), ("hail", ["cighail", "sighail"]), ("wind", ["cigwind", "sigwind"])];
    const D3: [(&str, [&str; 2]); 1] = [("severe", ["cigprob", "sigprob"])];
    let mut jobs = Vec::new();
    for (di, day) in days.iter().enumerate() {
        let files: &[(&str, [&str; 2])] = match day.day {
            1 | 2 => &D12,
            3 => &D3,
            _ => continue,
        };
        for (key, names) in files {
            let Some(hi) = day.probabilities.iter().position(|h| h.key == *key) else { continue };
            // The backend may pass them through: then there is nothing to add.
            if day.probabilities[hi].areas.iter().any(|a| a.is_intensity()) {
                continue;
            }
            for name in names {
                jobs.push((di, hi, format!("https://www.spc.noaa.gov/products/outlook/day{}otlk_{name}.lyr.geojson", day.day)));
            }
        }
    }
    let fetched = futures_util::future::join_all(jobs.iter().map(|(_, _, url)| get_json(url))).await;
    for ((di, hi, _), result) in jobs.into_iter().zip(fetched) {
        if let Ok(v) = result {
            let areas = crate::data::parse_spc_intensity(&v);
            days[di].probabilities[hi].areas.extend(areas);
        }
    }
}

/// SPC Day 4-8 outlooks, straight from NOAA (the site API carries Days 1-3 only). A day that
/// fails to load is left out; all five failing is an error.
pub async fn spc_day48() -> Result<Vec<SpcDay>> {
    // SPC issues these once a day: reuse the last good pull for 30 minutes.
    static LAST: std::sync::Mutex<Option<(i64, Vec<SpcDay>)>> = std::sync::Mutex::new(None);
    let now = chrono::Utc::now().timestamp();
    if let Some((at, days)) = LAST.lock().ok().and_then(|l| l.clone()) {
        if now - at < 1800 {
            return Ok(days);
        }
    }
    let out = spc_day48_fetch().await?;
    if let Ok(mut l) = LAST.lock() {
        *l = Some((now, out.clone()));
    }
    Ok(out)
}

async fn spc_day48_fetch() -> Result<Vec<SpcDay>> {
    let mut out = Vec::new();
    let mut last_err = None;
    for day in 4u8..=8 {
        let url = format!("https://www.spc.noaa.gov/products/exper/day4-8/day{day}prob.lyr.geojson");
        match get_json(&url).await {
            Ok(v) => out.push(crate::data::parse_spc_day48(day, &v)),
            Err(e) => last_err = Some(e),
        }
    }
    match (out.is_empty(), last_err) {
        (true, Some(e)) => Err(e),
        _ => Ok(out),
    }
}

fn alerts_from(value: &serde_json::Value) -> Vec<Alert> {
    let mut alerts: Vec<Alert> = value
        .get("features")
        .and_then(|f| f.as_array())
        .into_iter()
        .flatten()
        .filter_map(Alert::from_feature)
        .collect();
    alerts.sort_by_key(|a| a.priority());
    alerts
}

/// Active NWS alerts for a point (the station's area).
pub async fn alerts_for_point(lat: f64, lon: f64) -> Result<Vec<Alert>> {
    let url = format!("https://api.weather.gov/alerts/active?point={lat:.4},{lon:.4}");
    let mut alerts = alerts_from(&get_json(&url).await?);
    for alert in alerts.iter_mut().filter(|a| a.polygons.is_empty() && !a.fips.is_empty()) {
        alert.polygons = crate::map::boundaries::county_rings(&alert.fips);
        alert.county_based = !alert.polygons.is_empty();
    }
    Ok(alerts)
}

/// Active NWS alerts with polygons for the map. `area` is "" (whole US) or state codes.
pub async fn alerts_for_map(area: String) -> Result<Vec<Alert>> {
    let area = area.replace(' ', "");
    let url = if area.is_empty() {
        "https://api.weather.gov/alerts/active?status=actual".to_string()
    } else {
        format!("https://api.weather.gov/alerts/active?status=actual&area={area}")
    };
    let mut alerts = alerts_from(&get_json(&url).await?);
    // Watches and most advisories carry no polygon, only their counties: draw those.
    for alert in alerts.iter_mut().filter(|a| a.polygons.is_empty() && !a.fips.is_empty()) {
        alert.polygons = crate::map::boundaries::county_rings(&alert.fips);
        alert.county_based = !alert.polygons.is_empty();
    }
    Ok(alerts.into_iter().filter(|a| !a.polygons.is_empty()).collect())
}

/// Lightning strikes from the site's Blitzortung relay (public feed).
pub async fn lightning(api_base: String) -> Result<Vec<crate::data::Strike>> {
    let url = format!("{}/api/public/lightning.json", api_base.trim_end_matches('/'));
    Ok(crate::data::parse_lightning(&get_json(&url).await?))
}

/// Online place lookup for what the built-in town list cannot answer: US ZIP codes
/// (zippopotam.us), counties (the cached county file) and small towns (US Census Bureau TIGERweb).
/// Returns (label, lat, lon).
pub async fn geocode(query: String) -> Result<Vec<(String, f64, f64)>> {
    let q = query.trim().to_string();
    if q.len() == 5 && q.chars().all(|c| c.is_ascii_digit()) {
        let v = get_json(&format!("https://api.zippopotam.us/us/{q}")).await?;
        let places = v.get("places").and_then(|p| p.as_array()).cloned().unwrap_or_default();
        return Ok(places
            .iter()
            .filter_map(|p| {
                let lat: f64 = p.get("latitude")?.as_str()?.parse().ok()?;
                let lon: f64 = p.get("longitude")?.as_str()?.parse().ok()?;
                let name = p.get("place name")?.as_str()?;
                let st = p.get("state abbreviation").and_then(|s| s.as_str()).unwrap_or("");
                Some((format!("{q}: {name}, {st}"), lat, lon))
            })
            .collect());
    }
    // "Dubois County, IN" -> name "Dubois County", state filter "IN".
    let (name, state) = match q.rsplit_once(',') {
        Some((n, s)) if s.trim().len() == 2 => (n.trim().to_string(), Some(s.trim().to_uppercase())),
        _ => (q.clone(), None),
    };
    let state_fips = state.as_ref().and_then(|s| crate::winter::STATES.iter().find(|x| x.1.eq_ignore_ascii_case(s)).map(|x| x.0));
    let mut out = counties_matching(&name, state_fips);
    // Census Bureau TIGERweb: incorporated places, then census-designated places.
    if let Some(clause) = census_where(&name, state_fips) {
        for layer in [4, 5] {
            let url = format!(
                "https://tigerweb.geo.census.gov/arcgis/rest/services/TIGERweb/Places_CouSub_ConCity_SubMCD/MapServer/{layer}/query?where={}&outFields=NAME,STATE,INTPTLAT,INTPTLON&returnGeometry=false&resultRecordCount=10&f=json",
                query_escape(&clause)
            );
            if let Ok(v) = get_json(&url).await {
                out.extend(census_places(&v));
            }
            if out.len() >= 10 {
                break;
            }
        }
    }
    out.truncate(10);
    Ok(out)
}

fn state_abbr(fips: &str) -> String {
    crate::winter::STATES.iter().find(|x| x.0 == fips).map(|x| x.1.to_string()).unwrap_or_else(|| fips.to_string())
}

/// Counties by name ("Dubois", "Dubois County", "Orleans Parish") from the cached county file.
fn counties_matching(name: &str, state_fips: Option<&str>) -> Vec<(String, f64, f64)> {
    let q = name.to_lowercase();
    let q = q.trim_end_matches(" county").trim_end_matches(" parish").trim().to_string();
    let Some(all) = crate::map::boundaries::counties_named() else { return Vec::new() };
    all.iter()
        .filter(|c| {
            let n = c.name.to_lowercase();
            let n = n.trim_end_matches(" county").trim_end_matches(" parish").trim();
            n == q && state_fips.is_none_or(|f| c.state == f)
        })
        .filter_map(|c| {
            let n = c.rings.iter().map(Vec::len).sum::<usize>();
            (n > 0).then(|| {
                let (x, y) = c.rings.iter().flatten().fold((0., 0.), |a, p| (a.0 + p.0, a.1 + p.1));
                let label = if c.name.to_lowercase().ends_with(" county") || c.name.to_lowercase().ends_with(" parish") { c.name.clone() } else { format!("{} County", c.name) };
                (format!("{label}, {}", state_abbr(&c.state)), y / n as f64, x / n as f64)
            })
        })
        .collect()
}

/// TIGERweb `where` clause for a place-name prefix (letters, digits, spaces, . ' - only).
fn census_where(name: &str, state_fips: Option<&str>) -> Option<String> {
    let safe: String = name.chars().filter(|c| c.is_alphanumeric() || " .'-".contains(*c)).collect::<String>().trim().to_uppercase();
    if safe.len() < 2 {
        return None;
    }
    let mut clause = format!("UPPER(BASENAME) LIKE '{}%'", safe.replace('\'', "''"));
    if let Some(f) = state_fips {
        clause.push_str(&format!(" AND STATE='{f}'"));
    }
    Some(clause)
}

fn query_escape(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// (label, lat, lon) from a TIGERweb answer: "Ferdinand city" → "Ferdinand, IN".
fn census_places(v: &serde_json::Value) -> Vec<(String, f64, f64)> {
    v.get("features")
        .and_then(|f| f.as_array())
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let a = f.get("attributes")?;
            let name = a.get("NAME")?.as_str()?;
            // Drop the trailing kind word ("city", "town", "village", "CDP").
            let name = match name.rsplit_once(' ') {
                Some((base, kind)) if kind == "CDP" || kind.chars().all(|c| c.is_ascii_lowercase()) => base,
                _ => name,
            };
            let lat: f64 = a.get("INTPTLAT")?.as_str()?.trim().parse().ok()?;
            let lon: f64 = a.get("INTPTLON")?.as_str()?.trim().parse().ok()?;
            Some((format!("{name}, {}", state_abbr(a.get("STATE")?.as_str()?)), lat, lon))
        })
        .collect()
}

#[cfg(test)]
mod census_tests {
    #[test]
    fn reads_tigerweb_places_and_builds_safe_queries() {
        let v: serde_json::Value = serde_json::from_str(r#"{"features":[{"attributes":{"NAME":"Ferdinand city","STATE":"18","INTPTLAT":"+38.2238","INTPTLON":"-086.8604"}},{"attributes":{"NAME":"St. Anthony CDP","STATE":"18","INTPTLAT":"+38.3220","INTPTLON":"-086.8220"}}]}"#).unwrap();
        let p = super::census_places(&v);
        assert_eq!(p[0].0, "Ferdinand, IN");
        assert!((p[0].1 - 38.2238).abs() < 1e-6 && (p[0].2 + 86.8604).abs() < 1e-6);
        assert_eq!(p[1].0, "St. Anthony, IN");
        assert_eq!(super::census_where("O'Fallon", Some("17")).unwrap(), "UPPER(BASENAME) LIKE 'O''FALLON%' AND STATE='17'");
        assert_eq!(super::census_where("x;DROP", None).unwrap(), "UPPER(BASENAME) LIKE 'XDROP%'");
        assert!(super::census_where("'", None).is_none());
    }
}

/// Active SPC mesoscale discussions (NOAA map services; no DCWeather route exists for these).
pub async fn mesoscale() -> Result<Vec<crate::data::MesoDiscussion>> {
    // Two SPC sources, merged by MD number: the NOAA map service (outlines of the active MDs)
    // and the SPC discussion page itself (the text: areas, concerning, watch chance, valid,
    // summary, LAT...LON). Either one alone is enough.
    let service = get_json(
        "https://mapservices.weather.noaa.gov/vector/rest/services/outlooks/spc_mesoscale_discussion/MapServer/0/query?where=1%3D1&outFields=*&f=geojson",
    )
    .await
    .map(|v| crate::data::parse_mesoscale(&v));
    let mut numbers: Vec<u32> = match get_logged("https://www.spc.noaa.gov/products/md/", Duration::from_secs(20)).await {
        Ok(r) => crate::data::spc_md_numbers(&r.text().await.unwrap_or_default()),
        Err(_) => Vec::new(),
    };
    numbers.truncate(12);
    let mut out: Vec<crate::data::MesoDiscussion> = service.as_ref().map(|v| v.clone()).unwrap_or_default();
    for md in out.iter_mut() {
        md.number = md.name.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0);
        if md.number > 0 && !numbers.contains(&md.number) {
            numbers.push(md.number);
        }
    }
    if service.is_err() && numbers.is_empty() {
        return service;
    }
    let now = chrono::Utc::now().timestamp();
    for n in numbers {
        let url = format!("https://www.spc.noaa.gov/products/md/md{n:04}.html");
        let Ok(r) = get_logged(&url, Duration::from_secs(20)).await else { continue };
        let Some(text) = crate::data::spc_pre_text(&r.text().await.unwrap_or_default()) else { continue };
        let parsed = crate::data::parse_md_text(&text);
        if let Some(md) = out.iter_mut().find(|m| m.number == n) {
            let rings = std::mem::take(&mut md.rings);
            *md = crate::data::MesoDiscussion { rings: if rings.is_empty() { parsed.rings.clone() } else { rings }, ..parsed };
        } else if parsed.number > 0 && parsed.active_at(now) && parsed.valid_to.is_some() {
            out.push(parsed);
        }
    }
    out.retain(|m| m.active_at(now));
    out.sort_by(|a, b| b.number.cmp(&a.number));
    Ok(out)
}

/// NWS Local Storm Reports for the last 24 hours (Iowa Environmental Mesonet).
pub async fn storm_reports() -> Result<Vec<crate::data::StormReport>> {
    let value = get_json("https://mesonet.agron.iastate.edu/geojson/lsr.geojson?hours=24").await?;
    Ok(crate::data::parse_lsr(&value))
}

/// Airport observations (METAR) inside a box, through the broadcaster relay.
pub async fn metars(south: f64, west: f64, north: f64, east: f64) -> Result<Vec<crate::data::Metar>> {
    let path = format!("aviation/metar?bbox={south:.2},{west:.2},{north:.2},{east:.2}");
    let value: serde_json::Value = broadcaster_route(&path, Duration::from_secs(30)).await?.json().await?;
    Ok(crate::data::parse_metars(&value))
}

/// Traffic events. OpenWX ships no state DOT feed (each state's feed needs its own credentials),
/// so this makes no request and returns nothing. Road closures the EOC adds by hand still show.
/// The parser stays for a future traffic-feed setting (backlog).
pub async fn road_events(_api_base: String) -> Result<Vec<crate::data::RoadEvent>> {
    Ok(Vec::new())
}

/// Plain GET of bytes (update downloads use their own streaming path).
pub async fn get_bytes(url: &str) -> Result<Vec<u8>> {
    let response = get_logged(url, Duration::from_secs(25)).await?;
    Ok(response.bytes().await?.to_vec())
}

/// Round-trip check of the radar proxy, for Settings → Test connection.
pub async fn test_connection(api_base: String) -> Result<String> {
    let started = std::time::Instant::now();
    let index = radar_index(api_base).await?;
    let ms = started.elapsed().as_millis();
    let latest = index
        .latest_past()
        .map(|f| {
            chrono::DateTime::from_timestamp(f.time, 0)
                .map(|t| t.with_timezone(&chrono::Local).format("%-I:%M %p").to_string())
                .unwrap_or_default()
        })
        .unwrap_or_else(|| "none".into());
    Ok(format!(
        "Radar proxy OK in {ms} ms - {} frames, latest {latest}",
        index.radar.past.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every station, and every HeatRisk sample, counts as one feed: one log line, not hundreds.
    #[test]
    fn relay_refusals_group_by_feed() {
        let a = relay_route_key("https://api.weather.gov/stations/KHNB/observations/latest");
        let b = relay_route_key("https://api.weather.gov/stations/KEVV/observations/latest");
        assert_eq!(a, b);
        assert_eq!(a, "api.weather.gov /stations …/latest");
        let s1 = relay_route_key("https://mapservices.weather.noaa.gov/experimental/rest/services/NWS_HeatRisk/ImageServer/getSamples?geometry=1");
        let s2 = relay_route_key("https://mapservices.weather.noaa.gov/experimental/rest/services/NWS_HeatRisk/ImageServer/getSamples?geometry=2");
        let q = relay_route_key("https://mapservices.weather.noaa.gov/experimental/rest/services/NWS_HeatRisk/ImageServer/query?f=json");
        assert_eq!(s1, s2);
        assert_ne!(s1, q);
    }

    #[test]
    fn large_public_files_skip_the_relay() {
        assert!(too_large_for_relay("https://www.spc.noaa.gov/wcm/data/1950-2025_all_tornadoes.csv"));
        assert!(too_large_for_relay("https://mapservices.weather.noaa.gov/vector/rest/services/precip/wpc_qpf/MapServer/9/query?where=1%3D1&returnGeometry=true&outSR=4326&f=json"));
        // Generalised GeoJSON stays small; other feeds keep using the relay.
        assert!(!too_large_for_relay("https://mapservices.weather.noaa.gov/vector/rest/services/precip/wpc_qpf/MapServer/9/query?where=1%3D1&f=geojson"));
        assert!(!too_large_for_relay("https://api.weather.gov/alerts/active"));
        assert!(!too_large_for_relay("https://www.spc.noaa.gov/products/outlook/day1otlk.html"));
    }

    /// Live: the two feeds from the repeated bug reports, read the way the app reads them with
    /// a hosted relay as the backend (OPENWX_TEST_RELAY), with no errors logged.
    #[test]
    #[ignore = "network"]
    fn relay_cap_feeds_arrive_with_the_site_backend() {
        let Ok(base) = std::env::var("OPENWX_TEST_RELAY") else { return };
        set_api_base(&base);
        runtime().block_on(async {
            for url in [
                "https://mapservices.weather.noaa.gov/vector/rest/services/precip/wpc_qpf/MapServer/9/query?where=1%3D1&outFields=objectid,product,valid_time,qpf,units,issue_time,start_time,end_time&returnGeometry=true&outSR=4326&f=json",
                "https://mapservices.weather.noaa.gov/vector/rest/services/precip/wpc_qpf/MapServer/10/query?where=1%3D1&outFields=objectid,product,valid_time,qpf,units,issue_time,start_time,end_time&returnGeometry=true&outSR=4326&f=json",
                "https://mapservices.weather.noaa.gov/vector/rest/services/precip/wpc_qpf/MapServer/11/query?where=1%3D1&outFields=objectid,product,valid_time,qpf,units,issue_time,start_time,end_time&returnGeometry=true&outSR=4326&f=json",
                "https://www.spc.noaa.gov/wcm/data/1950-2025_all_tornadoes.csv",
            ] {
                let response = get_logged(url, Duration::from_secs(60)).await.unwrap_or_else(|e| panic!("{url}: {e}"));
                let bytes = response.bytes().await.expect("body");
                // NOAA ArcGIS sometimes answers 200 with {"status":"error"} during its own outages;
                // that is NOAA, not the relay. The tornado file has no such mode.
                let noaa_outage = bytes.starts_with(br#"{"status":"error""#);
                assert!(noaa_outage || bytes.len() > 1024 * 1024, "{url}: only {} bytes", bytes.len());
                if noaa_outage { eprintln!("NOAA ArcGIS outage (not the relay): {url}"); }
            }
        });
        assert_eq!(crate::devlog::counts().0, 0, "errors were logged");
    }

    #[test]
    fn breaker_trips_after_three_failures_and_resets() {
        use super::{Breaker, BreakerEvent};
        let mut b = Breaker::default();
        let h = "mesonet.example";
        assert_eq!(b.record(h, false, 0), BreakerEvent::None);
        assert_eq!(b.record(h, false, 1), BreakerEvent::None);
        assert!(b.down_until(h, 1).is_none());
        // Third failure: down for 5 minutes, announced once.
        assert_eq!(b.record(h, false, 2), BreakerEvent::WentDown(302));
        assert_eq!(b.down_until(h, 100), Some(302));
        assert!(b.down_until("other.example", 100).is_none());
        // After the window a probe is allowed; failing again re-arms silently.
        assert!(b.down_until(h, 302).is_none());
        assert_eq!(b.record(h, false, 303), BreakerEvent::None);
        assert_eq!(b.down_until(h, 304), Some(603));
        // Success: back up, one "answers again", count reset.
        assert_eq!(b.record(h, true, 700), BreakerEvent::CameBack);
        assert!(b.down_until(h, 701).is_none());
        assert_eq!(b.record(h, false, 702), BreakerEvent::None);
        assert_eq!(b.record(h, true, 703), BreakerEvent::None);
        assert_eq!(b.record(h, false, 704), BreakerEvent::None);
        assert_eq!(b.record(h, false, 705), BreakerEvent::None);
        assert!(b.down_until(h, 705).is_none(), "success reset the count");
    }
}
