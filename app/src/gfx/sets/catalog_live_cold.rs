// "Cold weather advisory vs extreme cold warning": each county coloured by its NWS office, with
// that office's published Cold Weather Advisory / Extreme Cold Warning criteria (included into
// catalog_completion.rs). Which office serves each county comes from api.weather.gov.

/// Published criteria (air temperature or wind chill, °F) checked against each office's own
/// criteria page on 2026-11-26. Offices not listed show "see the office's criteria page".
const COLD_CRITERIA: &[(&str, &str, &str, &str)] = &[
    // (office, advisory, warning, source page)
    ("IND", "-10°F to -19°F", "-20°F or colder", "weather.gov/ind/criteria"),
    ("LMK", "-5°F to -15°F", "-15°F or colder", "weather.gov/lmk (2024 criteria sheet)"),
    ("ILN", "-5°F or -10°F (by area)", "-15°F or -20°F (by area)", "weather.gov/iln/criteria-winter"),
    ("LOT", "-20°F to -29°F", "-30°F or colder", "weather.gov/lot/headlines"),
];

fn county_offices() -> &'static std::sync::RwLock<std::collections::HashMap<String, String>> {
    static S: std::sync::OnceLock<std::sync::RwLock<std::collections::HashMap<String, String>>> = std::sync::OnceLock::new();
    S.get_or_init(|| std::sync::RwLock::new(std::collections::HashMap::new()))
}
fn fetched_states() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static S: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    S.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

/// Load which NWS office serves each county, for the states around home (once per session).
pub(super) async fn refresh_county_offices(home: crate::config::GeoView) {
    let mut settings = Settings::default();
    settings.home = home;
    let scope = super::observed::report_scope(&settings, super::observed::Coverage::Region);
    let Some(all) = crate::map::boundaries::counties_named() else { return };
    let mut states: Vec<String> = board::selected(&all, &scope).iter().map(|c| c.state.clone()).collect();
    states.extend(super::comparison::scope(&settings, Layout::Compare).states);
    states.sort();
    states.dedup();
    for fips in states {
        if fetched_states().lock().map(|s| s.contains(&fips)).unwrap_or(true) {
            continue;
        }
        let Some(&(_, code, _)) = crate::winter::STATES.iter().find(|s| s.0 == fips) else { continue };
        let Ok(v) = crate::net::get_json(&format!("https://api.weather.gov/zones?type=county&area={code}")).await else { continue };
        let mut found = Vec::new();
        for f in v.get("features").and_then(|f| f.as_array()).into_iter().flatten() {
            let p = &f["properties"];
            let (Some(id), Some(cwa)) = (p["id"].as_str(), p["cwa"].as_array().and_then(|a| a.first()).and_then(|c| c.as_str())) else { continue };
            // "INC037" -> state FIPS + county number.
            if id.len() == 6 && id[3..].bytes().all(|b| b.is_ascii_digit()) {
                found.push((format!("{fips}{}", &id[3..]), cwa.to_string()));
            }
        }
        if found.is_empty() {
            continue;
        }
        if let Ok(mut m) = county_offices().write() {
            m.extend(found);
        }
        if let Ok(mut s) = fetched_states().lock() {
            s.insert(fips);
        }
    }
}

fn cold_criteria(s: Spec, c: &LiveCtx) -> Option<Input> {
    let offices = county_offices().read().ok()?.clone();
    let mut sc = scene(s, c, "", &[], "Cold Weather Advisory vs Extreme Cold Warning", "Criteria in effect since Oct 1, 2024", "Air temperature or wind chill • Each county uses its NWS office's criteria");
    let all = crate::map::boundaries::counties_named()?;
    let counties = board::selected(&all, &sc.scope);
    let mut used: Vec<String> = Vec::new();
    for county in &counties {
        if let Some(o) = offices.get(&county.fips) {
            if !used.contains(o) {
                used.push(o.clone());
            }
        }
    }
    if used.is_empty() || counties.iter().filter(|c| offices.contains_key(&c.fips)).count() * 10 < counties.len() * 8 {
        return None;
    }
    // Most counties first, so the home office leads.
    used.sort_by_key(|o| std::cmp::Reverse(counties.iter().filter(|c| offices.get(&c.fips) == Some(o)).count()));
    used.truncate(8);
    const COLORS: [&str; 8] = ["#55D5F9", "#8A5AFF", "#37BE83", "#FFBA42", "#F05050", "#B8E0C1", "#70C8FF", "#C27FE0"];
    let crit = |o: &str| COLD_CRITERIA.iter().find(|c| c.0 == o);
    sc.legend = used.iter().enumerate().map(|(i, o)| board::Band {
        label: cut(match crit(o) { Some(c) => format!("NWS {o} • Adv {} • Warn {}", c.1.replace("°F", ""), c.2.replace("°F", "")), None => format!("NWS {o} • see weather.gov/{}", o.to_lowercase()) }, 55),
        color: COLORS[i].into(),
    }).collect();
    sc.legend_title = "NWS office • advisory and warning criteria (°F)".into();
    sc.panels[0].counties = Some(counties.iter().filter_map(|c| Some((c.fips.clone(), used.iter().position(|o| Some(o) == offices.get(&c.fips))?))).collect());
    sc.panels[0].summary_title = "Office • Advisory / Warning".into();
    sc.panels[0].summary = Some(used.iter().take(7).map(|o| (format!("NWS {o}"), cut(crit(o).map(|c| format!("{} / {}", c.1, c.2)).unwrap_or_else(|| "See office criteria page".into()), 38))).collect());
    let mut f = frame("Cold Weather Advisory vs Extreme Cold Warning", "Criteria in effect since Oct 1, 2024", "Published office criteria • Current NWS alerts govern • Thresholds vary by office", "°F");
    f.scene = Some(sc);
    let sources: Vec<&str> = used.iter().filter_map(|o| crit(o).map(|c| c.3)).collect();
    input(s, cut(format!("NWS office criteria: {}", sources.join(", ")), 240), "Checked Nov 26, 2026", vec![f])
}
