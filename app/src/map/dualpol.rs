//! Dual-polarization single-site products (CWXB-226): correlation coefficient (CC, the tornado
//! debris signature) and differential reflectivity (ZDR). IEM's tile service has no dual-pol
//! layers, so these come straight from the NWS Level III feed (tgftp.nws.noaa.gov, products 161
//! N0C and 159 N0X), are decoded here (bzip2 + digital radial packet 16) and shaded over the map
//! like the model fields.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

use crate::map::scene::SiteProduct;

/// Gate spacing of the Level III dual-pol products.
const GATE_KM: f64 = 0.25;
/// How often a site's dual-pol scan is fetched again (the radar sends one every 2-6 minutes).
const REFRESH: Duration = Duration::from_secs(120);
/// After a failed fetch, wait this long before trying again.
const RETRY: Duration = Duration::from_secs(60);

/// One decoded lowest-tilt scan.
#[derive(Debug, Clone)]
pub struct RadialScan {
    pub site_lat: f64,
    pub site_lon: f64,
    /// Volume scan time, Unix seconds.
    pub time: i64,
    /// Distance to the first gate and gate spacing, km.
    pub first_km: f64,
    pub gate_km: f64,
    /// Radials sorted by start azimuth: (start degrees, width degrees, levels).
    pub radials: Vec<(f32, f32, Vec<u8>)>,
    /// Physical value = (level - offset) / scale, for levels 2..=255 (0 = no data, 1 = folded).
    pub scale: f32,
    pub offset: f32,
}

impl RadialScan {
    /// The physical value (CC ratio or ZDR dB) at a point, if the scan covers it.
    pub fn value(&self, lat: f64, lon: f64) -> Option<f32> {
        let (range_km, az) = range_bearing(self.site_lat, self.site_lon, lat, lon);
        if range_km < self.first_km {
            return None;
        }
        let gate = ((range_km - self.first_km) / self.gate_km) as usize;
        let radial = self.radial_at(az as f32)?;
        let level = *radial.2.get(gate)?;
        if level < 2 {
            return None;
        }
        Some((level as f32 - self.offset) / self.scale)
    }

    fn radial_at(&self, az: f32) -> Option<&(f32, f32, Vec<u8>)> {
        if self.radials.is_empty() {
            return None;
        }
        // Radials are sorted by start; the one that starts at or before `az` holds it.
        let i = self.radials.partition_point(|r| r.0 <= az);
        let candidate = if i == 0 { self.radials.last() } else { self.radials.get(i - 1) }?;
        let into = (az - candidate.0).rem_euclid(360.0);
        (into <= candidate.1 + 0.05).then_some(candidate)
    }
}

/// Ground distance (km) and bearing (degrees from north) from the radar to a point.
fn range_bearing(lat0: f64, lon0: f64, lat: f64, lon: f64) -> (f64, f64) {
    const R: f64 = 6371.0;
    let (p0, p1) = (lat0.to_radians(), lat.to_radians());
    let dl = (lon - lon0).to_radians();
    let a = ((p1 - p0) / 2.0).sin().powi(2) + p0.cos() * p1.cos() * (dl / 2.0).sin().powi(2);
    let dist = 2.0 * R * a.sqrt().asin();
    let y = dl.sin() * p1.cos();
    let x = p0.cos() * p1.sin() - p0.sin() * p1.cos() * dl.cos();
    (dist, y.atan2(x).to_degrees().rem_euclid(360.0))
}

fn be16(b: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_be_bytes(b.get(at..at + 2).context("short product")?.try_into()?))
}
fn bei16(b: &[u8], at: usize) -> Result<i16> {
    Ok(be16(b, at)? as i16)
}
fn be32(b: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_be_bytes(b.get(at..at + 4).context("short product")?.try_into()?))
}
fn bef32(b: &[u8], at: usize) -> Result<f32> {
    Ok(f32::from_bits(be32(b, at)?))
}

/// Decode a Level III dual-pol product file as served by the NWS (WMO header included).
pub fn decode(file: &[u8]) -> Result<RadialScan> {
    // The WMO header is two text lines ("SDUS83 KLOT 121623" and "N0CLOT"), each ending CR CR LF.
    let mut start = 0;
    for _ in 0..2 {
        let nl = file[start..].iter().position(|&c| c == b'\n').context("no WMO header")?;
        start += nl + 1;
    }
    let msg = &file[start..];
    // Message header (18 bytes), then the product description block (from the -1 divider).
    let pd = 18;
    if bei16(msg, pd)? != -1 {
        bail!("not a Level III product");
    }
    let half = |h: usize| pd + (h - 10) * 2; // ICD halfword number -> byte offset
    let site_lat = be32(msg, half(11))? as i32 as f64 / 1000.0;
    let site_lon = be32(msg, half(13))? as i32 as f64 / 1000.0;
    let code = be16(msg, half(16))?;
    if !matches!(code, 94 | 99 | 135 | 159 | 161) {
        bail!("product {code} is not reflectivity (94), velocity (99), echo tops (135), ZDR (159) or CC (161)");
    }
    let vol_date = be16(msg, half(21))? as i64; // days since 1970-01-01, day 1 = Jan 1
    let vol_secs = be32(msg, half(22))? as i64;
    let time = (vol_date - 1) * 86_400 + vol_secs;
    // Dual-pol products carry a float scale / offset; digital reflectivity and velocity carry a
    // minimum value and increment (tenths), so value = min + (level - 2) * increment.
    let (scale, offset) = if code == 94 || code == 99 {
        let min = bei16(msg, half(31))? as f32 / 10.0;
        let inc = bei16(msg, half(32))? as f32 / 10.0;
        if inc.abs() < 1e-6 {
            bail!("bad increment");
        }
        (1.0 / inc, 2.0 - min / inc)
    } else if code == 135 {
        // Enhanced Echo Tops: a data mask, a whole-number scale and an offset. Bit 0x80 of each
        // level is the "topped" flag, so read these scans with map/echo_tops.rs, not value().
        (be16(msg, half(32))? as f32, be16(msg, half(33))? as f32)
    } else {
        (bef32(msg, half(31))?, bef32(msg, half(33))?)
    };
    if !(scale.is_finite() && scale.abs() > 1e-6 && offset.is_finite()) {
        bail!("bad scale/offset");
    }
    let compressed = be16(msg, half(51))? == 1;
    let symbology_at = be32(msg, half(55))? as usize * 2;
    let rest = msg.get(symbology_at..).context("no symbology block")?;
    let body = if compressed {
        let mut out = Vec::new();
        bzip2::read::BzDecoder::new(rest).read_to_end(&mut out).context("bzip2")?;
        out
    } else {
        rest.to_vec()
    };
    // Echo tops come in 1 km gates, the other products in 0.25 km gates.
    let gate_km = if code == 135 { 1.0 } else { GATE_KM };
    let (first_km, radials) = parse_symbology(&body, gate_km)?;
    Ok(RadialScan { site_lat, site_lon, time, first_km, gate_km, radials, scale, offset })
}

/// Symbology block -> first layer's digital radial data array (packet 16).
fn parse_symbology(b: &[u8], gate_km: f64) -> Result<(f64, Vec<(f32, f32, Vec<u8>)>)> {
    if bei16(b, 0)? != -1 || be16(b, 2)? != 1 {
        bail!("no symbology block");
    }
    // Block header (10 bytes), layer divider + length (6 bytes), then the packet.
    let p = 16;
    if be16(b, p)? != 16 {
        bail!("packet {} is not a digital radial array", be16(b, p)?);
    }
    let first_bin = be16(b, p + 2)? as f64;
    let bins = be16(b, p + 4)? as usize;
    let count = be16(b, p + 12)? as usize;
    // The packet's "range scale factor" (999 in real N0C/N0X files) is a display scale, not the
    // gate size: the dual-pol products are 0.25 km gates out to 300 km (1200 bins).
    let mut at = p + 14;
    let mut radials = Vec::with_capacity(count);
    for _ in 0..count {
        let len = be16(b, at)? as usize;
        let start = be16(b, at + 2)? as f32 / 10.0;
        let width = be16(b, at + 4)? as f32 / 10.0;
        let levels = b.get(at + 6..at + 6 + len).context("short radial")?;
        radials.push((start.rem_euclid(360.0), width, levels[..len.min(bins)].to_vec()));
        at += 6 + len + (len & 1);
    }
    radials.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok((first_bin * gate_km, radials))
}

/// NWS directory for a Level III product at tilt 0-3 (CWXB-180): CC (161), ZDR (159), digital
/// reflectivity (94) and velocity (99).
pub fn nws_dir(product: SiteProduct, tilt: u8) -> Option<String> {
    let t = tilt.min(3);
    Some(match product {
        SiteProduct::Correlation => format!("DS.161c{t}"),
        SiteProduct::DiffReflectivity => format!("DS.159x{t}"),
        SiteProduct::SuperRes | SiteProduct::Reflectivity => format!("DS.p94r{t}"),
        SiteProduct::Velocity => format!("DS.p99v{t}"),
        _ => return None,
    })
}

/// The elevation picker's labels (NWS Level III tilt numbers; the angles depend on the radar's
/// scan strategy, typically 0.5°, 0.9-1.5°, 1.3-2.4° and 1.8-3.4°).
pub const TILTS: [&str; 4] = ["Lowest tilt (0.5°)", "2nd tilt", "3rd tilt", "4th tilt"];

/// NWS reflectivity colours by 5 dBZ, from 5 dBZ.
pub fn dbz_color(dbz: f32) -> Option<[u8; 3]> {
    const STOPS: [(f32, [u8; 3]); 14] = [
        (5.0, [4, 233, 231]), (10.0, [1, 159, 244]), (15.0, [3, 0, 244]), (20.0, [2, 253, 2]), (25.0, [1, 197, 1]),
        (30.0, [0, 142, 0]), (35.0, [253, 248, 2]), (40.0, [229, 188, 0]), (45.0, [253, 149, 0]), (50.0, [253, 0, 0]),
        (55.0, [212, 0, 0]), (60.0, [188, 0, 0]), (65.0, [248, 0, 253]), (70.0, [152, 84, 198]),
    ];
    STOPS.iter().rev().find(|(v, _)| dbz >= *v).map(|(_, c)| *c)
}

/// Velocity colours (m/s; negative = toward the radar, green; positive = away, red).
pub fn velocity_color(ms: f32) -> Option<[u8; 3]> {
    let kt = ms * 1.943_844;
    if !kt.is_finite() {
        return None;
    }
    let k = (kt.abs() / 64.0).clamp(0.0, 1.0);
    if kt.abs() < 3.0 {
        return Some([120, 120, 120]);
    }
    Some(if kt < 0.0 {
        [(10.0 + 20.0 * (1.0 - k)) as u8, (110.0 + 145.0 * k) as u8, (40.0 * (1.0 - k)) as u8]
    } else {
        [(130.0 + 125.0 * k) as u8, (30.0 * (1.0 - k)) as u8, (30.0 * (1.0 - k)) as u8]
    })
}

#[derive(Default)]
struct Slot {
    scan: Option<Arc<RadialScan>>,
    fetched: Option<Instant>,
    in_flight: bool,
}

fn cache() -> &'static Mutex<HashMap<(String, SiteProduct), Slot>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, SiteProduct), Slot>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The latest scan for a site ("VWX") and dual-pol product, starting a background fetch when
/// it is missing or old. Never blocks: the map draws what it has and the next frame picks up
/// the new scan.
pub fn latest(site: &str, product: SiteProduct, tilt: u8) -> Option<Arc<RadialScan>> {
    let dir = nws_dir(product, tilt)?;
    let key = (format!("{}#{}", site.to_uppercase(), tilt.min(3)), product);
    let site_id = site.to_lowercase();
    let mut map = cache().lock().ok()?;
    let slot = map.entry(key.clone()).or_default();
    let wait = if slot.scan.is_some() { REFRESH } else { RETRY };
    let due = slot.fetched.is_none_or(|t| t.elapsed() >= wait);
    if due && !slot.in_flight {
        slot.in_flight = true;
        let url = format!("https://tgftp.nws.noaa.gov/SL.us008001/DF.of/DC.radar/{dir}/SI.k{site_id}/sn.last");
        crate::net::runtime().spawn(async move {
            let result = crate::net::get_bytes(&url).await.and_then(|bytes| decode(&bytes));
            if let Err(e) = &result {
                log::warn!("dual-pol {} {:?}: {e:#}", key.0, key.1);
            }
            if let Ok(mut map) = cache().lock() {
                let slot = map.entry(key).or_default();
                slot.in_flight = false;
                slot.fetched = Some(Instant::now());
                if let Ok(scan) = result {
                    slot.scan = Some(Arc::new(scan));
                }
            }
        });
    }
    slot.scan.clone()
}

/// Colour for a CC ratio: low CC (debris, hail, melting snow) stands out against the uniform
/// rain/snow near 1.0.
pub fn cc_color(cc: f32) -> Option<[u8; 3]> {
    (cc >= 0.20).then(|| sample(CC_STOPS, cc))
}

/// Colour for ZDR in dB.
pub fn zdr_color(db: f32) -> Option<[u8; 3]> {
    (db >= -4.0).then(|| sample(ZDR_STOPS, db))
}

pub const CC_STOPS: &[(f32, [u8; 3])] = &[
    (0.20, [24, 24, 100]),
    (0.45, [60, 60, 200]),
    (0.65, [90, 170, 240]),
    (0.75, [60, 200, 90]),
    (0.85, [200, 220, 40]),
    (0.90, [240, 170, 30]),
    (0.95, [230, 70, 30]),
    (0.97, [200, 20, 40]),
    (1.00, [150, 20, 100]),
    (1.05, [240, 200, 240]),
];

pub const ZDR_STOPS: &[(f32, [u8; 3])] = &[
    (-4.0, [40, 40, 40]),
    (-1.0, [120, 120, 120]),
    (0.0, [200, 200, 200]),
    (0.5, [40, 40, 180]),
    (1.0, [60, 160, 230]),
    (1.5, [60, 200, 90]),
    (2.0, [160, 220, 40]),
    (3.0, [240, 220, 40]),
    (4.0, [240, 140, 30]),
    (5.0, [220, 40, 30]),
    (6.0, [200, 40, 150]),
    (8.0, [255, 200, 255]),
];

fn sample(stops: &[(f32, [u8; 3])], v: f32) -> [u8; 3] {
    if v <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        if v <= w[1].0 {
            let t = ((v - w[0].0) / (w[1].0 - w[0].0)).clamp(0.0, 1.0);
            let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
            return [mix(w[0].1[0], w[1].1[0]), mix(w[0].1[1], w[1].1[1]), mix(w[0].1[2], w[1].1[2])];
        }
    }
    stops[stops.len() - 1].1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A tiny CC product in the NWS layout: 4 radials of 10 gates, bzip2-compressed.
    fn synthetic() -> Vec<u8> {
        let mut sym = Vec::new();
        let push16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_be_bytes());
        push16(&mut sym, 0xFFFF);
        push16(&mut sym, 1);
        sym.extend_from_slice(&0u32.to_be_bytes()); // block length (unused here)
        push16(&mut sym, 1); // layers
        push16(&mut sym, 0xFFFF);
        sym.extend_from_slice(&0u32.to_be_bytes()); // layer length
        push16(&mut sym, 16);
        push16(&mut sym, 0); // first bin
        push16(&mut sym, 10); // bins
        push16(&mut sym, 0);
        push16(&mut sym, 0);
        push16(&mut sym, 1000); // 1 km per bin
        push16(&mut sym, 4); // radials
        for (i, az) in [0u16, 900, 1800, 2700].iter().enumerate() {
            push16(&mut sym, 10);
            push16(&mut sym, *az);
            push16(&mut sym, 900);
            // Gate levels: radial 1 (east) is debris-like (low CC), the rest near 1.0.
            let level: u8 = if i == 1 { 150 } else { 240 };
            sym.extend(std::iter::repeat_n(level, 10));
        }
        let mut z = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
        z.write_all(&sym).unwrap();
        let compressed = z.finish().unwrap();

        let mut msg = vec![0u8; 18];
        let mut pd = vec![0u8; 102];
        let put16 = |pd: &mut Vec<u8>, h: usize, x: u16| pd[(h - 10) * 2..(h - 10) * 2 + 2].copy_from_slice(&x.to_be_bytes());
        let put32 = |pd: &mut Vec<u8>, h: usize, x: u32| pd[(h - 10) * 2..(h - 10) * 2 + 4].copy_from_slice(&x.to_be_bytes());
        put16(&mut pd, 10, 0xFFFF);
        put32(&mut pd, 11, 38_260);
        put32(&mut pd, 13, (-87_725i32) as u32);
        put16(&mut pd, 16, 161);
        put16(&mut pd, 20, 7); // volume scan number
        put16(&mut pd, 21, 20_434);
        put32(&mut pd, 22, 3600);
        put32(&mut pd, 31, 300.0f32.to_bits());
        put32(&mut pd, 33, (-60.5f32).to_bits());
        put16(&mut pd, 51, 1);
        put32(&mut pd, 55, 60); // halfwords from the message header start
        msg.extend(pd);
        msg.extend(compressed);
        let mut file = b"SDUS83 KVWX 121623\r\r\nN0CVWX\r\r\n".to_vec();
        file.extend(msg);
        file
    }

    #[test]
    fn decodes_cc_product_and_samples_by_bearing() {
        let scan = decode(&synthetic()).expect("decode");
        assert!((scan.site_lat - 38.26).abs() < 1e-6 && (scan.site_lon + 87.725).abs() < 1e-6);
        assert_eq!(scan.radials.len(), 4);
        assert_eq!(scan.time, 20_433 * 86_400 + 3600);
        // 1.4 km southeast of the radar (bearing 135, inside the 90-180 radial; gates are 0.25 km): low CC.
        let east = scan.value(38.26 - 1.0 / 111.2, -87.725 + 1.0 / (111.32 * 38.26f64.to_radians().cos())).expect("southeast");
        assert!((east - (150.0 + 60.5) / 300.0).abs() < 1e-4, "east {east}");
        // 1.5 km north: near 1.0.
        let north = scan.value(38.26 + 1.5 / 111.2, -87.725).expect("north");
        assert!((north - (240.0 + 60.5) / 300.0).abs() < 1e-4, "north {north}");
        // Beyond the last gate: nothing.
        assert!(scan.value(38.26 + 5.0 / 111.2, -87.725).is_none());
        assert!(cc_color(0.5).is_some() && cc_color(0.1).is_none());
    }

    /// Live check against the NWS feed (network): `cargo test -- --ignored dualpol_live`.
    #[test]
    #[ignore]
    fn dualpol_live() {
        for dir in ["DS.161c0", "DS.159x0"] {
            let url = format!("https://tgftp.nws.noaa.gov/SL.us008001/DF.of/DC.radar/{dir}/SI.klot/sn.last");
            let bytes = crate::net::runtime().block_on(crate::net::get_bytes(&url)).expect("fetch");
            let scan = decode(&bytes).expect("decode");
            assert!((scan.site_lat - 41.604).abs() < 0.01, "lat {}", scan.site_lat);
            assert!(scan.radials.len() >= 360, "radials {}", scan.radials.len());
            let age = chrono::Utc::now().timestamp() - scan.time;
            assert!((-120..3 * 3600).contains(&age), "scan is {age} s old");
            let max_km = scan.first_km + scan.gate_km * scan.radials[0].2.len() as f64;
            assert!((100.0..=500.0).contains(&max_km), "range {max_km} km (gate {} km)", scan.gate_km);
            eprintln!("{dir}: {} radials, gate {} km, range {max_km:.0} km, scale {} offset {}", scan.radials.len(), scan.gate_km, scan.scale, scan.offset);
        }
    }

    /// Render a live CC and ZDR scan to PNGs for a visual check:
    /// `DUALPOL_SITE=lot DUALPOL_OUT=<dir> cargo test -- --ignored dualpol_render`.
    #[test]
    fn tilt_directories() {
        assert_eq!(nws_dir(SiteProduct::Correlation, 2).as_deref(), Some("DS.161c2"));
        assert_eq!(nws_dir(SiteProduct::Reflectivity, 1).as_deref(), Some("DS.p94r1"));
        assert_eq!(nws_dir(SiteProduct::Velocity, 9).as_deref(), Some("DS.p99v3"));
        assert_eq!(nws_dir(SiteProduct::EchoTops, 1), None);
        assert!(SiteProduct::Velocity.level3_at(1) && !SiteProduct::Velocity.level3_at(0));
        assert_eq!(dbz_color(3.0), None);
        assert_eq!(dbz_color(52.0), Some([253, 0, 0]));
        assert!(velocity_color(-20.0).unwrap()[1] > 150 && velocity_color(20.0).unwrap()[0] > 150);
    }

    #[test]
    #[ignore]
    fn dualpol_render() {
        let site = std::env::var("DUALPOL_SITE").unwrap_or_else(|_| "lot".into());
        let out = std::env::var("DUALPOL_OUT").unwrap_or_else(|_| std::env::temp_dir().display().to_string());
        let tilt: u8 = std::env::var("DUALPOL_TILT").ok().and_then(|t| t.parse().ok()).unwrap_or(0);
        for product in [SiteProduct::Correlation, SiteProduct::DiffReflectivity, SiteProduct::Reflectivity, SiteProduct::Velocity] {
            if tilt == 0 && !product.is_dual_pol() {
                continue;
            }
            let dir = nws_dir(product, tilt).unwrap();
            let url = format!("https://tgftp.nws.noaa.gov/SL.us008001/DF.of/DC.radar/{dir}/SI.k{site}/sn.last");
            let bytes = crate::net::runtime().block_on(crate::net::get_bytes(&url)).expect("fetch");
            let scan = decode(&bytes).expect("decode");
            let filled: usize = scan.radials.iter().map(|r| r.2.iter().filter(|&&l| l >= 2).count()).sum();
            let view = crate::config::GeoView { lat: scan.site_lat, lon: scan.site_lon, zoom: 6.5 };
            let vp = crate::map::geo::Viewport::new(view, 960, 540);
            let mut pm = tiny_skia::Pixmap::new(960, 540).unwrap();
            pm.fill(tiny_skia::Color::from_rgba8(11, 15, 24, 255));
            crate::map::layers::render_dualpol(&mut pm, &vp, &scan, product, 0.9);
            let path = format!("{out}/level3-{site}-tilt{tilt}-{}.png", product.short());
            pm.save_png(&path).unwrap();
            eprintln!("{path}: {filled} gates with data");
        }
    }
}
