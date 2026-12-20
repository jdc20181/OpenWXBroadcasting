use super::*;
use crate::gfx::model::LayerKind;
use crate::gfx::{parse_color, parse_hex};
use tiny_skia::Color;

#[test]
fn built_in_themes_in_order() {
    let ids: Vec<String> = builtin().into_iter().map(|t| t.id).collect();
    assert_eq!(ids, ["classic", "modern", "light", "high_contrast", "winter", "severe", "minimal", "glass", "spring", "summer", "fall", "tropical"]);
}

#[test]
fn a_glass_theme_uses_its_own_panel_colour() {
    let brand = Brand::default();
    let panel = Fill::linear(crate::gfx::look::MODERN_PANEL_FROM, crate::gfx::look::MODERN_PANEL_TO, 90.0);
    for id in ["winter", "glass", "spring", "tropical"] {
        let theme = builtin().into_iter().find(|t| t.id == id).unwrap();
        assert!(theme.panel_override(&panel, "modern", &theme.brand(&brand, false)).is_some(), "{id} kept the stock navy panels");
    }
    assert!(Theme::default().panel_override(&panel, "modern", &brand).is_none(), "Modern keeps its own panels");
}

#[test]
fn classic_and_modern_keep_the_station_colours() {
    let brand = Brand { primary: "#123456".into(), ..Brand::default() };
    for theme in builtin().into_iter().filter(|t| t.id == "classic" || t.id == "modern") {
        assert_eq!(theme.brand(&brand, false), brand, "{} changed the station brand", theme.id);
    }
}

#[test]
fn station_fonts_win_unless_theme_fonts_is_on() {
    let brand = Brand::default();
    let theme = Theme { fonts: ThemeFonts { display: Some("Inter".into()), body: None }, ..Theme::default() };
    assert_eq!(theme.brand(&brand, false).font_display, brand.font_display);
    assert_eq!(theme.brand(&brand, true).font_display, "Inter");
    assert_eq!(theme.brand(&brand, true).font_body, brand.font_body);
}

#[test]
fn theme_tokens_fall_back_to_the_built_in_value() {
    let brand = Brand::default();
    let light = builtin().into_iter().find(|t| t.id == "light").unwrap();
    {
        let _g = scoped(Theme::default(), false);
        // Modern sets no header colour: the fallback after `|` is used.
        assert_eq!(parse_color("$theme.header_from|#FFFFFF", &brand), parse_hex("#FFFFFF").unwrap());
    }
    let _g = scoped(light, false);
    assert_eq!(parse_color("$theme.header_from|#FFFFFF", &brand), parse_hex("#0B3A66").unwrap());
}

#[test]
fn json_round_trip_and_defaults() {
    for theme in builtin() {
        let json = serde_json::to_string(&theme).unwrap();
        let back: Theme = serde_json::from_str(&json).unwrap();
        assert_eq!(back, theme);
    }
    // A hand-written file with only a name and one colour still loads.
    let t: Theme = serde_json::from_str(r##"{"id":"mine","name":"Mine","colors":{"primary":"#FF0000"}}"##).unwrap();
    assert_eq!(t.colors.primary.as_deref(), Some("#FF0000"));
    assert_eq!(t.panel.style, PanelStyle::Glass); // unset fields take Modern's defaults
}

#[test]
fn panels_change_only_when_the_style_differs() {
    let brand = Brand::default();
    let classic_panel = Fill::solid("rgba(255,255,255,0.07)");
    let modern = Theme::default();
    let classic = builtin().into_iter().find(|t| t.id == "classic").unwrap();
    // Each look's own panels stay as built in its own theme.
    assert!(classic.panel_override(&classic_panel, "classic", &brand).is_none());
    // A Solid theme turns the classic sheet into an opaque panel.
    let severe = builtin().into_iter().find(|t| t.id == "severe").unwrap();
    assert!(severe.panel_override(&classic_panel, "classic", &brand).is_some());
    // Non-panel fills are never touched.
    assert!(modern.panel_override(&Fill::solid("#FF0000"), "modern", &brand).is_none());
}

#[test]
fn restyle_needs_an_explicit_theme() {
    let doc = crate::gfx::templates::build_in("seven_day", "classic").unwrap();
    let not_picked = Active { theme: Theme::default(), explicit: false, fonts: false };
    assert!(restyle(&doc, &not_picked, &Brand::default()).is_none(), "graphics must not change until a theme is picked");
    let picked = Active { theme: Theme::default(), explicit: true, fonts: false };
    let out = restyle(&doc, &picked, &Brand::default()).expect("classic graphic in the Modern theme is restyled");
    assert_eq!(out.look, "modern");
    assert_eq!(out.background, Some(Fill::Theme));
}

// ---- Contrast over the built-in templates --------------------------------------------------

fn blend(under: Color, over: Color) -> Color {
    let a = over.alpha();
    Color::from_rgba(
        over.red() * a + under.red() * (1.0 - a),
        over.green() * a + under.green() * (1.0 - a),
        over.blue() * a + under.blue() * (1.0 - a),
        1.0,
    )
    .unwrap_or(under)
}

fn fill_color(fill: &Fill, brand: &Brand, theme: &Theme) -> Color {
    let mid = |a: Color, b: Color| blend(a, Color::from_rgba(b.red(), b.green(), b.blue(), b.alpha() * 0.5).unwrap_or(b));
    match fill {
        Fill::Solid { color } => parse_color(color, brand),
        Fill::Linear { from, to, .. } => mid(parse_color(from, brand), parse_color(to, brand)),
        Fill::Theme => mid(parse_color(&theme.background.from, brand), parse_color(&theme.background.to, brand)),
    }
}

/// Text layers whose ink is hard to read on what's under them, for one template in one theme:
/// (layer name, contrast ratio). The colour under a text is the background with every visible
/// shape that covers the text's centre blended on top, in layer order.
fn unreadable(key: &str, theme: &Theme) -> Vec<(String, f32)> {
    let _g = scoped(theme.clone(), false);
    let active = active();
    let Some(doc) = crate::gfx::templates::build_in(key, &theme.frame) else { return Vec::new() };
    let brand = theme.brand(&Brand::default(), false);
    let doc = restyle(&doc, &active, &brand).unwrap_or(doc);
    if doc.background.is_none() {
        return Vec::new(); // overlays sit on video: no fixed backdrop to judge against
    }
    let base = doc.background.as_ref().map(|f| fill_color(f, &brand, theme)).unwrap_or(Color::BLACK);
    let mut bad = Vec::new();
    for (i, layer) in doc.layers.iter().enumerate().filter(|(_, l)| l.visible && l.opacity > 0.5) {
        let LayerKind::Text { color, size, shadow, .. } = &layer.kind else { continue };
        if color.contains("{{") || *size < 1.0 {
            continue;
        }
        let (cx, cy) = (layer.x + layer.w / 2.0, layer.y + layer.h / 2.0);
        let mut under = base;
        for shape in doc.layers[..i].iter().filter(|l| l.visible && l.opacity > 0.05) {
            if cx < shape.x || cy < shape.y || cx > shape.x + shape.w || cy > shape.y + shape.h {
                continue;
            }
            let fill = match &shape.kind {
                LayerKind::Rect { fill, .. } => theme
                    .panel_override(fill, &doc.look, &brand)
                    .map(|(f, _, _)| f)
                    .unwrap_or_else(|| fill.clone()),
                LayerKind::Ellipse { fill, .. } => fill.clone(),
                _ => continue,
            };
            let c = fill_color(&fill, &brand, theme);
            let c = Color::from_rgba(c.red(), c.green(), c.blue(), c.alpha() * shape.opacity).unwrap_or(c);
            under = blend(under, c);
        }
        let ink = parse_color(color, &brand);
        let ratio = crate::map::layers::contrast(ink, under);
        // Large broadcast text (24 px and up at 1080p) needs 3:1; a drop shadow helps a little.
        let need = if *shadow { 2.6 } else { 3.0 };
        if ratio < need {
            bad.push((layer.name.clone(), ratio));
        }
    }
    bad
}

/// Every built-in template stays readable in every starter theme (CWXB-236 step 7).
#[test]
fn built_in_templates_readable_in_every_starter_theme() {
    let mut failures = Vec::new();
    for theme in builtin() {
        for info in crate::gfx::templates::TEMPLATES.iter().chain(crate::gfx::templates::TEMPLATES_EXT.iter()) {
            for (layer, ratio) in unreadable(info.key, &theme) {
                failures.push(format!("{} / {} / {layer}: {ratio:.2}", theme.id, info.key));
            }
        }
    }
    assert!(failures.is_empty(), "{} unreadable text layers:\n{}", failures.len(), failures.join("\n"));
}

/// Contact sheet: one built-in graphic in every built-in theme (THEME_CONTACT_OUT = png path).
#[test]
#[ignore]
fn theme_contact_sheet() {
    let Some(out) = std::env::var_os("THEME_CONTACT_OUT").map(PathBuf::from) else { return };
    let key = std::env::var("THEME_CONTACT_KEY").unwrap_or_else(|_| "seven_day".into());
    let settings = crate::config::Settings::default();
    let data = crate::data::WxSnapshot::default();
    let (tw, th) = (640u32, 360u32);
    let mut sheet = tiny_skia::Pixmap::new(tw * 3, th * (builtin().len() as u32).div_ceil(3)).unwrap();
    for (i, theme) in builtin().into_iter().enumerate() {
        let _g = scoped(theme.clone(), false);
        let doc = crate::gfx::templates::build_in(&key, &theme.frame).unwrap();
        let pm = crate::program::render_graphic(&doc, &settings, &data, crate::gfx::render::SETTLED, tw, th, None);
        let (x, y) = ((i as u32 % 3 * tw) as i32, (i as u32 / 3 * th) as i32);
        sheet.draw_pixmap(x, y, pm.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
    }
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    sheet.save_png(&out).unwrap();
}
