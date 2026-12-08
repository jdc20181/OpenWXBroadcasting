//! On-map current conditions box (On-Air tab; off by default): temperature, condition icon,
//! feels-like, wind and humidity for a city: the station home, or a city picked live on the
//! On-Air tab. Data: the backend overview (NWS latest observation for the point), the same
//! feed as the map's inspect card. "--" when there is no data. Draggable ("conditions").

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::data::Current;

pub const W: f32 = 420.0;
pub const H: f32 = 150.0;

#[derive(Default)]
struct State {
    label: String,
    at: (f64, f64),
    current: Option<Current>,
    fetched: Option<Instant>,
    loading: bool,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// The city shown: the picked one, or home.
pub fn city(settings: &crate::config::Settings) -> (String, f64, f64) {
    if !settings.conditions_city.trim().is_empty() && (settings.conditions_lat != 0.0 || settings.conditions_lon != 0.0) {
        (settings.conditions_city.clone(), settings.conditions_lat, settings.conditions_lon)
    } else {
        (settings.home_label.clone(), settings.home.lat, settings.home.lon)
    }
}

/// Fetch when the city changed or every 10 minutes (called on the app tick while shown).
pub fn refresh(settings: &crate::config::Settings) {
    let (label, lat, lon) = city(settings);
    let api = settings.api_base.clone();
    {
        let Ok(mut s) = state().lock() else { return };
        let moved = s.at != (lat, lon);
        if moved {
            s.label = label.clone();
            s.at = (lat, lon);
            s.current = None;
            s.fetched = None;
        }
        if s.loading || s.fetched.is_some_and(|t| t.elapsed() < Duration::from_secs(600)) {
            return;
        }
        s.loading = true;
    }
    crate::net::spawn(async move {
        let result = crate::net::overview(api, lat, lon).await;
        if let Ok(mut s) = state().lock() {
            s.loading = false;
            if s.at == (lat, lon) {
                s.fetched = Some(Instant::now());
                match result {
                    Ok(o) => s.current = Some(o.current),
                    Err(e) => log::warn!("conditions box: {e}"),
                }
            }
        }
    });
}

/// What the box shows now.
pub fn snapshot() -> (String, Option<Current>) {
    state().lock().map(|s| (s.label.clone(), s.current.clone())).unwrap_or_default()
}

/// (temperature, feels-like, wind, humidity) text, "--" for anything missing.
pub fn values(c: Option<&Current>) -> (String, String, String, String) {
    let deg = |v: Option<f64>| v.map(|v| format!("{:.0}°", v)).unwrap_or_else(|| "--".into());
    let temp = deg(c.and_then(|c| c.temperature_f));
    let feels = deg(c.and_then(|c| c.feels_like_f()));
    let wind = match c.and_then(|c| c.wind_speed_mph) {
        Some(s) if s < 1.0 => "Calm".to_string(),
        Some(s) => {
            let dir = c.and_then(|c| c.wind_direction_cardinal.clone()).unwrap_or_default();
            format!("{dir} {s:.0} mph").trim().to_string()
        }
        None => "--".into(),
    };
    let rh = c.and_then(|c| c.relative_humidity).map(|v| format!("{v:.0}%")).unwrap_or_else(|| "--".into());
    (temp, feels, wind, rh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_data_shows_dashes() {
        assert_eq!(values(None), ("--".into(), "--".into(), "--".into(), "--".into()));
    }

    #[test]
    fn values_format() {
        let c = Current { temperature_f: Some(71.6), wind_chill_f: None, heat_index_f: Some(75.2), wind_speed_mph: Some(9.6), wind_direction_cardinal: Some("SW".into()), relative_humidity: Some(54.4), ..Default::default() };
        assert_eq!(values(Some(&c)), ("72°".into(), "75°".into(), "SW 10 mph".into(), "54%".into()));
        let calm = Current { wind_speed_mph: Some(0.0), ..Default::default() };
        assert_eq!(values(Some(&calm)).2, "Calm");
    }

    #[test]
    fn home_when_no_city_picked() {
        let mut s = crate::config::Settings::default();
        s.home_label = "Home Town".into();
        assert_eq!(city(&s).0, "Home Town");
        s.conditions_city = "Evansville, IN".into();
        s.conditions_lat = 37.97;
        s.conditions_lon = -87.57;
        assert_eq!(city(&s), ("Evansville, IN".into(), 37.97, -87.57));
    }
}
