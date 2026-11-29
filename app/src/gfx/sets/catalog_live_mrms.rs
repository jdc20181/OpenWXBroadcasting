// MRMS radar-estimated rainfall for the catalog's "Radar-estimated rain" graphics (included into
// catalog_completion.rs). NOAA MRMS multi-sensor totals as published by the Iowa Environmental
// Mesonet: 8-bit palette PNGs on a 0.01° grid (west -130, north 55) with a documented index scale.
// Only a box around home is kept in memory.

const MRMS_PERIODS: [(&str, u32); 4] = [("Past 24 hours", 24), ("Past 48 hours", 48), ("Past 72 hours", 72), ("Past 7 days", 168)];

struct MrmsCrop {
    west: f64,
    north: f64,
    w: usize,
    h: usize,
    /// IEM index per pixel (0 none, 255 missing).
    data: Vec<u8>,
    end: String,
    fetched: i64,
}

fn mrms_store() -> &'static std::sync::RwLock<std::collections::HashMap<u32, std::sync::Arc<MrmsCrop>>> {
    static S: std::sync::OnceLock<std::sync::RwLock<std::collections::HashMap<u32, std::sync::Arc<MrmsCrop>>>> = std::sync::OnceLock::new();
    S.get_or_init(|| std::sync::RwLock::new(std::collections::HashMap::new()))
}

/// IEM index -> millimetres (iem rasters page: 0.25 mm to 25 mm, 1.25 mm to 125 mm, then 5 mm).
fn mrms_mm(i: u8) -> Option<f32> {
    match i {
        0 => Some(0.),
        1..=100 => Some(i as f32 * 0.25),
        101..=180 => Some(25. + (i - 100) as f32 * 1.25),
        181..=254 => Some(125. + (i - 180) as f32 * 5.),
        _ => None,
    }
}

fn decode_mrms(bytes: &[u8], home: crate::config::GeoView) -> Option<(usize, usize, f64, f64, Vec<u8>)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::IDENTITY);
    let mut reader = dec.read_info().ok()?;
    let info = reader.info();
    if info.color_type != png::ColorType::Indexed || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let (w, h) = (info.width as usize, info.height as usize);
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    reader.next_frame(&mut buf).ok()?;
    // Crop home ±7° longitude, ±4.5° latitude.
    let (west, north, res) = (-130.0f64, 55.0f64, 0.01f64);
    let x0 = (((home.lon - 7.) - west) / res).floor().clamp(0., w as f64) as usize;
    let x1 = (((home.lon + 7.) - west) / res).ceil().clamp(0., w as f64) as usize;
    let y0 = ((north - (home.lat + 4.5)) / res).floor().clamp(0., h as f64) as usize;
    let y1 = ((north - (home.lat - 4.5)) / res).ceil().clamp(0., h as f64) as usize;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut out = Vec::with_capacity((x1 - x0) * (y1 - y0));
    for y in y0..y1 {
        out.extend_from_slice(&buf[y * w + x0..y * w + x1]);
    }
    Some((x1 - x0, y1 - y0, west + x0 as f64 * res, north - y0 as f64 * res, out))
}

/// Download the MRMS totals (each at most every 20 minutes).
async fn refresh_mrms(home: crate::config::GeoView) {
    let now = chrono::Utc::now().timestamp();
    for (_, hours) in MRMS_PERIODS {
        if mrms_store().read().ok().and_then(|m| m.get(&hours).map(|c| now - c.fetched < 1200)).unwrap_or(false) {
            continue;
        }
        let base = format!("https://mesonet.agron.iastate.edu/data/gis/images/4326/mrms/p{hours}h");
        let Some(bytes) = super::report_feed::get_bytes(&format!("{base}.png"), std::time::Duration::from_secs(60)).await else { continue };
        let end = super::report_feed::get_json(&format!("{base}.json")).await.and_then(|v| v["meta"]["end_valid"].as_str().map(str::to_string)).unwrap_or_default();
        let Some(Some((w, h, west, north, data))) = tokio::task::spawn_blocking(move || decode_mrms(&bytes, home)).await.ok() else { continue };
        if let Ok(mut m) = mrms_store().write() {
            m.insert(hours, std::sync::Arc::new(MrmsCrop { west, north, w, h, data, end, fetched: chrono::Utc::now().timestamp() }));
        }
    }
}

/// Draw the scope's rainfall map (rain-total colours, county lines, key) into the image cache.
fn mrms_image(s: Spec, c: &LiveCtx, hours: u32) -> Option<(String, String)> {
    let crop = mrms_store().read().ok()?.get(&hours)?.clone();
    let scope = default_scope(s, &c.settings);
    // The map covers the whole outline of every county in the scope.
    let all = crate::map::boundaries::counties_named()?;
    let chosen = board::selected(&all, &scope);
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for county in &chosen {
        for &(x, y) in county.rings.iter().flatten() {
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    if b[0] >= b[2] || b[1] >= b[3] {
        return None;
    }
    let (pw, ph) = (1400u32, 860u32);
    // Fit the box into the image keeping the map's aspect (degrees of longitude shrink by cos(lat)).
    let k = ((b[3] + b[1]) * 0.5).to_radians().cos();
    let (bw, bh) = ((b[2] - b[0]) * k, b[3] - b[1]);
    let map_h = ph as f64 - 90.;
    let scale = (pw as f64 / bw).min(map_h / bh);
    let (ox, oy) = ((pw as f64 - bw * scale) * 0.5, (map_h - bh * scale) * 0.5);
    let to_px = |lon: f64, lat: f64| (ox + (lon - b[0]) * k * scale, oy + (b[3] - lat) * scale);
    let mut pm = Pixmap::new(pw, ph)?;
    pm.fill(Color::from_rgba8(16, 36, 58, 255));
    // Which pixels fall inside the scope's counties.
    let mut inside = tiny_skia::Mask::new(pw, ph)?;
    for county in &chosen {
        let mut pb = tiny_skia::PathBuilder::new();
        for ring in &county.rings {
            for (i, &(lon, lat)) in ring.iter().enumerate() {
                let (x, y) = to_px(lon, lat);
                if i == 0 { pb.move_to(x as f32, y as f32) } else { pb.line_to(x as f32, y as f32) }
            }
            pb.close();
        }
        if let Some(path) = pb.finish() {
            inside.fill_path(&path, tiny_skia::FillRule::EvenOdd, false, Transform::identity());
        }
    }
    let stops = crate::grid::RAIN_TOTAL_STOPS;
    {
        let data = pm.data_mut();
        for py in 0..map_h as u32 {
            for px in 0..pw {
                let lon = b[0] + (px as f64 - ox) / scale / k;
                let lat = b[3] - (py as f64 - oy) / scale;
                if lon < b[0] || lon > b[2] || lat < b[1] || lat > b[3] || inside.data()[(py * pw + px) as usize] == 0 {
                    continue;
                }
                let gx = ((lon - crop.west) / 0.01).floor();
                let gy = ((crop.north - lat) / 0.01).floor();
                if gx < 0. || gy < 0. || gx as usize >= crop.w || gy as usize >= crop.h {
                    continue;
                }
                let Some(mm) = mrms_mm(crop.data[gy as usize * crop.w + gx as usize]) else { continue };
                let inches = mm / 25.4;
                let Some(i) = stops.iter().rposition(|(min, _)| inches >= *min) else { continue };
                let col = stops[i].1;
                let n = ((py * pw + px) * 4) as usize;
                data[n..n + 4].copy_from_slice(&[col[0], col[1], col[2], 255]);
            }
        }
    }
    // County outlines.
    {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(220, 230, 240, 150));
        paint.anti_alias = true;
        let stroke = tiny_skia::Stroke { width: 1.0, ..Default::default() };
        for county in &chosen {
            for ring in &county.rings {
                let mut pb = tiny_skia::PathBuilder::new();
                for (i, &(lon, lat)) in ring.iter().enumerate() {
                    let (x, y) = to_px(lon, lat);
                    if i == 0 { pb.move_to(x as f32, y as f32) } else { pb.line_to(x as f32, y as f32) }
                }
                pb.close();
                if let Some(path) = pb.finish() {
                    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
        }
    }
    // Key along the bottom.
    let mut glyphs = GlyphCache::default();
    let n = stops.len() as f32;
    let cell = (pw as f32 - 40.) / n;
    for (i, (min, col)) in stops.iter().enumerate() {
        let x = 20. + i as f32 * cell;
        if let Some(r) = Rect::from_xywh(x, map_h as f32 + 18., cell - 6., 22.) {
            let mut p = Paint::default();
            p.set_color(Color::from_rgba8(col[0], col[1], col[2], 255));
            pm.fill_rect(r, &p, Transform::identity(), None);
        }
        draw_text_box(&mut pm, &mut glyphs, &format!("{min} in+"), (x, map_h as f32 + 44., cell - 6., 30.), &TextStyle { family: "$display".into(), weight: Weight::SemiBold, size: 20., color: Color::WHITE, letter_spacing: 0. }, Align::Left, true, false, true, false, 1.);
    }
    let name = format!("live-mrms-{hours}-{}", s.scope.to_ascii_lowercase().replace(' ', "-"));
    if let Ok(mut m) = live_images().write() {
        m.insert(name.clone(), (std::sync::Arc::new(pm), crop.fetched));
    }
    Some((name, crop.end.clone()))
}

fn mrms_rain(s: Spec, c: &LiveCtx) -> Option<Input> {
    let hours = MRMS_PERIODS.iter().find(|p| p.0 == s.period)?.1;
    let (name, end) = mrms_image(s, c, hours)?;
    let end = chrono::DateTime::parse_from_rfc3339(&end).ok().map(|t| when(t.with_timezone(&chrono::Local))).unwrap_or_else(|| "latest hour".into());
    let valid = cut(format!("{} ending {end}", s.period), 100);
    let mut f = frame("Radar-estimated rain", &valid, "Radar and gauge estimate (MRMS multi-sensor) • Local totals can differ from gauges", "in");
    f.media = name;
    f.credit = "NOAA MRMS multi-sensor rainfall (via Iowa Environmental Mesonet)".into();
    input(s, "NOAA MRMS multi-sensor QPE via IEM", valid, vec![f])
}
