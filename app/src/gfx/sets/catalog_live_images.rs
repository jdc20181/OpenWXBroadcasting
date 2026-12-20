// Official NOAA still images for the catalog's imagery graphics (included into
// catalog_completion.rs). Downloaded with the 15-minute set refresh and kept in memory only.

const GOES_EAST: &str = "https://cdn.star.nesdis.noaa.gov/GOES19/ABI";
const GOES_WEST: &str = "https://cdn.star.nesdis.noaa.gov/GOES18/ABI";

fn live_images() -> &'static std::sync::RwLock<std::collections::HashMap<String, (std::sync::Arc<Pixmap>, i64)>> {
    static S: std::sync::OnceLock<std::sync::RwLock<std::collections::HashMap<String, (std::sync::Arc<Pixmap>, i64)>>> = std::sync::OnceLock::new();
    S.get_or_init(|| std::sync::RwLock::new(std::collections::HashMap::new()))
}

/// A downloaded image by its media name, while it is less than 3 hours old.
fn live_image(name: &str) -> Option<std::sync::Arc<Pixmap>> {
    let (img, at) = live_images().read().ok()?.get(name)?.clone();
    (chrono::Utc::now().timestamp() - at < 3 * 3600).then_some(img)
}
fn live_image_time(name: &str) -> Option<i64> {
    live_images().read().ok()?.get(name).map(|v| v.1)
}

/// Nearest GOES regional sector to home: (code, satellite base URL).
fn goes_sector(lat: f64, lon: f64) -> (&'static str, &'static str) {
    const SECTORS: [(&str, f64, f64, bool); 10] = [("pnw", 45.5, -120.5, true), ("psw", 35.5, -118.0, true), ("nr", 45.0, -108.0, false), ("sr", 35.0, -107.0, false), ("umv", 44.0, -93.0, false), ("smv", 34.0, -91.0, false), ("sp", 32.0, -99.0, false), ("cgl", 42.0, -85.0, false), ("ne", 42.0, -74.0, false), ("se", 31.0, -83.0, false)];
    let best = SECTORS.iter().min_by(|a, b| {
        let d = |s: &(&str, f64, f64, bool)| (s.1 - lat).powi(2) + ((s.2 - lon) * lat.to_radians().cos()).powi(2);
        d(a).total_cmp(&d(b))
    }).unwrap();
    (best.0, if best.3 { GOES_WEST } else { GOES_EAST })
}

/// (media name, URL, credit) for everything the imagery graphics use.
fn image_sources(home: crate::config::GeoView) -> Vec<(String, String, &'static str)> {
    let (sector, base) = goes_sector(home.lat, home.lon);
    let mut v = vec![
        ("live-goes-conus-geocolor".to_string(), format!("{GOES_EAST}/CONUS/GEOCOLOR/1250x750.jpg"), "NOAA GOES-19 GeoColor (NESDIS STAR)"),
        ("live-goes-conus-ir".to_string(), format!("{GOES_EAST}/CONUS/13/1250x750.jpg"), "NOAA GOES-19 infrared band 13 (NESDIS STAR)"),
        ("live-goes-conus-wv".to_string(), format!("{GOES_EAST}/CONUS/09/1250x750.jpg"), "NOAA GOES-19 water vapour band 9 (NESDIS STAR)"),
        ("live-goes-region-geocolor".to_string(), format!("{base}/SECTOR/{sector}/GEOCOLOR/1200x1200.jpg"), "NOAA GOES GeoColor regional sector (NESDIS STAR)"),
        ("live-goes-region-ir".to_string(), format!("{base}/SECTOR/{sector}/13/1200x1200.jpg"), "NOAA GOES infrared regional sector (NESDIS STAR)"),
        ("live-wpc-surface".to_string(), "https://www.wpc.ncep.noaa.gov/sfc/namussfcwbg.gif".to_string(), "NOAA Weather Prediction Center surface analysis"),
        ("live-wpc-fronts-1".to_string(), "https://www.wpc.ncep.noaa.gov/basicwx/92fndfd.gif".to_string(), "NOAA WPC forecast fronts and weather, Day 1"),
        ("live-wpc-fronts-2".to_string(), "https://www.wpc.ncep.noaa.gov/basicwx/94fndfd.gif".to_string(), "NOAA WPC forecast fronts and weather, Day 2"),
        ("live-wpc-fronts-3".to_string(), "https://www.wpc.ncep.noaa.gov/basicwx/98fndfd.gif".to_string(), "NOAA WPC forecast fronts and weather, Day 3"),
        // CWXB-62: WPC medium-range fronts, Days 4-7.
        ("live-wpc-fronts-4".to_string(), "https://www.wpc.ncep.noaa.gov/medr/9khwbg_conus.gif".to_string(), "NOAA WPC forecast fronts and pressures, Day 4"),
        ("live-wpc-fronts-5".to_string(), "https://www.wpc.ncep.noaa.gov/medr/9lhwbg_conus.gif".to_string(), "NOAA WPC forecast fronts and pressures, Day 5"),
        ("live-wpc-fronts-6".to_string(), "https://www.wpc.ncep.noaa.gov/medr/9mhwbg_conus.gif".to_string(), "NOAA WPC forecast fronts and pressures, Day 6"),
        ("live-wpc-fronts-7".to_string(), "https://www.wpc.ncep.noaa.gov/medr/9nhwbg_conus.gif".to_string(), "NOAA WPC forecast fronts and pressures, Day 7"),
        ("live-nhc-atlantic".to_string(), "https://www.nhc.noaa.gov/xgtwo/two_atl_7d0.png".to_string(), "NOAA National Hurricane Center 7-day outlook, Atlantic"),
        ("live-nhc-pacific".to_string(), "https://www.nhc.noaa.gov/xgtwo/two_pac_7d0.png".to_string(), "NOAA National Hurricane Center 7-day outlook, eastern Pacific"),
    ];
    v.dedup_by(|a, b| a.1 == b.1);
    v
}

fn decode_image(bytes: &[u8]) -> Option<Pixmap> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 || w > 6000 || h > 6000 {
        return None;
    }
    let mut data = img.into_raw();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u16;
        if a < 255 {
            px[0] = ((px[0] as u16 * a) / 255) as u8;
            px[1] = ((px[1] as u16 * a) / 255) as u8;
            px[2] = ((px[2] as u16 * a) / 255) as u8;
        }
    }
    Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(w, h)?)
}

/// Download the images (each only when older than 10 minutes). Failures keep the last copy.
pub(super) async fn refresh_images(home: crate::config::GeoView) {
    refresh_county_offices(home).await;
    refresh_mrms(home).await;
    refresh_aq(home).await;
    // Slow (about 25 s per 100 points), so it runs on its own.
    tokio::spawn(refresh_ndfd(home));
    let now = chrono::Utc::now().timestamp();
    for (name, url, _) in image_sources(home) {
        if live_image_time(&name).is_some_and(|t| now - t < 600) {
            continue;
        }
        let Some(bytes) = super::report_feed::get_bytes(&url, std::time::Duration::from_secs(30)).await else { continue };
        let Some(img) = tokio::task::spawn_blocking(move || decode_image(&bytes)).await.ok().flatten() else { continue };
        if let Ok(mut m) = live_images().write() {
            m.insert(name, (std::sync::Arc::new(img), chrono::Utc::now().timestamp()));
        }
    }
}

/// The image name for an imagery graphic, if one of the downloaded images fits it.
fn imagery_media(s: Spec, home: crate::config::GeoView) -> Option<(String, &'static str)> {
    let t = base_title(s.title);
    let national = matches!(s.scope, "National" | "Multi-state");
    let name = match (t, s.period) {
        ("Satellite now" | "GeoColor / true colour loop", _) => if national { "live-goes-conus-geocolor" } else { "live-goes-region-geocolor" },
        ("Visible / IR / water vapour", _) => if national { "live-goes-conus-ir" } else { "live-goes-region-ir" },
        ("Surface analysis", _) => "live-wpc-surface",
        ("Surface forecast fronts", "Day 1") => "live-wpc-fronts-1",
        ("Surface forecast fronts", "Day 2") => "live-wpc-fronts-2",
        ("Surface forecast fronts", "Day 3") => "live-wpc-fronts-3",
        ("Surface forecast fronts", "Day 4") => "live-wpc-fronts-4",
        ("Surface forecast fronts", "Day 5") => "live-wpc-fronts-5",
        ("Surface forecast fronts", "Day 6") => "live-wpc-fronts-6",
        ("Surface forecast fronts", "Day 7") => "live-wpc-fronts-7",
        ("Tropical outlook", _) => if s.scope == "Eastern Pacific" { "live-nhc-pacific" } else { "live-nhc-atlantic" },
        _ => return None,
    };
    let credit = image_sources(home).into_iter().find(|v| v.0 == name).map(|v| v.2)?;
    Some((name.to_string(), credit))
}

/// CWXB-62: a fronts map over several days ("Days 4-5", "Days 1-7") is one frame per day.
fn front_days(s: Spec) -> Option<std::ops::RangeInclusive<u8>> {
    if base_title(s.title) != "Surface forecast fronts" {
        return None;
    }
    let (a, b) = s.period.strip_prefix("Days ")?.split_once('-')?;
    let (a, b): (u8, u8) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (1 <= a && a < b && b <= 7).then_some(a..=b)
}

fn imagery(s: Spec, c: &LiveCtx) -> Option<Input> {
    if let Some(days) = front_days(s) {
        let sources = image_sources(c.settings.home);
        let mut frames = Vec::new();
        let mut first_at = None;
        for d in days {
            let name = format!("live-wpc-fronts-{d}");
            let (Some(at), Some(_)) = (live_image_time(&name), live_image(&name)) else { continue };
            first_at.get_or_insert(at);
            let credit = sources.iter().find(|v| v.0 == name).map(|v| v.2).unwrap_or("NOAA Weather Prediction Center");
            let mut f = frame(&format!("Fronts: Day {d}"), &format!("Day {d} • image from {}", when(local(at))), "Latest image • Downloaded every 10 minutes", "");
            f.media = name;
            f.credit = credit.to_string();
            frames.push(f);
        }
        if frames.len() < 2 {
            return None;
        }
        let valid = format!("{} • {} days", s.period, frames.len());
        return input(s, "NOAA Weather Prediction Center", valid, frames);
    }
    let (name, credit) = imagery_media(s, c.settings.home)?;
    let at = live_image_time(&name)?;
    live_image(&name)?;
    let t = base_title(s.title);
    let valid = format!("Image from {}", when(local(at)));
    let mut f = frame(t, &valid, if t == "GeoColor / true colour loop" { "Latest still image • Downloaded every 10 minutes" } else { "Latest image • Downloaded every 10 minutes" }, "");
    f.media = name;
    f.credit = credit.to_string();
    input(s, credit, valid, vec![f])
}
