//! Draws the fixed sample pictures for the More themes panel. Run it after changing or adding a
//! built-in theme; it writes assets/themes/*.jpg and the list in theme_pictures.rs:
//!
//! `cargo test make_theme_pictures -- --ignored` (CWX_SHEET = png path also saves one big sheet)
//!
//! The weather is made up and the station is "Your Station Weather": no real place or brand.

use image::{imageops::FilterType, RgbaImage};

use super::{theme, SAMPLES};

const W: u32 = 1280;
const H: u32 = 720;

fn samples() -> [(&'static str, Vec<(String, String)>); 3] {
    let set = |list: &[(&str, &str)]| list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
    let mut week = set(&[("location", "Your Town")]);
    for (i, (day, sky, hi, lo, rain)) in [
        ("Today", "Sunny", 74, 55, 0),
        ("Tue", "Partly Cloudy", 78, 58, 10),
        ("Wed", "Thunderstorms", 71, 60, 80),
        ("Thu", "Showers", 66, 52, 60),
        ("Fri", "Mostly Cloudy", 63, 47, 20),
        ("Sat", "Sunny", 68, 46, 0),
        ("Sun", "Partly Cloudy", 73, 51, 10),
    ]
    .into_iter()
    .enumerate()
    {
        week.extend(set(&[
            (&format!("day{i}.short"), day),
            (&format!("day{i}.condition"), sky),
            (&format!("day{i}.daypart"), "day"),
            (&format!("day{i}.hi"), &format!("{hi}°")),
            (&format!("day{i}.lo"), &format!("{lo}°")),
            (&format!("day{i}.precip"), &format!("{rain}%")),
        ]));
    }
    let now = set(&[
        ("location", "Your Town"), ("temp", "72°"), ("condition", "Partly Cloudy"), ("daypart", "day"), ("feels", "74°"), ("humidity", "58%"), ("dewpoint", "56°"),
        ("wind", "SW 12 mph"), ("gust", "21 mph"), ("pressure", "29.92 in"), ("visibility", "10 mi"), ("obs_station", "Your Town"), ("obs_time", "5:00 PM"),
        ("weekday", "Monday"), ("date", "June 1"),
    ]);
    let tonight = set(&[
        ("location", "Your Town"),
        ("period0.name", "Tonight"), ("period0.short", "Mostly Clear"), ("period0.daypart", "night"), ("period0.temp", "55°"),
        ("period0.text", "Mostly clear and cool, with a light southwest wind."),
        ("period1.name", "Tuesday"), ("period1.short", "Partly Cloudy"), ("period1.daypart", "day"), ("period1.temp", "78°"),
        ("period1.text", "Partly sunny and warmer, with a storm possible late in the day."),
    ]);
    [("seven_day", week), ("current", now), ("tonight_tomorrow", tonight)]
}

#[test]
#[ignore]
fn make_theme_pictures() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = root.join("assets/themes");
    std::fs::create_dir_all(&dir).unwrap();
    let settings = crate::config::Settings { station_name: "Your Station Weather".into(), station_short: "Your Station".into(), home_label: "Your Town".into(), ..Default::default() };
    let data = crate::data::WxSnapshot::default();
    let themes = theme::builtin();
    let mut list = String::from("//! The sample pictures of the More themes panel. Written by `make_theme_pictures`\n//! (theme_pictures_make.rs); don't edit by hand.\n\nconst PICTURES: &[(&str, &[u8])] = &[\n");
    let mut sheet = RgbaImage::new(3 * 420, themes.len() as u32 * 237);
    for (row, t) in themes.iter().enumerate() {
        let _g = theme::scoped(t.clone(), false);
        for (k, (template, values)) in samples().into_iter().enumerate() {
            let mut doc = crate::gfx::templates::build_in(template, &t.frame).unwrap();
            doc.data_overrides.extend(values);
            let pm = crate::program::render_graphic(&doc, &settings, &data, crate::gfx::render::SETTLED, W, H, None);
            let big = RgbaImage::from_raw(W, H, pm.take()).unwrap();
            // Full-size renders for the website (CWX_THEMES_FULL = folder).
            if let Some(full) = std::env::var_os("CWX_THEMES_FULL").map(std::path::PathBuf::from) {
                std::fs::create_dir_all(&full).unwrap();
                let pm = crate::program::render_graphic(&doc, &settings, &data, crate::gfx::render::SETTLED, 1920, 1080, None);
                pm.save_png(full.join(format!("{}-{}.png", t.id, SAMPLES[k]))).unwrap();
            }
            // The first sample is the large picture (330 px wide when expanded).
            let w = if k == 0 { 660 } else { 330 };
            let picture = image::imageops::resize(&big, w, w * 9 / 16, FilterType::Lanczos3);
            let mut bytes = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 88).encode_image(&image::DynamicImage::ImageRgba8(picture).to_rgb8()).unwrap();
            let name = format!("{}-{}", t.id, SAMPLES[k]);
            std::fs::write(dir.join(format!("{name}.jpg")), &bytes).unwrap();
            list.push_str(&format!("    (\"{name}\", include_bytes!(\"../../assets/themes/{name}.jpg\")),\n"));
            let small = image::imageops::resize(&big, 416, 234, FilterType::Triangle);
            image::imageops::overlay(&mut sheet, &small, k as i64 * 420, row as i64 * 237);
        }
    }
    list.push_str("];\n\npub fn get(key: &str) -> Option<&'static [u8]> {\n    PICTURES.iter().find(|(k, _)| *k == key).map(|(_, bytes)| *bytes)\n}\n");
    std::fs::write(root.join("src/ui/theme_pictures.rs"), list).unwrap();
    if let Ok(path) = std::env::var("CWX_SHEET") {
        sheet.save(path).unwrap();
    }
}
