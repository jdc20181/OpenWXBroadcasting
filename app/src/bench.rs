//! System performance benchmark (Settings > Performance > Run benchmark): times the work the
//! app does on air and writes a report to Exports.

use std::time::Instant;

use crate::{config::Settings, data::WxSnapshot};

pub struct BenchResult {
    pub name: &'static str,
    pub ms: f64,
    /// Plain-language verdict ("Good", "OK", "Slow: …").
    pub verdict: String,
}

fn time<T>(runs: u32, mut f: impl FnMut() -> T) -> f64 {
    let started = Instant::now();
    for _ in 0..runs {
        std::hint::black_box(f());
    }
    started.elapsed().as_secs_f64() * 1000.0 / runs as f64
}

fn verdict(ms: f64, good: f64, ok: f64, advice: &str) -> String {
    if ms <= good {
        "Good".into()
    } else if ms <= ok {
        "OK".into()
    } else {
        format!("Slow: {advice}")
    }
}

pub fn run(settings: &Settings, data: &WxSnapshot) -> Vec<BenchResult> {
    let mut out = Vec::new();
    let (w, h) = (crate::config::FRAME_W, crate::config::FRAME_H);

    // Full-screen graphic render (the heaviest template-style graphic).
    let doc = crate::gfx::templates::build("seven_day").or_else(|| crate::gfx::templates::build("current"));
    if let Some(doc) = doc {
        let t = doc.intro_length() + 0.5;
        let ms = time(10, || crate::program::render_graphic(&doc, settings, data, t, w, h, None));
        out.push(BenchResult { name: "Graphic render (1080p)", ms, verdict: verdict(ms, 16.0, 33.0, "turn on Low-resource mode") });
    }

    // Map overlays: draw every warning polygon (fill + outline) at 1080p.
    let ms = time(10, || {
        let mut pm = tiny_skia::Pixmap::new(w, h).expect("pixmap");
        let vp = crate::map::geo::Viewport::new(settings.home, w, h);
        crate::map::overlays::draw_alerts(&mut pm, &vp, &data.map_alerts, true, false);
        pm
    });
    out.push(BenchResult { name: "Warning polygons", ms, verdict: verdict(ms, 5.0, 12.0, "show fewer alert types (watches, advisories)") });

    // Text layout and drawing.
    let style = crate::gfx::text::TextStyle { family: settings.brand.font_body.clone(), weight: crate::gfx::text::Weight::SemiBold, size: 42.0, color: tiny_skia::Color::WHITE, letter_spacing: 0.0 };
    let mut cache = crate::gfx::text::GlyphCache::default();
    let ms = time(20, || {
        let mut pm = tiny_skia::Pixmap::new(1200, 400).expect("pixmap");
        crate::gfx::text::draw_text_box(&mut pm, &mut cache, "Severe thunderstorms with damaging winds and large hail are possible this afternoon and evening", (0.0, 0.0, 1200.0, 400.0), &style, crate::gfx::text::Align::Left, false, true, true, true, 1.0);
        pm
    });
    out.push(BenchResult { name: "Text layout", ms, verdict: verdict(ms, 4.0, 10.0, "fewer text layers with Shrink to fit") });

    // Image encoding (exports, control server, recording).
    let frame = tiny_skia::Pixmap::new(w, h).expect("pixmap");
    let ms = time(3, || crate::ops::pixmap_png(&frame));
    out.push(BenchResult { name: "PNG encode (1080p)", ms, verdict: verdict(ms, 60.0, 150.0, "OBS browser source: use /program.mjpg") });

    // Disk: write and read 16 MB in the exports folder.
    let dir = crate::library::exports_dir();
    let path = dir.join(".bench.tmp");
    let blob = vec![0x5Au8; 16 * 1024 * 1024];
    let started = Instant::now();
    let ok = std::fs::write(&path, &blob).is_ok() && std::fs::read(&path).map(|b| b.len() == blob.len()).unwrap_or(false);
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let _ = std::fs::remove_file(&path);
    out.push(BenchResult { name: "Disk (16 MB write + read)", ms, verdict: if !ok { "Failed: check the Documents folder".into() } else { verdict(ms, 120.0, 400.0, "recordings may drop frames; record to an SSD") } });

    // Network: the station API round trip.
    let url = format!("{}/api/weather/spc-outlooks", settings.api_base.trim_end_matches('/'));
    let started = Instant::now();
    let net_ok = crate::net::runtime().block_on(async move { crate::net::get_logged(&url, std::time::Duration::from_secs(10)).await.is_ok() });
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    out.push(BenchResult { name: "Station API round trip", ms, verdict: if !net_ok { "Failed: check the connection (Ready for air?)".into() } else { verdict(ms, 400.0, 1500.0, "slow connection; radar loops will fill in slowly") } });
    out
}

#[cfg(test)]
mod tests {
    /// Prints how long the per-frame binding table takes to build (cargo test -- --ignored
    /// --nocapture bindings_build_cost).
    #[test]
    #[ignore]
    fn bindings_build_cost() {
        let settings = crate::config::Settings::default();
        let data = crate::data::WxSnapshot::default();
        let ms = super::time(20, || crate::gfx::bind::Bindings::build(&data, &settings, None, "twc"));
        let sets = super::time(20, || {
            let mut b = crate::gfx::bind::Bindings::default();
            crate::gfx::sets::bind(&mut b, &data, &settings);
            b
        });
        let built = crate::gfx::bind::Bindings::build(&data, &settings, None, "twc");
        let clone = super::time(20, || built.clone());
        println!("Bindings::build: {ms:.2} ms ({} values), of which sets::bind {sets:.2} ms; clone {clone:.2} ms", built.values().len());
    }

    /// CWXB-114: frame cost of typical on-air graphics at 1080p and 4K, split into the binding
    /// table and the drawing, so the hotspot shows (cargo test --release -- --ignored
    /// --nocapture frame_cost_1080p_4k).
    #[test]
    #[ignore]
    fn frame_cost_1080p_4k() {
        let settings = crate::config::Settings::default();
        let data = std::sync::Arc::new(crate::data::WxSnapshot::default());
        for key in ["seven_day", "current", "lower_third", "alert_crawl", "regional_outlook"] {
            let Some(doc) = crate::gfx::templates::build(key) else { continue };
            let t = doc.intro_length() + 0.5;
            for (w, h, label) in [(1920u32, 1080u32, "1080p"), (3840, 2160, "4K")] {
                // Warm the glyph and image caches first, as on air.
                let _ = crate::program::render_graphic_shared(&doc, &settings, &data, t, w, h);
                let ms = super::time(8, || crate::program::render_graphic_shared(&doc, &settings, &data, t, w, h));
                println!("{key:>18} {label:>5}: {ms:7.2} ms a frame (budget 33 ms at 30 fps)");
            }
        }
        let bind = super::time(20, || crate::gfx::bind::Bindings::shared(&data, &settings, None, &settings.radar_palette));
        println!("Bindings::shared: {bind:.2} ms");
    }

    /// CWXB-40: the owner's 7 reference graphics, rendered with sample data to CWX_QA_NEW_DIR
    /// (the hand-drawn zones one is winter_map's qa_winter_maps, winter-region-zones.png).
    #[test]
    #[ignore]
    fn qa_education_reference_set() {
        let Some(dir) = std::env::var_os("CWX_QA_NEW_DIR").map(std::path::PathBuf::from) else { return };
        let dir = dir.join("cwxb-40");
        std::fs::create_dir_all(&dir).unwrap();
        let settings = crate::config::Settings::default();
        let data = crate::data::WxSnapshot::default();
        for (n, key) in [
            (1, "set_tornado_ytd"),
            (1, "set_yearcmp__tornado_ytd_state"),
            (2, "set_tornado_confirmed"),
            (3, "set_tornado_top_years"),
            (4, "set_county_compare"),
            (4, "set_cold_alert_compare"),
            (4, "set_cold_criteria_compare"),
            (4, "set_winter_criteria_compare"),
            (5, "set_four_panel_timeline"),
            (6, "set_forecast_zones"),
            (7, "set_holiday_countdown"),
        ] {
            let Some(doc) = crate::gfx::templates::build(key) else {
                println!("{n}: {key} MISSING");
                continue;
            };
            let doc = doc.default_view().unwrap_or(doc);
            let pm = crate::program::render_graphic_mode(&doc, &settings, &data, 10_000., 1920, 1080, None, crate::gfx::check::PreviewData::Sample);
            pm.save_png(dir.join(format!("{n}-{key}.png"))).unwrap();
            println!("{n}: {key} -> {}", doc.name);
        }
        // CWXB-114 look check: the cached panels and 1:1 copies must look as before.
        let dir = dir.with_file_name("cwxb-114");
        std::fs::create_dir_all(&dir).unwrap();
        for key in ["seven_day", "current", "regional_outlook", "lower_third"] {
            let Some(doc) = crate::gfx::templates::build(key) else { continue };
            for (w, h) in [(1920u32, 1080u32), (1280, 720)] {
                let pm = crate::program::render_graphic_mode(&doc, &settings, &data, 10_000., w, h, None, crate::gfx::check::PreviewData::Sample);
                pm.save_png(dir.join(format!("{key}-{h}.png"))).unwrap();
            }
        }
    }

    /// CWXB-114: cost of each layer of a graphic at 1080p (that layer alone over the background),
    /// to find the hotspot (cargo test --release -- --ignored --nocapture frame_cost_by_layer;
    /// FRAME_COST_KEY picks the graphic, default seven_day).
    #[test]
    #[ignore]
    fn frame_cost_by_layer() {
        let settings = crate::config::Settings::default();
        let data = std::sync::Arc::new(crate::data::WxSnapshot::default());
        let key = std::env::var("FRAME_COST_KEY").unwrap_or_else(|_| "seven_day".into());
        let doc = crate::gfx::templates::build(&key).expect("template");
        let doc = if doc.inherits.is_some() { doc.resolved() } else { doc };
        let t = doc.intro_length() + 0.5;
        // FRAME_COST_4K=1 measures at 3840x2160 instead.
        let (fw, fh) = if std::env::var_os("FRAME_COST_4K").is_some() { (3840u32, 2160u32) } else { (1920, 1080) };
        let frame = |d: &crate::gfx::model::GraphicDoc| super::time(6, || crate::program::render_graphic_shared(d, &settings, &data, t, fw, fh));
        let _ = crate::program::render_graphic_shared(&doc, &settings, &data, t, fw, fh);
        let all = frame(&doc);
        let mut bare = doc.clone();
        bare.layers.iter_mut().for_each(|l| l.visible = false);
        let base = frame(&bare);
        println!("{key}: whole frame {all:.2} ms, background only {base:.2} ms, {} layers", doc.layers.len());
        let mut empty = bare.clone();
        empty.background = None;
        let nothing = frame(&empty);
        let alloc = super::time(10, || tiny_skia::Pixmap::new(fw, fh));
        let doc_clone = super::time(10, || doc.clone());
        let mut no_stamp = settings.clone();
        no_stamp.brand.made_stamp = false;
        let unstamped = super::time(6, || crate::program::render_graphic_shared(&bare, &no_stamp, &data, t, fw, fh));
        let active = crate::gfx::theme::active();
        println!("  background without the Made stamp {unstamped:.2} ms; theme background {:?} {:?}", active.theme.background.kind, bare.background);
        let shared = crate::gfx::bind::Bindings::shared(&data, &settings, None, &settings.radar_palette);
        let one_set = super::time(10, || {
            let mut b = (*shared).clone();
            b.set("bench_probe", "1");
            b
        });
        println!("  of which: no background, no layers {nothing:.2} ms; frame pixmap {alloc:.2} ms; doc clone {doc_clone:.3} ms; bindings copy + one set {one_set:.2} ms; data overrides {}", doc.data_overrides.len());
        let mut rows = Vec::new();
        for (i, layer) in doc.layers.iter().enumerate().filter(|(_, l)| l.visible) {
            let mut one = bare.clone();
            one.layers[i].visible = true;
            let _ = crate::program::render_graphic_shared(&one, &settings, &data, t, fw, fh);
            let ms = frame(&one) - base;
            let kind = format!("{:?}", layer.kind);
            rows.push((ms, format!("{:<28} {:>5.0}x{:<5.0} {}", layer.name, layer.w, layer.h, kind.chars().take(40).collect::<String>())));
        }
        rows.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (ms, row) in rows.iter().take(25) {
            println!("{ms:7.2} ms  {row}");
        }
    }
}

/// Markdown report in Exports.
pub fn report(results: &[BenchResult]) -> anyhow::Result<std::path::PathBuf> {
    let mut md = format!("# Performance benchmark\n\n{}\n\n| Test | Time | Result |\n|---|---|---|\n", chrono::Local::now().format("%Y-%m-%d %H:%M"));
    for r in results {
        md.push_str(&format!("| {} | {:.1} ms | {} |\n", r.name, r.ms, r.verdict));
    }
    let path = crate::library::exports_dir().join(format!("Benchmark {}.md", chrono::Local::now().format("%Y-%m-%d %H-%M")));
    std::fs::write(&path, md)?;
    Ok(path)
}
