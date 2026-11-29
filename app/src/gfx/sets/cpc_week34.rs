// CPC Week 3-4 temperature and precipitation outlooks (included into cpc.rs). CPC publishes
// them only as zipped shapefiles (ftp.cpc.ncep.noaa.gov/GIS/us_tempprcpfcst/wk34*_latest.zip),
// not on the NOAA map services the other outlooks use, so this reads the .shp polygons and the
// .dbf columns (Fcst_Date, Start_Date, End_Date, Prob, Cat) itself. Lon/lat (NAD83) throughout.

/// `Spec::first` for Week 3-4 (it starts about 15 days after issue).
const WEEK34: i64 = 15;

fn week34_url(precip: bool) -> &'static str {
    if precip {
        "https://ftp.cpc.ncep.noaa.gov/GIS/us_tempprcpfcst/wk34prcp_latest.zip"
    } else {
        "https://ftp.cpc.ncep.noaa.gov/GIS/us_tempprcpfcst/wk34temp_latest.zip"
    }
}

/// The records of a .dbf file as strings, by field name.
fn read_dbf(d: &[u8]) -> Option<Vec<BTreeMap<String, String>>> {
    if d.len() < 33 {
        return None;
    }
    let n = u32::from_le_bytes(d.get(4..8)?.try_into().ok()?) as usize;
    let header = u16::from_le_bytes(d.get(8..10)?.try_into().ok()?) as usize;
    let rec = u16::from_le_bytes(d.get(10..12)?.try_into().ok()?) as usize;
    if n > 10_000 || rec == 0 {
        return None;
    }
    let mut fields = Vec::new();
    let mut i = 32;
    while *d.get(i)? != 0x0d {
        let name = String::from_utf8_lossy(d.get(i..i + 11)?.split(|b| *b == 0).next()?).trim().to_string();
        fields.push((name, *d.get(i + 16)? as usize));
        i += 32;
        if fields.len() > 64 {
            return None;
        }
    }
    let mut out = Vec::with_capacity(n);
    for r in 0..n {
        let mut o = header + r * rec + 1;
        let mut row = BTreeMap::new();
        for (name, len) in &fields {
            row.insert(name.clone(), String::from_utf8_lossy(d.get(o..o + len)?).trim().to_string());
            o += len;
        }
        out.push(row);
    }
    Some(out)
}

/// Polygon records (shape type 5) of a .shp file, as closed rings; None for a null record.
fn read_shp(s: &[u8]) -> Option<Vec<Option<Vec<Vec<(f64, f64)>>>>> {
    let le_i32 = |o: usize| -> Option<i32> { Some(i32::from_le_bytes(s.get(o..o + 4)?.try_into().ok()?)) };
    let be_i32 = |o: usize| -> Option<i32> { Some(i32::from_be_bytes(s.get(o..o + 4)?.try_into().ok()?)) };
    let f64_at = |o: usize| -> Option<f64> { Some(f64::from_le_bytes(s.get(o..o + 8)?.try_into().ok()?)) };
    if be_i32(0)? != 9994 || le_i32(32)? != 5 {
        return None;
    }
    let mut out = Vec::new();
    let mut o = 100;
    let mut vertices = 0usize;
    while o + 8 <= s.len() {
        let len = be_i32(o + 4)? as usize * 2;
        let c = o + 8;
        o = c + len;
        if o > s.len() || out.len() > 10_000 {
            return None;
        }
        match le_i32(c)? {
            0 => {
                out.push(None);
                continue;
            }
            5 => {}
            _ => return None,
        }
        let parts = le_i32(c + 36)? as usize;
        let points = le_i32(c + 40)? as usize;
        vertices += points;
        if parts == 0 || parts > 100_000 || points > 2_000_000 || vertices > 3_000_000 {
            return None;
        }
        let starts: Vec<usize> = (0..parts).map(|p| le_i32(c + 44 + p * 4).map(|v| v as usize)).collect::<Option<_>>()?;
        let pts = c + 44 + parts * 4;
        let mut rings = Vec::with_capacity(parts);
        for (k, &a) in starts.iter().enumerate() {
            let b = starts.get(k + 1).copied().unwrap_or(points);
            if a >= b || b > points {
                return None;
            }
            let mut ring = Vec::with_capacity(b - a);
            for q in a..b {
                let (x, y) = (f64_at(pts + q * 16)?, f64_at(pts + q * 16 + 8)?);
                if !x.is_finite() || !y.is_finite() || !(-180.0..=180.0).contains(&x) || !(-90.0..=90.0).contains(&y) {
                    return None;
                }
                ring.push((x, y));
            }
            if ring.len() >= 4 {
                if ring.first() != ring.last() {
                    let first = ring[0];
                    ring.push(first);
                }
                rings.push(ring);
            }
        }
        out.push(Some(rings));
    }
    Some(out)
}

/// One Week 3-4 outlook from its zipped shapefile, checked the way the map-service outlooks are:
/// one issue date, a two-week period starting about two weeks after issue, CPC's categories.
fn parse_week34(zip_bytes: &[u8], now: i64) -> Option<Product> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes)).ok()?;
    let mut read = |ext: &str| -> Option<Vec<u8>> {
        for i in 0..z.len() {
            let mut f = z.by_index(i).ok()?;
            if !f.name().map(|n| n.to_ascii_lowercase().ends_with(ext)).unwrap_or(false) {
                continue;
            }
            if f.size() > 64 * 1024 * 1024 {
                return None;
            }
            let mut buf = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut buf).ok()?;
            return Some(buf);
        }
        None
    };
    let shp = read(".shp")?;
    let dbf = read(".dbf")?;
    let shapes = read_shp(&shp)?;
    let rows = read_dbf(&dbf)?;
    if shapes.len() != rows.len() || rows.is_empty() {
        return None;
    }
    let ymd = |s: &str| NaiveDate::parse_from_str(s, "%Y%m%d").ok();
    let today = chrono::DateTime::from_timestamp(now, 0)?.date_naive();
    let mut dates = None;
    let mut areas = Vec::new();
    for (shape, row) in shapes.into_iter().zip(rows) {
        let d = (ymd(row.get("Fcst_Date")?)?, ymd(row.get("Start_Date")?)?, ymd(row.get("End_Date")?)?);
        if dates.is_some_and(|old| old != d) {
            return None;
        }
        dates = Some(d);
        let Some(rings) = shape.filter(|r| !r.is_empty()) else { continue };
        let prob = row.get("Prob")?.parse::<f64>().ok()?;
        let cat = serde_json::json!({ "prob": prob.round(), "cat": row.get("Cat")?.as_str() });
        // Week 3-4 uses the 33-90 % steps of the long-range outlooks.
        let category = category(&cat, true)?;
        areas.push(Area { category, rings });
    }
    let (issued, start, end) = dates?;
    let lead = (start - issued).num_days();
    if !(0..=9).contains(&(today - issued).num_days()) || !(12..=18).contains(&lead) || (end - start).num_days() != 13 || areas.is_empty() {
        return None;
    }
    Some(Product { issued, start, end, areas, values: BTreeMap::new() })
}

#[cfg(test)]
mod week34_tests {
    use super::*;

    fn shp_with_square() -> Vec<u8> {
        // One polygon record: a square around (-87, 38).
        let pts: [(f64, f64); 5] = [(-88.0, 37.0), (-88.0, 39.0), (-86.0, 39.0), (-86.0, 37.0), (-88.0, 37.0)];
        let mut content = Vec::new();
        content.extend(5i32.to_le_bytes());
        for v in [-88.0f64, 37.0, -86.0, 39.0] {
            content.extend(v.to_le_bytes());
        }
        content.extend(1i32.to_le_bytes());
        content.extend((pts.len() as i32).to_le_bytes());
        content.extend(0i32.to_le_bytes());
        for (x, y) in pts {
            content.extend(x.to_le_bytes());
            content.extend(y.to_le_bytes());
        }
        let mut s = vec![0u8; 100];
        s[0..4].copy_from_slice(&9994i32.to_be_bytes());
        s[32..36].copy_from_slice(&5i32.to_le_bytes());
        s.extend(1i32.to_be_bytes());
        s.extend(((content.len() / 2) as i32).to_be_bytes());
        s.extend(content);
        s
    }

    fn dbf_row(issued: &str, start: &str, end: &str, prob: &str, cat: &str) -> Vec<u8> {
        let fields: [(&str, u8, u8); 5] = [("Fcst_Date", b'D', 8), ("Start_Date", b'D', 8), ("End_Date", b'D', 8), ("Prob", b'F', 13), ("Cat", b'C', 10)];
        let rec: u16 = 1 + fields.iter().map(|f| f.2 as u16).sum::<u16>();
        let header: u16 = 32 + 32 * fields.len() as u16 + 1;
        let mut d = vec![0u8; 32];
        d[4..8].copy_from_slice(&1u32.to_le_bytes());
        d[8..10].copy_from_slice(&header.to_le_bytes());
        d[10..12].copy_from_slice(&rec.to_le_bytes());
        for (name, t, len) in fields {
            let mut f = [0u8; 32];
            f[..name.len()].copy_from_slice(name.as_bytes());
            f[11] = t;
            f[16] = len;
            d.extend(f);
        }
        d.push(0x0d);
        d.push(b' ');
        for (v, (_, _, len)) in [issued, start, end, prob, cat].iter().zip(fields) {
            let mut cell = v.as_bytes().to_vec();
            cell.resize(len as usize, b' ');
            d.extend(cell);
        }
        d
    }

    fn zipped(shp: &[u8], dbf: &[u8]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut w = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("wk34temp_latest.shp", opts).unwrap();
        std::io::Write::write_all(&mut w, shp).unwrap();
        w.start_file("wk34temp_latest.dbf", opts).unwrap();
        std::io::Write::write_all(&mut w, dbf).unwrap();
        w.finish().unwrap();
        out.into_inner()
    }

    #[test]
    fn week34_shapefile_reads_and_rejects_bad_periods() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 11, 22).unwrap().and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp();
        let good = zipped(&shp_with_square(), &dbf_row("20261120", "20261205", "20261218", "4.00000e+01", "Above"));
        let p = parse_week34(&good, now).expect("week 3-4 product");
        assert_eq!((p.start.to_string(), p.end.to_string()), ("2026-12-05".into(), "2026-12-18".into()));
        assert_eq!(at(&p, -87.0, 38.0).map(|c| (c.kind, c.probability)), Some((2, 40)));
        // A one-week period is not Week 3-4.
        let bad = zipped(&shp_with_square(), &dbf_row("20261120", "20261205", "20261211", "4.00000e+01", "Above"));
        assert!(parse_week34(&bad, now).is_none());
        // Too old.
        let later = now + 20 * 86_400;
        assert!(parse_week34(&good, later).is_none());
    }

    #[test]
    #[ignore = "downloads CPC Week 3-4 shapefiles"]
    fn week34_live_files_parse() {
        for precip in [false, true] {
            let bytes = crate::net::runtime().block_on(super::super::report_feed::get_bytes(week34_url(precip), std::time::Duration::from_secs(60))).expect("CPC answered");
            let p = parse_week34(&bytes, chrono::Utc::now().timestamp()).expect("parsed");
            eprintln!("precip {precip}: issued {} {}..{} areas {}", p.issued, p.start, p.end, p.areas.len());
        }
    }
}
