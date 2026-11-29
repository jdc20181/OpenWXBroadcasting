//! Locator inset (CWXB-164): a small map of the state in the corner with a box showing where the
//! zoomed-in view is. Drawn only when the view is zoomed in past the state, so a statewide or
//! national view never gets a pointless inset.
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

use super::geo::Viewport;
use super::overlays::{paint, panel_color};
use crate::config::Brand;
use crate::gfx::{parse_color, render::rounded_rect};

/// Inset size in frame pixels.
pub const W: f32 = 300.0;
pub const H: f32 = 240.0;

/// Default top-left corner: right side, above the clock.
pub fn origin(frame_w: f32, frame_h: f32) -> (f32, f32) {
    (frame_w - W - 40.0, frame_h - 136.0 - H - 16.0)
}

/// (south, west, north, east) of a set of (lat, lon) rings.
fn bbox(rings: &[Vec<(f64, f64)>]) -> Option<(f64, f64, f64, f64)> {
    let mut it = rings.iter().flatten();
    let &(lat0, lon0) = it.next()?;
    Some(it.fold((lat0, lon0, lat0, lon0), |(s, w, n, e), &(lat, lon)| (s.min(lat), w.min(lon), n.max(lat), e.max(lon))))
}

/// Whether the view is zoomed in enough for an inset to mean something: the view covers less
/// than half the state's width or height.
pub fn worth_showing(view: (f64, f64, f64, f64), state: (f64, f64, f64, f64)) -> bool {
    let (vs, vw, vn, ve) = view;
    let (ss, sw, sn, se) = state;
    (vn - vs) < (sn - ss) * 0.5 || (ve - vw) < (se - sw) * 0.5
}

/// Draw the inset with its top-left at (x, y). Returns false when nothing was drawn (no state
/// under the view centre, boundaries not loaded, or not zoomed in).
pub fn draw(pm: &mut Pixmap, vp: &Viewport, brand: &Brand, x: f32, y: f32) -> bool {
    let Some(region) = super::boundaries::region_at(vp.view.lat, vp.view.lon, true) else { return false };
    let Some(state) = bbox(&region.rings) else { return false };
    let view = vp.bounds();
    if !worth_showing(view, state) {
        return false;
    }
    let (ss, sw, sn, se) = state;
    // Equirectangular with the latitude squeeze, fitted inside the panel with padding.
    let k = ((ss + sn) / 2.0).to_radians().cos().max(0.2);
    let (gw, gh) = ((se - sw) * k, sn - ss);
    let pad = 16.0f32;
    let scale = ((W - 2.0 * pad) as f64 / gw).min((H - 2.0 * pad) as f64 / gh);
    let ox = x + (W - (gw * scale) as f32) / 2.0;
    let oy = y + (H - (gh * scale) as f32) / 2.0;
    let to = |lat: f64, lon: f64| -> (f32, f32) { (ox + ((lon - sw) * k * scale) as f32, oy + ((sn - lat) * scale) as f32) };

    if let Some(path) = rounded_rect(x, y, W, H, 12.0) {
        pm.fill_path(&path, &paint(panel_color(brand, 0.82)), FillRule::Winding, Transform::identity(), None);
    }
    let mut pb = PathBuilder::new();
    for ring in &region.rings {
        for (i, &(lat, lon)) in ring.iter().enumerate() {
            let (px, py) = to(lat, lon);
            if i == 0 { pb.move_to(px, py) } else { pb.line_to(px, py) }
        }
        pb.close();
    }
    if let Some(path) = pb.finish() {
        let mut fill = parse_color("$text", brand);
        fill.set_alpha(0.16);
        pm.fill_path(&path, &paint(fill), FillRule::EvenOdd, Transform::identity(), None);
        let mut line = parse_color("$text", brand);
        line.set_alpha(0.85);
        pm.stroke_path(&path, &paint(line), &Stroke { width: 2.0, ..Default::default() }, Transform::identity(), None);
    }
    // The view box, clamped to the panel, at least a few pixels so a city view still shows.
    let (vs, vw, vn, ve) = view;
    let (x0, y0) = to(vn, vw);
    let (x1, y1) = to(vs, ve);
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (bw, bh) = ((x1 - x0).max(10.0), (y1 - y0).max(8.0));
    let (left, top) = ((cx - bw / 2.0).clamp(x + 4.0, x + W - 4.0 - bw.min(W - 8.0)), (cy - bh / 2.0).clamp(y + 4.0, y + H - 4.0 - bh.min(H - 8.0)));
    if let Some(rect) = tiny_skia::Rect::from_xywh(left, top, bw.min(W - 8.0), bh.min(H - 8.0)) {
        let primary = parse_color("$primary", brand);
        let mut glow = primary;
        glow.set_alpha(0.28);
        let p = PathBuilder::from_rect(rect);
        pm.fill_path(&p, &paint(glow), FillRule::Winding, Transform::identity(), None);
        let mut stroke: Paint = paint(primary);
        stroke.anti_alias = true;
        pm.stroke_path(&p, &stroke, &Stroke { width: 3.0, ..Default::default() }, Transform::identity(), None);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_when_zoomed_in() {
        let indiana = (37.77, -88.10, 41.76, -84.78);
        assert!(worth_showing((38.1, -87.2, 38.7, -86.6), indiana));
        assert!(!worth_showing((36.0, -90.0, 43.0, -83.0), indiana));
    }

    /// Writes locator.png to CWX_LIVE_PNG_DIR (needs the cached state file).
    #[test]
    #[ignore]
    fn render_locator_sample() {
        let Ok(dir) = std::env::var("CWX_LIVE_PNG_DIR") else { return };
        let mut pm = Pixmap::new(1920, 1080).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(30, 60, 50, 255));
        let vp = Viewport::new(crate::config::GeoView { lat: 38.39, lon: -86.93, zoom: 9.0 }, 1920, 1080);
        let brand = crate::config::Settings::default().brand;
        let (x, y) = origin(1920., 1080.);
        assert!(draw(&mut pm, &vp, &brand, x, y), "no state found (state file not cached?)");
        pm.save_png(std::path::Path::new(&dir).join("locator.png")).unwrap();
    }
}
