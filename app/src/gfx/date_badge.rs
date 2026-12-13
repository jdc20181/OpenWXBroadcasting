//! Calendar date badge (CWXB-235): one shared element any graphic can carry, showing the date
//! the graphic is *for* (a calendar page: month, day number, weekday) and optionally when it was
//! *made* ("Made Fri 2:05 PM"), so a graphic shared later still says which day it means.
//!
//! Used by the `DateBadge` layer and, for every full-screen graphic, by the Branding switch
//! `Brand::made_stamp` (a small "Made …" line without editing each graphic).

use chrono::{Datelike, Local, NaiveDate};
use tiny_skia::{Color, FillRule, Mask, Pixmap, Transform};

use crate::config::Brand;
use crate::gfx::text::{draw_line, line_metrics, measure, GlyphCache, TextStyle, Weight};

/// The date a badge shows. `spec` (after bindings): "" or "today", "+N" / "-N" days from today,
/// a weekday name ("monday", "mon": the next one, today counts), or a date ("2026-12-14",
/// "12/14/2026", "Dec 14"). Anything else falls back to today.
pub fn badge_date(spec: &str, today: NaiveDate) -> NaiveDate {
    let s = spec.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("today") {
        return today;
    }
    if s.eq_ignore_ascii_case("tomorrow") {
        return today.succ_opt().unwrap_or(today);
    }
    if let Some(n) = s.strip_prefix('+').or_else(|| s.strip_prefix("today+")).and_then(|n| n.trim().parse::<i64>().ok()) {
        return today + chrono::Duration::days(n);
    }
    if let Some(n) = s.strip_prefix('-').and_then(|n| n.trim().parse::<i64>().ok()) {
        return today - chrono::Duration::days(n);
    }
    let lower = s.to_ascii_lowercase();
    for (i, name) in ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"].iter().enumerate() {
        if lower.len() >= 3 && name.starts_with(&lower) {
            let want = i as i64;
            let have = today.weekday().num_days_from_monday() as i64;
            return today + chrono::Duration::days((want - have).rem_euclid(7));
        }
    }
    for fmt in ["%Y-%m-%d", "%m/%d/%Y", "%m/%d/%y"] {
        if let Ok(d) = NaiveDate::parse_from_str(s, fmt) {
            return d;
        }
    }
    // "Dec 14" / "December 14": this year, or next year if it has already passed.
    for fmt in ["%b %d %Y", "%B %d %Y"] {
        if let Ok(d) = NaiveDate::parse_from_str(&format!("{s} {}", today.year()), fmt) {
            return if d < today - chrono::Duration::days(31) { d.with_year(today.year() + 1).unwrap_or(d) } else { d };
        }
    }
    today
}

/// "Made Fri 2:05 PM".
pub fn made_label(now: chrono::DateTime<Local>) -> String {
    format!("Made {}", now.format("%a %-I:%M %p"))
}

fn paint(color: Color) -> tiny_skia::Paint<'static> {
    let mut p = tiny_skia::Paint::default();
    p.set_color(color);
    p.anti_alias = true;
    p
}

fn alpha(c: Color, a: f32) -> Color {
    Color::from_rgba(c.red(), c.green(), c.blue(), c.alpha() * a.clamp(0.0, 1.0)).unwrap_or(c)
}

/// Draw the calendar page into the layer box (w x h, layer space) at `local`. The header band
/// takes the brand's alert colour, the page is white with dark type, two binder rings on top.
/// `made`: optional line drawn under the page inside the box.
#[allow(clippy::too_many_arguments)]
pub fn draw(pm: &mut Pixmap, glyphs: &mut GlyphCache, local: Transform, mask: Option<&Mask>, w: f32, h: f32, date: NaiveDate, made: Option<&str>, brand: &Brand, opacity: f32) {
    let made_h = if made.is_some() { h * 0.16 } else { 0.0 };
    let page_h = h - made_h;
    // Keep a calendar-page shape (a bit taller than wide), centred in the box.
    let pw = w.min(page_h * 0.92);
    let x0 = (w - pw) / 2.0;
    let ring_r = pw * 0.045;
    let top = ring_r * 1.6;
    let ph = page_h - top;
    let radius = pw * 0.08;
    let header = crate::gfx::parse_color("$alert", brand);
    let header = if header.alpha() < 0.05 { Color::from_rgba8(214, 40, 40, 255) } else { header };

    // Soft shadow, page, header band (rounded top only: draw rounded page, then square the
    // band's bottom edge with a plain rect).
    if let Some(path) = crate::gfx::render::rounded_rect(x0 + pw * 0.02, top + ph * 0.03, pw, ph, radius) {
        pm.fill_path(&path, &paint(Color::from_rgba(0.0, 0.0, 0.0, 0.28 * opacity).unwrap_or(Color::BLACK)), FillRule::Winding, local, mask);
    }
    if let Some(path) = crate::gfx::render::rounded_rect(x0, top, pw, ph, radius) {
        pm.fill_path(&path, &paint(alpha(Color::WHITE, opacity)), FillRule::Winding, local, mask);
    }
    let band_h = ph * 0.26;
    if let Some(path) = crate::gfx::render::rounded_rect(x0, top, pw, band_h, radius) {
        pm.fill_path(&path, &paint(alpha(header, opacity)), FillRule::Winding, local, mask);
    }
    if let Some(rect) = tiny_skia::Rect::from_xywh(x0, top + band_h * 0.5, pw, band_h * 0.5) {
        pm.fill_rect(rect, &paint(alpha(header, opacity)), local, mask);
    }
    // Binder rings.
    for fx in [0.18, 0.82] {
        let cx = x0 + pw * fx;
        let mut pb = tiny_skia::PathBuilder::new();
        if let Some(r) = tiny_skia::Rect::from_xywh(cx - ring_r * 0.55, 0.0, ring_r * 1.1, top + band_h * 0.2) {
            pb.push_rect(r);
        }
        if let Some(path) = pb.finish() {
            pm.fill_path(&path, &paint(alpha(Color::from_rgba8(235, 238, 242, 255), opacity)), FillRule::Winding, local, mask);
        }
    }

    let font_display = crate::gfx::render::resolve_font("$display", brand);
    let font_body = crate::gfx::render::resolve_font("$body", brand);
    let dark = Color::from_rgba8(20, 22, 28, 255);
    let text_on_header = if crate::map::layers::luminance(header) > 0.6 { dark } else { Color::WHITE };
    let mut centred = |pm: &mut Pixmap, text: &str, family: &str, weight: Weight, size: f32, cy: f32, max_w: f32, color: Color| {
        let mut st = TextStyle { family: family.to_string(), weight, size: size * local.sy.abs().max(0.01), color, letter_spacing: 0.0 };
        let room = max_w * local.sx.abs().max(0.01);
        let mut tw = measure(text, &st);
        if tw > room && tw > 0.0 {
            st.size *= room / tw;
            tw = measure(text, &st);
        }
        let (ascent, descent) = line_metrics(&st);
        let cx = x0 + pw / 2.0;
        let px = local.tx + cx * local.sx - tw / 2.0;
        let py = local.ty + cy * local.sy - (ascent + descent) / 2.0 + ascent;
        draw_line(pm, glyphs, text, px, py, &st, opacity, None);
    };
    let month = date.format("%b").to_string().to_uppercase();
    centred(pm, &month, &font_display, Weight::Black, band_h * 0.62, top + band_h * 0.56, pw * 0.8, text_on_header);
    let day = date.day().to_string();
    centred(pm, &day, &font_display, Weight::Black, ph * 0.46, top + band_h + (ph - band_h) * 0.43, pw * 0.86, dark);
    let weekday = date.format("%A").to_string().to_uppercase();
    centred(pm, &weekday, &font_body, Weight::Bold, ph * 0.12, top + ph - (ph - band_h) * 0.14, pw * 0.86, dark);
    if let Some(made) = made {
        centred(pm, made, &font_body, Weight::SemiBold, made_h * 0.62, page_h + made_h * 0.55, w * 0.98, alpha(Color::WHITE, 0.92));
    }
}

/// The Branding "Made …" stamp on a full-screen graphic: small text with a dark pill, bottom-left.
pub fn draw_made_stamp(pm: &mut Pixmap, glyphs: &mut GlyphCache, base: Transform, doc_w: f32, doc_h: f32, text: &str, brand: &Brand, opacity: f32) {
    let size = (doc_h * 0.022).max(12.0);
    let st = TextStyle { family: crate::gfx::render::resolve_font("$body", brand), weight: Weight::SemiBold, size: size * base.sy.abs().max(0.01), color: Color::WHITE, letter_spacing: 0.0 };
    let tw = measure(text, &st) / base.sx.abs().max(0.01);
    let (pad_x, pad_y) = (size * 0.6, size * 0.35);
    let (x, y) = (doc_h * 0.025, doc_h - doc_h * 0.025 - size - pad_y * 2.0);
    if let Some(path) = crate::gfx::render::rounded_rect(x, y, tw + pad_x * 2.0, size + pad_y * 2.0, size * 0.5) {
        pm.fill_path(&path, &paint(Color::from_rgba(0.0, 0.0, 0.0, 0.55 * opacity).unwrap_or(Color::BLACK)), FillRule::Winding, base, None);
    }
    let (ascent, descent) = line_metrics(&st);
    let px = base.tx + (x + pad_x) * base.sx;
    let py = base.ty + (y + pad_y + size / 2.0) * base.sy - (ascent + descent) / 2.0 + ascent;
    let _ = doc_w;
    draw_line(pm, glyphs, text, px, py, &st, opacity, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_dates() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap(); // a Saturday
        assert_eq!(badge_date("", today), today);
        assert_eq!(badge_date("+2", today), NaiveDate::from_ymd_opt(2026, 12, 14).unwrap());
        assert_eq!(badge_date("tomorrow", today), NaiveDate::from_ymd_opt(2026, 12, 13).unwrap());
        assert_eq!(badge_date("monday", today), NaiveDate::from_ymd_opt(2026, 12, 14).unwrap());
        assert_eq!(badge_date("Sat", today), today);
        assert_eq!(badge_date("2026-12-24", today), NaiveDate::from_ymd_opt(2026, 12, 24).unwrap());
        assert_eq!(badge_date("12/14/2026", today), NaiveDate::from_ymd_opt(2026, 12, 14).unwrap());
        assert_eq!(badge_date("Jan 3", today), NaiveDate::from_ymd_opt(2027, 1, 3).unwrap());
        assert_eq!(badge_date("nonsense", today), today);
    }

    /// Render a graphic with a date badge (and the Branding made stamp) for a visual check:
    /// `DATEBADGE_OUT=<dir> cargo test -- --ignored date_badge_render`.
    #[test]
    #[ignore]
    fn date_badge_render() {
        use crate::gfx::model::{Fill, GraphicDoc, Layer};
        let out = std::env::var("DATEBADGE_OUT").unwrap_or_else(|_| std::env::temp_dir().display().to_string());
        let mut settings = crate::config::Settings::default();
        let mut doc = GraphicDoc::new("Badge test", "Test", Some(Fill::linear("#1B3A6B", "#0B1530", 90.0)));
        doc.layers.push(Layer::date_badge("Date badge", 1560.0, 640.0, 280.0, 380.0, "+2", true));
        doc.layers.push(Layer::date_badge("Small badge", 120.0, 120.0, 140.0, 170.0, "", false));
        let data = crate::data::WxSnapshot::default();
        let pm = crate::program::render_graphic_mode(&doc, &settings, &data, 30.0, 1920, 1080, None, crate::gfx::check::PreviewData::Sample);
        pm.save_png(format!("{out}/date-badge.png")).unwrap();
        // Branding stamp on a plain graphic.
        settings.brand.made_stamp = true;
        let mut plain = GraphicDoc::new("Stamp test", "Test", Some(Fill::solid("#20304A")));
        plain.layers.clear();
        let pm = crate::program::render_graphic_mode(&plain, &settings, &data, 30.0, 1920, 1080, None, crate::gfx::check::PreviewData::Sample);
        pm.save_png(format!("{out}/made-stamp.png")).unwrap();
    }
}
