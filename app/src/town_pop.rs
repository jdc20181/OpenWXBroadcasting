//! Chance of precipitation for the town plates on the Rain, snow or wintry mix map (CWXB-115):
//! "RAIN 40%". The models the map reads (HRRR, GFS) are single runs with no probability, so the
//! chance comes from the NWS hourly forecast for each town (a real forecast probability), at the
//! hour the map shows. Fetched in the background, cached an hour; a town without one yet just
//! shows RAIN / MIX / SNOW.

use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

/// Towns asked for at once (a map shows at most a couple of dozen plates).
const MAX_PER_ROUND: usize = 16;
const KEEP: Duration = Duration::from_secs(3600);
/// A town whose fetch failed isn't asked again for this long.
const RETRY: Duration = Duration::from_secs(600);

type Key = (i32, i32);

#[derive(Default)]
struct Cache {
    hours: HashMap<Key, (Instant, Vec<(i64, f32)>)>,
    failed: HashMap<Key, Instant>,
    wanted: HashSet<Key>,
    busy: bool,
}

fn cache() -> &'static Mutex<Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(Cache::default()))
}

fn key(lat: f64, lon: f64) -> Key {
    ((lat * 100.0).round() as i32, (lon * 100.0).round() as i32)
}

/// The chance (%) at `lat`, `lon` for the hour holding `ts`, if fetched. Marks the town as
/// wanted otherwise (the app tick fetches it).
pub fn chance(lat: f64, lon: f64, ts: i64) -> Option<u8> {
    let k = key(lat, lon);
    let mut c = cache().lock().ok()?;
    match c.hours.get(&k) {
        Some((at, hours)) if at.elapsed() < KEEP => pop_at(hours, ts),
        _ => {
            if c.failed.get(&k).is_none_or(|t| t.elapsed() >= RETRY) {
                c.wanted.insert(k);
            }
            None
        }
    }
}

/// The hour that holds `ts` (hourly periods start on the hour).
pub fn pop_at(hours: &[(i64, f32)], ts: i64) -> Option<u8> {
    hours.iter().rev().find(|(t, _)| *t <= ts && ts < t + 3600).map(|(_, p)| p.round().clamp(0.0, 100.0) as u8)
}

/// Fetches the towns the plates asked for (call from the app tick; returns at once).
pub fn fetch_wanted() {
    let batch: Vec<Key> = {
        let Ok(mut c) = cache().lock() else { return };
        if c.busy || c.wanted.is_empty() {
            return;
        }
        c.busy = true;
        let batch: Vec<Key> = c.wanted.iter().take(MAX_PER_ROUND).copied().collect();
        for k in &batch {
            c.wanted.remove(k);
        }
        batch
    };
    let _ = crate::net::spawn(async move {
        for k in batch {
            let (lat, lon) = (k.0 as f64 / 100.0, k.1 as f64 / 100.0);
            let result = crate::homecast::fetch(lat, lon).await;
            if let Ok(mut c) = cache().lock() {
                match result {
                    Ok(hours) => {
                        c.hours.insert(k, (Instant::now(), hours.iter().map(|h| (h.t, h.pop)).collect()));
                    }
                    Err(e) => {
                        log::debug!("town chance of rain {lat:.2},{lon:.2}: {e}");
                        c.failed.insert(k, Instant::now());
                    }
                }
            }
        }
        if let Ok(mut c) = cache().lock() {
            c.busy = false;
        }
    });
}

/// "RAIN" -> "RAIN 40%" (no change below 5% or without a chance yet).
pub fn label(kind: &str, chance: Option<u8>) -> String {
    match chance {
        Some(p) if p >= 5 => format!("{kind} {p}%"),
        _ => kind.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hour_lookup_and_labels() {
        let hours = [(3600, 10.0), (7200, 40.0), (10800, 70.0)];
        assert_eq!(pop_at(&hours, 7200), Some(40));
        assert_eq!(pop_at(&hours, 9000), Some(40));
        assert_eq!(pop_at(&hours, 10800), Some(70));
        assert_eq!(pop_at(&hours, 100), None);
        assert_eq!(pop_at(&hours, 20000), None);
        assert_eq!(label("RAIN", Some(40)), "RAIN 40%");
        assert_eq!(label("SNOW", Some(3)), "SNOW");
        assert_eq!(label("MIX", None), "MIX");
    }

    #[test]
    fn unknown_towns_are_queued_once() {
        assert_eq!(chance(12.34, -56.78, 0), None);
        let c = cache().lock().unwrap();
        assert!(c.wanted.contains(&key(12.34, -56.78)));
    }
}
