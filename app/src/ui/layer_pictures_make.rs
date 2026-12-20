//! Draws the fixed sample pictures for the Map layers panel (CWXB-262). Run it after adding a
//! layer; it writes assets/layers/*.jpg and the list in layer_pictures.rs:
//!
//! `CWX_SHAPES=<folder with us-states.json and us-counties.json> cargo test make_layer_pictures -- --ignored`
//!
//! The weather is made up (so the snow picture has snow in July) but the colours are the app's
//! own scales, and the outlines are the real counties and states. No station branding.

use image::{imageops::FilterType, RgbaImage};
use tiny_skia::{Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};

use super::{tiles, Flag, Pick};
use crate::{
    config::Basemap,
    futurecast::Product,
    grid::{self, PrecipKind},
    map::{
        dualpol,
        scene::{DataField, SatChannel, SiteProduct},
    },
    twc,
};

const W: u32 = 608;
const H: u32 = 342;

type Rgb = [u8; 3];

struct Shapes {
    states: Vec<Vec<(f64, f64)>>,
    counties: Vec<Vec<(f64, f64)>>,
}

/// The part of the country in the picture: centre and width in degrees of longitude.
#[derive(Clone, Copy)]
struct View {
    lon: f64,
    lat: f64,
    span: f64,
}

/// Where Kansas, Oklahoma, Missouri and Arkansas meet: a neutral storm region, on purpose not
/// anyone's home area.
const LOCAL: View = View { lon: -96.2, lat: 37.1, span: 8.5 };
const NATION: View = View { lon: -96.0, lat: 38.3, span: 60.0 };
const GULF: View = View { lon: -84.5, lat: 27.5, span: 24.0 };

impl View {
    fn at(&self, (lon, lat): (f64, f64)) -> (f32, f32) {
        let k = W as f64 / self.span;
        (((lon - self.lon) * k + W as f64 / 2.0) as f32, ((self.lat - lat) * k / self.lat.to_radians().cos() + H as f64 / 2.0) as f32)
    }
}

fn load() -> Shapes {
    let dir = std::path::PathBuf::from(std::env::var("CWX_SHAPES").expect("set CWX_SHAPES"));
    let read = |file: &str| {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(file)).expect(file)).expect(file);
        let mut rings = Vec::new();
        for f in v["features"].as_array().into_iter().flatten() {
            crate::data::collect_rings(&f["geometry"], &mut rings);
        }
        rings
    };
    Shapes { states: read("us-states.json"), counties: read("us-counties.json") }
}

fn solid(c: Rgb, a: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(c[0], c[1], c[2], (a.clamp(0.0, 1.0) * 255.0) as u8));
    p.anti_alias = true;
    p
}

fn pen(width: f32) -> Stroke {
    Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() }
}

fn line(points: &[(f32, f32)], close: bool) -> Option<Path> {
    let mut b = PathBuilder::new();
    for (i, (x, y)) in points.iter().enumerate() {
        if i == 0 { b.move_to(*x, *y) } else { b.line_to(*x, *y) }
    }
    if close {
        b.close();
    }
    b.finish()
}

/// Repeatable noise, 0 to 1.
fn hash(x: i32, y: i32) -> f32 {
    let n = (x.wrapping_mul(374_761_393).wrapping_add(y.wrapping_mul(668_265_263))) as u32;
    let n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    ((n ^ (n >> 16)) & 0xFFFF) as f32 / 65535.0
}

fn noise(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fx, fy) = (s(x - ix as f32), s(y - iy as f32));
    let top = hash(ix, iy) * (1.0 - fx) + hash(ix + 1, iy) * fx;
    let low = hash(ix, iy + 1) * (1.0 - fx) + hash(ix + 1, iy + 1) * fx;
    top * (1.0 - fy) + low * fy
}

fn cloud(x: f32, y: f32) -> f32 {
    (0..5).map(|i| noise(x * 2f32.powi(i) + i as f32 * 7.3, y * 2f32.powi(i)) * 0.5f32.powi(i + 1)).sum::<f32>() / 0.97
}

/// Push a point around by smooth noise, so round shapes come out ragged.
fn warp(u: f32, v: f32, seed: f32, by: f32) -> (f32, f32) {
    let soft = |x: f32, y: f32| noise(x, y) * 0.65 + noise(x * 2.3 + 4.0, y * 2.3) * 0.35 - 0.5;
    (u + soft(u * 4.2 + seed, v * 2.6 + 11.0) * by, v + soft(u * 4.2 + 31.0, v * 2.6 + seed) * by * 1.2)
}

fn bump(u: f32, v: f32, cx: f32, cy: f32, r: f32) -> f32 {
    (-((u - cx).powi(2) * 3.16 + (v - cy).powi(2)) / (r * r)).exp()
}

// Patterns over the picture: u across, v down, both 0 to 1; results 0 to 1 unless noted.

/// Low in the north-west, high in the south-east, with a wavy edge.
fn slope(u: f32, v: f32) -> f32 {
    (v * 0.78 + u * 0.22 + 0.07 * (u * 7.0 + 1.0).sin() + 0.05 * (u * 13.0 + v * 9.0).sin() + (cloud(u * 4.0, v * 3.0) - 0.5) * 0.16).clamp(0.0, 1.0)
}

/// A broad streak from west to east.
fn band(u: f32, v: f32) -> f32 {
    let mid = 0.60 - 0.30 * u + 0.05 * (u * 8.0).sin();
    ((-((v - mid) / 0.21).powi(2)).exp() * (0.72 + 0.5 * (cloud(u * 5.0, v * 5.0) - 0.4))).clamp(0.0, 1.0)
}

/// A few separate maxima.
fn blobs(u: f32, v: f32) -> f32 {
    (bump(u, v, 0.34, 0.60, 0.34) + 0.75 * bump(u, v, 0.72, 0.36, 0.26) + 0.45 * bump(u, v, 0.60, 0.85, 0.2) + (cloud(u * 5.0, v * 4.0) - 0.5) * 0.25).clamp(0.0, 1.0)
}

/// Both signs, -1 to 1.
fn wave(u: f32, v: f32) -> f32 {
    ((u * 6.5 + v * 3.0 + cloud(u * 3.0, v * 3.0) * 2.5).sin() * 0.8 + (v * 8.0 - u * 3.0).sin() * 0.35).clamp(-1.0, 1.0)
}

/// Thin lines (drylines, boundaries).
fn edge(u: f32, v: f32) -> f32 {
    let mid = 0.30 + 0.42 * v + 0.07 * (v * 7.0).sin();
    let second = 0.82 - 0.25 * v + 0.04 * (v * 11.0).sin();
    ((-((u - mid) / 0.045).powi(2)).exp() + 0.55 * (-((u - second) / 0.035).powi(2)).exp()).clamp(0.0, 1.0)
}

/// Radar echo in dBZ: a line of storms with lighter rain behind it.
fn echo(u: f32, v: f32) -> f32 {
    let bow = 0.60 - 0.55 * (v - 0.5).powi(2) + 0.02 * (v * 22.0).sin();
    let back = bow - u;
    let core = (-((u - bow) / 0.035).powi(2)).exp();
    let rain = if back > 0.0 { (-(back / 0.22).powi(2)).exp() } else { (-(back / 0.02).powi(2)).exp() };
    let texture = cloud(u * 14.0, v * 9.0);
    let d = 34.0 * rain * (0.55 + 0.75 * texture) + 30.0 * core * (0.45 + texture) * (1.0 - (v - 0.5).abs() * 1.2).max(0.0);
    let cells = 52.0 * bump(u, v, 0.80, 0.30, 0.06) + 46.0 * bump(u, v, 0.88, 0.58, 0.05);
    d.max(cells) - 4.0
}

/// How a forecast map is drawn: (lowest value, highest value, pattern).
fn field_sample(field: DataField) -> (f32, f32, fn(f32, f32) -> f32) {
    use DataField::*;
    match field {
        Temperature => (18.0, 84.0, slope),
        FeelsLike => (2.0, 102.0, slope),
        HighTemp => (38.0, 96.0, slope),
        LowTemp => (-8.0, 52.0, slope),
        GroundTemp => (20.0, 66.0, slope),
        DewPoint => (22.0, 76.0, slope),
        Humidity => (25.0, 98.0, blobs),
        WindSpeed => (4.0, 42.0, band),
        WindGust => (8.0, 62.0, band),
        MaxGust => (12.0, 72.0, blobs),
        Pressure => (992.0, 1034.0, slope),
        PressureAnomaly => (-5.0, 5.0, wave),
        CloudCover => (0.0, 110.0, |u, v| ((cloud(u * 5.0, v * 4.0) - 0.28) * 2.2).clamp(0.0, 0.95)),
        FogRisk => (0.0, 105.0, blobs),
        Futurecast => (0.0, 0.0, band),
        RainTotal => (0.0, 4.2, band),
        SnowTotal => (-1.5, 15.0, band),
        Snow10 => (-2.0, 12.0, band),
        SnowKuchera => (-1.0, 19.0, band),
        SnowRate => (-0.2, 2.2, band),
        SnowRatio => (6.0, 30.0, |u, v| 1.0 - slope(u, v)),
        SnowChance => (0.0, 105.0, band),
        IceTotal => (-0.15, 0.95, band),
        IceAccretion => (-0.04, 0.24, band),
        TempChange => (-22.0, 20.0, slope),
        Convergence | MoistureConvergence | ThetaEAdvection => (-9.0, 9.0, wave),
        Omega | QVector | TempAdvection | Frontogenesis => (-9.5, 9.5, wave),
        ThetaE => (298.0, 358.0, slope),
        Dryline | Boundaries => (0.0, 9.0, edge),
        DiffHeating => (0.0, 34.0, edge),
        ColdPool => (0.0, 13.0, blobs),
        RoadHazard => (0.0, 3.1, band),
        Cape => (-300.0, 4600.0, |u, v| slope(u, v).powf(1.3)),
        Stp | Scp => (-0.6, 8.5, blobs),
        LakeEffect | SnowSquall => (-0.8, 7.5, band),
        LapseRate => (5.0, 9.0, slope),
        Lcl => (600.0, 9500.0, |u, v| 1.0 - slope(u, v)),
        WetBulbZero | FreezingLevel => (500.0, 14000.0, slope),
        PrecipType => (0.0, 0.0, band),
        AirQuality => (20.0, 235.0, blobs),
        Smoke => (-20.0, 220.0, blobs),
        SmokeVisibility => (8.0, 0.3, blobs),
        FireDanger => (-5.0, 95.0, |u, v| 1.0 - slope(u, v)),
        SoilMoisture => (15.0, 98.0, blobs),
        FloodGuidance => (3.8, 0.4, blobs),
        FloodRatio => (-20.0, 230.0, blobs),
        FloodPotential => (-1.0, 10.0, blobs),
        RainRateExceed => (-0.4, 3.0, blobs),
    }
}

struct Canvas<'a> {
    pm: Pixmap,
    shapes: &'a Shapes,
    view: View,
}

impl<'a> Canvas<'a> {
    fn new(shapes: &'a Shapes, view: View) -> Self {
        let mut pm = Pixmap::new(W, H).unwrap();
        pm.fill(Color::from_rgba8(17, 21, 29, 255));
        Self { pm, shapes, view }
    }

    /// Colour every point: the function gets u, v and returns a colour and how solid it is.
    fn shade(&mut self, f: impl Fn(f32, f32) -> Option<(Rgb, f32)>) {
        for y in 0..H {
            for x in 0..W {
                let Some((c, a)) = f(x as f32 / W as f32, y as f32 / H as f32) else { continue };
                let i = ((y * W + x) * 4) as usize;
                let d = self.pm.data_mut();
                for k in 0..3 {
                    d[i + k] = (d[i + k] as f32 * (1.0 - a) + c[k] as f32 * a) as u8;
                }
            }
        }
    }

    fn field(&mut self, field: DataField) {
        let (lo, hi, pattern) = field_sample(field);
        // Each layer gets its own weather, so tiles that share a pattern don't look the same.
        let seed = field as i32;
        let flip = hash(seed, 77) > 0.5;
        let (du, dv) = ((hash(seed, 5) - 0.5) * 0.34, (hash(seed, 6) - 0.5) * 0.18);
        self.shade(|u, v| {
            let (u, v) = warp(if flip { 1.0 - u } else { u } + du, v + dv, seed as f32 * 3.7, 0.30);
            let value = if pattern as usize == wave as usize { hi * wave(u, v) } else { lo + (hi - lo) * pattern(u, v) };
            grid::field_rgba(field, value, 0.92).map(|c| ([c[0], c[1], c[2]], c[3] as f32 / 255.0))
        });
    }

    /// Rain, mix and snow across a storm (snow on the cold, north-west side).
    fn precip(&mut self, colored: impl Fn(f32, PrecipKind) -> Option<[u8; 4]>) {
        self.shade(|u, v| {
            let rate = (band(u, v) - 0.16).max(0.0).powf(1.5) * 0.75;
            let cold = u * 0.45 + v + 0.06 * (u * 9.0).sin();
            let kind = if cold < 0.60 { PrecipKind::Snow } else if cold < 0.72 { PrecipKind::Mix } else { PrecipKind::Rain };
            colored(rate, kind).map(|c| ([c[0], c[1], c[2]], c[3] as f32 / 255.0))
        });
    }

    fn radar(&mut self, strength: f32) {
        self.shade(|u, v| twc::rain(echo(u, v)).map(|c| (c, strength)));
    }

    /// One radar's view: a disc of gates around the site, coloured by `f(u, v)`.
    fn disc(&mut self, f: impl Fn(f32, f32) -> Option<Rgb>) {
        self.shade(|u, v| {
            let (dx, dy) = ((u - 0.5) * 1.778, v - 0.5);
            let r = (dx * dx + dy * dy).sqrt();
            if !(0.012..0.62).contains(&r) {
                return None;
            }
            // Snap to gates and beams, like a real scan.
            let beam = (dy.atan2(dx) * 180.0 / std::f32::consts::PI).round().to_radians();
            let gate = (r * 130.0).round() / 130.0;
            f(0.5 + beam.cos() * gate / 1.778, 0.5 + beam.sin() * gate).map(|c| (c, 0.95))
        });
    }

    /// Nested risk areas: the colour of the highest level the pattern reaches.
    fn levels(&mut self, levels: &[(f32, Rgb)], pattern: fn(f32, f32) -> f32) {
        self.shade(|u, v| {
            let p = pattern(u, v);
            levels.iter().rev().find(|(at, _)| p >= *at).map(|(_, c)| (*c, 0.82))
        });
    }

    fn outlines(&mut self, light: bool) {
        let ink: Rgb = if light { [20, 26, 36] } else { [235, 240, 248] };
        let local = self.view.span < 15.0;
        let sets: [(&Vec<Vec<(f64, f64)>>, f32, f32); 2] = [(&self.shapes.counties, 1.0, if local { 0.30 } else { 0.0 }), (&self.shapes.states, if local { 2.6 } else { 1.6 }, 0.85)];
        for (rings, width, alpha) in sets {
            if alpha <= 0.0 {
                continue;
            }
            for ring in rings {
                let points: Vec<(f32, f32)> = ring.iter().map(|p| self.view.at(*p)).collect();
                if points.iter().all(|(x, y)| *x < -40.0 || *x > W as f32 + 40.0 || *y < -40.0 || *y > H as f32 + 40.0) {
                    continue;
                }
                if let Some(path) = line(&points, true) {
                    self.pm.stroke_path(&path, &solid(ink, alpha), &pen(width), Transform::identity(), None);
                }
            }
        }
    }

    fn poly(&mut self, points: &[(f32, f32)], fill: Option<(Rgb, f32)>, edge: Option<(Rgb, f32)>) {
        let points: Vec<(f32, f32)> = points.iter().map(|(u, v)| (u * W as f32, v * H as f32)).collect();
        let Some(path) = line(&points, true) else { return };
        if let Some((c, a)) = fill {
            self.pm.fill_path(&path, &solid(c, a), FillRule::Winding, Transform::identity(), None);
        }
        if let Some((c, w)) = edge {
            self.pm.stroke_path(&path, &solid(c, 1.0), &pen(w), Transform::identity(), None);
        }
    }

    fn path(&mut self, points: &[(f32, f32)], c: Rgb, width: f32, a: f32) {
        let points: Vec<(f32, f32)> = points.iter().map(|(u, v)| (u * W as f32, v * H as f32)).collect();
        if let Some(path) = line(&points, false) {
            self.pm.stroke_path(&path, &solid(c, a), &pen(width), Transform::identity(), None);
        }
    }

    fn dot(&mut self, (u, v): (f32, f32), r: f32, fill: Option<(Rgb, f32)>, edge: Option<(Rgb, f32)>) {
        let Some(path) = PathBuilder::from_circle(u * W as f32, v * H as f32, r) else { return };
        if let Some((c, a)) = fill {
            self.pm.fill_path(&path, &solid(c, a), FillRule::Winding, Transform::identity(), None);
        }
        if let Some((c, w)) = edge {
            self.pm.stroke_path(&path, &solid(c, 1.0), &pen(w), Transform::identity(), None);
        }
    }

    fn arrow(&mut self, from: (f32, f32), to: (f32, f32), c: Rgb, width: f32) {
        self.path(&[from, to], c, width, 1.0);
        let (dx, dy) = ((to.0 - from.0) * W as f32, (to.1 - from.1) * H as f32);
        let a = dy.atan2(dx);
        let tip = |off: f32| (to.0 - (a + off).cos() * width * 3.4 / W as f32, to.1 - (a + off).sin() * width * 3.4 / H as f32);
        self.path(&[tip(0.6), to, tip(-0.6)], c, width, 1.0);
    }

    fn bolt(&mut self, (u, v): (f32, f32), size: f32, c: Rgb) {
        let p = [(0.1, -1.0), (-0.5, 0.12), (-0.05, 0.12), (-0.2, 1.0), (0.5, -0.22), (0.05, -0.22), (0.35, -1.0)];
        let points: Vec<(f32, f32)> = p.iter().map(|(x, y)| (u + x * size / W as f32, v + y * size / H as f32)).collect();
        self.poly(&points, Some((c, 1.0)), Some(([20, 20, 20], 1.5)));
    }

    fn label(&mut self, (u, v): (f32, f32), w: f32, h: f32, c: Rgb) {
        if let Some(r) = Rect::from_xywh(u * W as f32, v * H as f32, w, h) {
            self.pm.fill_rect(r, &solid(c, 0.95), Transform::identity(), None);
        }
        // Stand-in for words: two light bars.
        for (k, part) in [(0, 0.72), (1, 0.46)] {
            if let Some(r) = Rect::from_xywh(u * W as f32 + 8.0, v * H as f32 + h * (0.24 + 0.36 * k as f32), (w - 16.0) * part, h * 0.17) {
                self.pm.fill_rect(r, &solid([255, 255, 255], 0.95), Transform::identity(), None);
            }
        }
    }

    /// Whole counties filled by a pattern at their middle.
    fn counties(&mut self, f: impl Fn(f32, f32) -> Option<Rgb>) {
        for ring in &self.shapes.counties {
            let points: Vec<(f32, f32)> = ring.iter().map(|p| self.view.at(*p)).collect();
            let n = points.len().max(1) as f32;
            let (x, y) = points.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x / n, b + y / n));
            if x < -60.0 || y < -60.0 || x > W as f32 + 60.0 || y > H as f32 + 60.0 {
                continue;
            }
            if let (Some(c), Some(path)) = (f(x / W as f32, y / H as f32), line(&points, true)) {
                self.pm.fill_path(&path, &solid(c, 0.88), FillRule::Winding, Transform::identity(), None);
            }
        }
    }

    fn image(self) -> RgbaImage {
        let big = RgbaImage::from_raw(W, H, self.pm.take()).unwrap();
        image::imageops::resize(&big, W / 2, H / 2, FilterType::Lanczos3)
    }
}

const RED: Rgb = [235, 50, 50];
const WHITE: Rgb = [255, 255, 255];
const YELLOW: Rgb = [255, 225, 40];
const ORANGE: Rgb = [255, 140, 30];
const GREEN: Rgb = [60, 205, 110];
const BLUE: Rgb = [70, 150, 245];
const STORMS: [(f32, f32); 4] = [(0.30, 0.66), (0.46, 0.44), (0.62, 0.62), (0.76, 0.32)];
const OUTLOOK: &[(f32, Rgb)] = &[(0.16, [193, 232, 193]), (0.34, [102, 163, 102]), (0.52, [255, 224, 102]), (0.70, [255, 163, 102]), (0.86, [224, 102, 102])];

/// A risk area stretched from south-west to north-east, like a real outlook along a front.
fn risk(u: f32, v: f32) -> f32 {
    let (u, v) = warp(u, v, 5.0, 0.34);
    let (x, y) = ((u - 0.60) * 1.778, v - 0.57);
    let (along, across) = (x * 0.80 - y * 0.60, x * 0.60 + y * 0.80);
    (-(along / 0.52).powi(2) - (across / 0.25).powi(2)).exp()
}

fn velocity(u: f32, v: f32) -> Option<Rgb> {
    if echo(u, v) < 8.0 {
        return None;
    }
    // Wind from the south-west, with a tight couplet.
    let broad = ((u - 0.5) * 1.2 - (v - 0.5) * 0.9) * 34.0;
    let (dx, dy) = ((u - 0.565) * 1.778, v - 0.44);
    let twist = 46.0 * (-(dx * dx + dy * dy) / 0.0030).exp() * (dx / 0.03).clamp(-1.0, 1.0);
    dualpol::velocity_color(broad + twist)
}

fn draw(pick: Pick, shapes: &Shapes) -> RgbaImage {
    let view = match pick {
        Pick::Outlook(..) | Pick::Satellite(_) | Pick::Flag(Flag::Drought | Flag::Quakes | Flag::TornadoHistory) => NATION,
        Pick::Flag(Flag::Tropical) => GULF,
        _ => LOCAL,
    };
    let mut k = Canvas::new(shapes, view);
    let dim = |k: &mut Canvas| k.radar(0.45);
    match pick {
        Pick::Field(DataField::PrecipType) => {
            k.precip(|rate, kind| (rate > 0.004).then(|| grid::field_rgba(DataField::PrecipType, match kind { PrecipKind::Rain => 1.0, PrecipKind::Mix => 2.0, PrecipKind::Snow => 3.0 }, 0.92)).flatten());
            k.outlines(false);
        }
        Pick::Field(f) => {
            k.field(f);
            k.outlines(matches!(f, DataField::Pressure | DataField::Humidity | DataField::SnowRatio | DataField::HighTemp | DataField::Temperature | DataField::FeelsLike | DataField::LowTemp | DataField::TempChange | DataField::DewPoint));
            if f == DataField::Pressure {
                for i in 0..6 {
                    let base = 0.12 + i as f32 * 0.17;
                    let points: Vec<(f32, f32)> = (0..=40).map(|s| { let u = s as f32 / 40.0; (u, base + 0.07 * (u * 5.0 + 0.6).sin()) }).collect();
                    k.path(&points, WHITE, 2.5, 0.9);
                }
            }
        }
        Pick::Noaa(Product::Precipitation) => {
            k.precip(|rate, kind| grid::precip_rgba(rate, kind, 0.95));
            k.outlines(false);
        }
        Pick::Noaa(Product::PrecipitationRate) => {
            k.shade(|u, v| twc::rain(12.0 + 48.0 * (blobs(u, v) - 0.2)).filter(|_| blobs(u, v) > 0.25).map(|c| (c, 0.92)));
            k.outlines(false);
        }
        Pick::Noaa(_) => {
            k.shade(|u, v| twc::rain(echo(1.0 - u * 0.9, v)).map(|c| (c, 0.92)));
            k.outlines(false);
        }
        Pick::Radar => {
            k.radar(0.95);
            k.outlines(false);
        }
        Pick::FutureRadar => {
            k.radar(0.95);
            k.outlines(false);
            for i in 0..3 {
                let u = 0.70 + i as f32 * 0.07;
                k.path(&[(u, 0.40), (u + 0.05, 0.5), (u, 0.60)], WHITE, 9.0, 0.95 - i as f32 * 0.2);
            }
        }
        Pick::Site(p) => {
            match p {
                SiteProduct::Velocity => k.disc(velocity),
                SiteProduct::StormRelative => k.disc(|u, v| velocity(u, v + 0.02)),
                SiteProduct::Correlation => k.disc(|u, v| (echo(u, v) > 8.0).then(|| dualpol::cc_color(0.985 - 0.5 * bump(u, v, 0.57, 0.46, 0.07) - 0.12 * cloud(u * 9.0, v * 9.0).powi(3))).flatten()),
                SiteProduct::DiffReflectivity => k.disc(|u, v| (echo(u, v) > 8.0).then(|| dualpol::zdr_color((echo(u, v) - 12.0) / 10.0)).flatten()),
                SiteProduct::EchoTops => k.disc(|u, v| (echo(u, v) > 8.0).then(|| grid::field_rgba(DataField::FreezingLevel, echo(u, v) * 240.0, 1.0).map(|c| [c[0], c[1], c[2]])).flatten()),
                SiteProduct::SuperRes => k.disc(|u, v| twc::rain(echo(u, v))),
                SiteProduct::Reflectivity => k.disc(|u, v| dualpol::dbz_color(echo(u, v))),
            }
            k.outlines(false);
            k.dot((0.5, 0.5), 6.0, Some((WHITE, 1.0)), Some(([20, 20, 20], 2.0)));
        }
        Pick::TwoUp => {
            k.shade(|u, v| if u < 0.5 { twc::rain(echo(u * 1.0 + 0.2, v)).map(|c| (c, 0.95)) } else { velocity(u - 0.15, v).map(|c| (c, 0.95)) });
            k.outlines(false);
            k.path(&[(0.5, 0.0), (0.5, 1.0)], WHITE, 6.0, 1.0);
        }
        Pick::Totals(_) => {
            k.shade(|u, v| grid::field_rgba(DataField::RainTotal, (blobs(u, v) - 0.08) * 5.5, 0.92).map(|c| ([c[0], c[1], c[2]], 0.92)));
            k.outlines(false);
        }
        Pick::Satellite(ch) => {
            let swirl = |u: f32, v: f32| {
                let (dx, dy) = (u - 0.58, v - 0.45);
                let r = (dx * dx * 3.16 + dy * dy).sqrt();
                let turn = 2.6 / (r * 3.0 + 0.7);
                let (s, c) = turn.sin_cos();
                let (x, y) = (dx * c - dy * s, dx * s + dy * c);
                ((cloud(x * 5.0 + 3.0, y * 4.0 + 5.0) - 0.36) * 2.6 - r * 0.25).clamp(0.0, 1.0)
            };
            k.shade(|u, v| {
                let d = swirl(u, v);
                let g = (d * 255.0) as u8;
                Some(match ch {
                    SatChannel::Visible => {
                        let ground = 0.75 + 0.35 * cloud(u * 12.0, v * 9.0);
                        let mix = |a: f32, b: f32| (a * ground * (1.0 - d) + b * d) as u8;
                        ([mix(58.0, 250.0), mix(66.0, 250.0), mix(48.0, 252.0)], 1.0)
                    }
                    SatChannel::Infrared => ([g, g, (g as u16 + 12).min(255) as u8], 1.0),
                    SatChannel::CleanIr => (if d > 0.86 { [225, 50, 40] } else if d > 0.74 { [245, 200, 50] } else if d > 0.62 { [60, 190, 120] } else if d > 0.50 { [60, 130, 225] } else { [(g as f32 * 1.2) as u8, (g as f32 * 1.2) as u8, (g as f32 * 1.2) as u8] }, 1.0),
                    SatChannel::WaterVapor => (if d < 0.18 { [150, 92, 34] } else { grid::ramp(&[(0.18, [40, 44, 66]), (0.5, [96, 130, 190]), (0.8, [225, 238, 250]), (1.0, [60, 190, 130])], d) }, 1.0),
                })
            });
            k.outlines(false);
        }
        Pick::Outlook(0, "ero") => {
            k.levels(&[(0.22, [70, 170, 70]), (0.50, [250, 240, 80]), (0.78, [230, 60, 60])], |u, v| risk(1.0 - u * 0.9, v + 0.04));
            k.outlines(false);
        }
        Pick::Outlook(0, _) => {
            k.levels(&[(0.25, [255, 190, 110]), (0.60, [235, 60, 50])], |u, v| { let (u, v) = warp(u, v, 19.0, 0.36); bump(u, v, 0.40, 0.55, 0.32) });
            k.outlines(false);
        }
        Pick::Outlook(_, "tornado") => {
            k.levels(&[(0.28, [0, 139, 0]), (0.50, [139, 71, 38]), (0.70, [255, 200, 0]), (0.86, [255, 0, 0])], risk);
            k.outlines(false);
        }
        Pick::Outlook(_, "wind") => {
            k.levels(&[(0.24, [139, 71, 38]), (0.50, [255, 200, 0]), (0.74, [255, 0, 0])], |u, v| risk(u + 0.06, v + 0.05));
            k.outlines(false);
        }
        Pick::Outlook(_, "hail") => {
            k.levels(&[(0.28, [139, 71, 38]), (0.58, [255, 200, 0])], |u, v| risk(u + 0.16, v));
            k.outlines(false);
        }
        Pick::Outlook(_, "significant") => {
            k.levels(&[(0.34, [255, 200, 0])], risk);
            k.shade(|u, v| (risk(u, v) > 0.60 && ((u * W as f32 + v * H as f32) as i32).rem_euclid(14) < 5).then_some(([20, 20, 20], 0.9)));
            k.outlines(false);
        }
        Pick::Outlook(..) => {
            k.levels(OUTLOOK, risk);
            k.outlines(false);
        }
        Pick::Chance(_) => {
            k.shade(|u, v| grid::field_rgba(DataField::SnowChance, (1.0 - slope(u, v)) * 118.0, 0.92).map(|c| ([c[0], c[1], c[2]], 0.92)));
            k.outlines(false);
        }
        Pick::Rings => {
            k.outlines(false);
            for r in [52.0, 100.0, 150.0] {
                k.dot((0.5, 0.5), r, None, Some((BLUE, 4.0)));
            }
            k.dot((0.5, 0.5), 9.0, Some((WHITE, 1.0)), Some((BLUE, 4.0)));
        }
        Pick::StormTrack => {
            dim(&mut k);
            k.outlines(false);
            k.poly(&[(0.22, 0.72), (0.80, 0.14), (0.90, 0.46)], Some((RED, 0.38)), Some((RED, 4.0)));
            k.path(&[(0.22, 0.72), (0.85, 0.30)], WHITE, 4.0, 1.0);
            for t in [0.35f32, 0.62, 0.88] {
                k.dot((0.22 + 0.63 * t, 0.72 - 0.42 * t), 9.0, Some((WHITE, 1.0)), Some((RED, 4.0)));
            }
        }
        Pick::Basemap(b) => {
            let terrain = b == Basemap::Terrain;
            k.shade(|u, v| {
                let h = cloud(u * 7.0, v * 5.0);
                let lit = (0.5 + (h - cloud(u * 7.0 + 0.05, v * 5.0 + 0.05)) * 7.0).clamp(0.15, 1.1);
                Some((if terrain {
                    let c = grid::ramp(&[(0.25, [134, 160, 120]), (0.5, [190, 190, 150]), (0.75, [168, 140, 110])], h);
                    c.map(|x| (x as f32 * (0.55 + 0.6 * lit)).min(255.0) as u8)
                } else {
                    // Fields, woods and a river.
                    let field = hash((u * 46.0) as i32, (v * 26.0) as i32);
                    let river = (v - 0.72 - 0.10 * (u * 8.0).sin()).abs() < 0.012;
                    if river { [38, 62, 78] } else if h > 0.56 { [36, 58, 34] } else { [(70.0 + 50.0 * field) as u8, (84.0 + 36.0 * field) as u8, (48.0 + 22.0 * field) as u8] }
                }, 1.0))
            });
            k.outlines(terrain);
        }
        Pick::Flag(flag) => flag_picture(flag, &mut k),
    }
    k.image()
}

fn flag_picture(flag: Flag, k: &mut Canvas) {
    match flag {
        Flag::Warnings => {
            k.radar(0.35);
            k.outlines(false);
            k.poly(&[(0.16, 0.34), (0.40, 0.20), (0.54, 0.52), (0.26, 0.70)], Some(([255, 165, 0], 0.40)), Some(([255, 165, 0], 5.0)));
            k.poly(&[(0.46, 0.42), (0.66, 0.28), (0.74, 0.50), (0.54, 0.62)], Some(([255, 0, 0], 0.48)), Some(([255, 0, 0], 5.0)));
            k.poly(&[(0.60, 0.70), (0.84, 0.60), (0.90, 0.84), (0.66, 0.92)], Some(([0, 230, 0], 0.36)), Some(([0, 230, 0], 5.0)));
        }
        Flag::Lightning => {
            k.radar(0.35);
            k.outlines(false);
            for (i, p) in [(0.28, 0.56), (0.42, 0.34), (0.52, 0.66), (0.62, 0.42), (0.74, 0.60), (0.80, 0.28)].into_iter().enumerate() {
                k.bolt(p, if i % 2 == 0 { 34.0 } else { 26.0 }, if i < 2 { WHITE } else { YELLOW });
            }
        }
        Flag::LightningDensity => {
            k.shade(|u, v| {
                let (cu, cv) = (((u * 24.0).floor() + 0.5) / 24.0, ((v * 13.5).floor() + 0.5) / 13.5);
                let p = blobs(cu, cv);
                (p > 0.28).then(|| (grid::ramp(&[(0.28, [120, 90, 20]), (0.55, [255, 200, 40]), (0.9, [255, 255, 255])], p), 0.9))
            });
            k.outlines(false);
        }
        Flag::StormIcons | Flag::StormPaths => {
            k.radar(0.40);
            k.outlines(false);
            for (i, p) in STORMS.into_iter().enumerate() {
                let c = [RED, ORANGE, YELLOW, ORANGE][i];
                if flag == Flag::StormPaths {
                    k.arrow(p, (p.0 + 0.16, p.1 - 0.17), WHITE, 6.0);
                    k.dot(p, 10.0, Some((c, 1.0)), Some((WHITE, 3.0)));
                } else {
                    k.dot(p, 25.0, Some(([24, 30, 42], 0.95)), Some((c, 5.0)));
                    k.bolt(p, 17.0, c);
                }
            }
        }
        Flag::StormTracks => {
            k.radar(0.35);
            k.outlines(false);
            for (i, (u, v)) in STORMS.into_iter().enumerate() {
                let c = [RED, ORANGE, YELLOW, GREEN][i];
                let trail: Vec<(f32, f32)> = (0..7).map(|s| { let t = s as f32 / 6.0; (u - 0.22 * (1.0 - t), v + 0.20 * (1.0 - t) + 0.02 * (t * 9.0).sin()) }).collect();
                k.path(&trail, c, 5.0, 0.95);
                for p in &trail[..6] {
                    k.dot(*p, 5.0, Some((WHITE, 1.0)), None);
                }
                k.dot((u, v), 11.0, Some((c, 1.0)), Some((WHITE, 3.0)));
            }
        }
        Flag::SquallLines => {
            k.radar(0.9);
            k.outlines(false);
            k.path(&(0..=20).map(|i| { let v = 0.10 + 0.80 * i as f32 / 20.0; (0.645 - 0.55 * (v - 0.5).powi(2), v) }).collect::<Vec<_>>(), WHITE, 7.0, 1.0);
            k.arrow((0.68, 0.5), (0.84, 0.46), WHITE, 7.0);
        }
        Flag::Nowcast => {
            k.radar(0.40);
            k.outlines(false);
            for (i, (a, c)) in [(0.62, YELLOW), (0.42, ORANGE), (0.22, RED)].into_iter().enumerate() {
                let w = 0.24 * a;
                k.poly(&[(0.24, 0.66), (0.24 + a * 0.92 - w * 0.4, 0.66 - a * 0.62 - w), (0.24 + a * 0.92 + w * 0.6, 0.66 - a * 0.62 + w)], Some((c, 0.34 + 0.08 * i as f32)), Some((c, 3.0)));
            }
            k.dot((0.24, 0.66), 11.0, Some((RED, 1.0)), Some((WHITE, 3.0)));
        }
        Flag::Reports => {
            k.outlines(false);
            for i in 0..22 {
                let p = (0.12 + 0.76 * hash(i, 3), 0.14 + 0.72 * hash(i, 9));
                k.dot(p, 9.0, Some(([GREEN, BLUE, RED][(i % 5 / 2) as usize], 1.0)), Some((WHITE, 2.0)));
            }
        }
        Flag::Discussions => {
            k.radar(0.35);
            k.outlines(false);
            k.poly(&[(0.20, 0.62), (0.28, 0.28), (0.58, 0.18), (0.82, 0.36), (0.74, 0.72), (0.44, 0.84)], Some((BLUE, 0.28)), Some((BLUE, 7.0)));
        }
        Flag::TornadoHistory => {
            k.outlines(false);
            for i in 0..150 {
                let (u, v) = (0.36 + 0.42 * hash(i, 21), 0.24 + 0.56 * hash(i, 33));
                let l = 0.008 + 0.05 * hash(i, 5).powi(3);
                let c = [[120, 200, 255], GREEN, YELLOW, ORANGE, RED][(hash(i, 8).powi(2) * 5.0) as usize % 5];
                k.path(&[(u, v), (u + l, v - l)], c, 3.0, 0.95);
            }
        }
        Flag::Damage => {
            k.outlines(false);
            k.path(&[(0.20, 0.74), (0.48, 0.54), (0.80, 0.26)], RED, 13.0, 0.85);
            for i in 0..14 {
                let t = i as f32 / 13.0;
                let off = (hash(i, 2) - 0.5) * 0.26;
                k.dot((0.20 + 0.60 * t, 0.74 - 0.48 * t + off), 6.0 + 9.0 * hash(i, 7), Some((ORANGE, 0.9)), Some((WHITE, 2.0)));
            }
        }
        Flag::WindFlow => {
            let angle = |u: f32, v: f32| -0.5 + 0.9 * (v * 3.2 + u * 1.5).sin();
            k.outlines(false);
            for i in 0..300 {
                let (mut u, mut v) = (hash(i, 1) * 1.1 - 0.05, hash(i, 2) * 1.1 - 0.05);
                let c = grid::field_rgba(DataField::WindSpeed, 6.0 + 40.0 * band(u, v), 1.0).unwrap_or([255; 4]);
                let mut trail = vec![(u, v)];
                for _ in 0..9 {
                    let a = angle(u, v);
                    u += a.cos() * 0.009;
                    v += a.sin() * 0.016;
                    trail.push((u, v));
                }
                k.path(&trail, [c[0], c[1], c[2]], 3.2, 0.9);
            }
        }
        Flag::SnowBand => {
            k.field(DataField::SnowRate);
            k.outlines(false);
            k.arrow((0.16, 0.58), (0.86, 0.32), WHITE, 8.0);
        }
        Flag::Rivers | Flag::FloodMap => {
            k.outlines(false);
            if flag == Flag::FloodMap {
                k.poly(&[(0.18, 0.52), (0.46, 0.34), (0.82, 0.40), (0.88, 0.74), (0.50, 0.86), (0.22, 0.80)], Some((GREEN, 0.28)), Some((GREEN, 5.0)));
            }
            let main: Vec<(f32, f32)> = (0..=40).map(|i| { let u = i as f32 / 40.0; (u, 0.66 + 0.08 * (u * 9.0).sin() - 0.12 * u) }).collect();
            let branch: Vec<(f32, f32)> = (0..=20).map(|i| { let t = i as f32 / 20.0; (0.36 + 0.08 * t + 0.02 * (t * 14.0).sin(), t * 0.62) }).collect();
            let width = if flag == Flag::FloodMap { 16.0 } else { 7.0 };
            k.path(&main, BLUE, width, 0.95);
            k.path(&branch, BLUE, width * 0.7, 0.95);
            for (i, at) in [3usize, 11, 18, 26, 35].into_iter().enumerate() {
                k.dot(main[at], 12.0, Some(([GREEN, YELLOW, RED, ORANGE, GREEN][i], 1.0)), Some((WHITE, 3.0)));
            }
            k.dot(branch[8], 12.0, Some((ORANGE, 1.0)), Some((WHITE, 3.0)));
        }
        Flag::UrbanFlood => {
            k.outlines(false);
            for i in 0..16 {
                let p = (0.10 + 0.80 * hash(i, 41), 0.12 + 0.76 * hash(i, 57));
                let r = 10.0 + 26.0 * hash(i, 12);
                k.dot(p, r, Some((if hash(i, 3) > 0.6 { RED } else { BLUE }, 0.55)), Some((WHITE, 2.0)));
            }
        }
        Flag::Airports => {
            k.outlines(false);
            for (i, p) in [(0.20, 0.30), (0.44, 0.22), (0.72, 0.28), (0.30, 0.64), (0.56, 0.56), (0.82, 0.68)].into_iter().enumerate() {
                let a = -0.9 - 0.25 * i as f32;
                let tip = (p.0 + a.cos() * 0.085, p.1 + a.sin() * 0.15);
                k.path(&[p, tip], WHITE, 4.0, 1.0);
                k.path(&[tip, (tip.0 + 0.030, tip.1 + 0.030)], WHITE, 4.0, 1.0);
                k.dot(p, 13.0, Some(([GREEN, GREEN, BLUE, GREEN, RED, GREEN][i], 1.0)), Some((WHITE, 3.0)));
            }
        }
        Flag::Roads | Flag::Traffic => {
            k.outlines(false);
            let roads: [Vec<(f32, f32)>; 3] = [
                vec![(0.0, 0.40), (0.30, 0.46), (0.60, 0.40), (1.0, 0.50)],
                vec![(0.46, 0.0), (0.50, 0.40), (0.44, 0.72), (0.48, 1.0)],
                vec![(0.0, 0.88), (0.30, 0.70), (0.72, 0.62), (1.0, 0.22)],
            ];
            for r in &roads {
                k.path(r, [40, 46, 58], 13.0, 1.0);
                k.path(r, if flag == Flag::Traffic { GREEN } else { [190, 196, 206] }, 7.0, 1.0);
            }
            if flag == Flag::Traffic {
                k.path(&[(0.30, 0.46), (0.60, 0.40)], RED, 8.0, 1.0);
                k.path(&[(0.50, 0.40), (0.44, 0.72)], YELLOW, 8.0, 1.0);
                k.path(&[(0.72, 0.62), (0.86, 0.42)], ORANGE, 8.0, 1.0);
            }
            for (u, v) in [(0.22, 0.44), (0.49, 0.30), (0.62, 0.65)] {
                k.poly(&[(u, v - 0.10), (u + 0.052, v), (u, v + 0.10), (u - 0.052, v)], Some((ORANGE, 1.0)), Some((WHITE, 3.0)));
            }
        }
        Flag::Outages => {
            k.counties(|u, v| {
                let p = blobs(u, v) + 0.2 * (hash((u * 90.0) as i32, (v * 90.0) as i32) - 0.5);
                (p > 0.18).then(|| grid::ramp(&[(0.18, [84, 70, 40]), (0.45, [235, 180, 50]), (0.7, [235, 100, 40]), (0.95, [190, 25, 45])], p))
            });
            k.outlines(false);
        }
        Flag::Impacts => {
            k.field(DataField::SnowTotal);
            k.outlines(false);
            for (p, c) in [((0.10, 0.16), BLUE), ((0.56, 0.44), RED), ((0.20, 0.70), ORANGE)] {
                k.label(p, 180.0, 56.0, c);
            }
        }
        Flag::Tropical => {
            k.shade(|_, _| Some(([16, 40, 66], 1.0)));
            for ring in &k.shapes.states.clone() {
                let points: Vec<(f32, f32)> = ring.iter().map(|p| { let (x, y) = k.view.at(*p); (x / W as f32, y / H as f32) }).collect();
                k.poly(&points, Some(([44, 52, 64], 1.0)), None);
            }
            k.outlines(false);
            k.poly(&[(0.28, 0.86), (0.30, 0.58), (0.40, 0.28), (0.56, 0.06), (0.80, 0.16), (0.66, 0.44), (0.44, 0.80)], Some((WHITE, 0.34)), Some((WHITE, 4.0)));
            k.path(&[(0.32, 0.80), (0.42, 0.50), (0.66, 0.14)], [20, 20, 20], 4.0, 1.0);
            for p in [(0.42, 0.50), (0.53, 0.33), (0.66, 0.14)] {
                k.dot(p, 9.0, Some((ORANGE, 1.0)), Some(([20, 20, 20], 2.0)));
            }
            // The hurricane symbol: a disc with two arms.
            k.path(&[(0.375, 0.80), (0.368, 0.66), (0.32, 0.60)], RED, 13.0, 1.0);
            k.path(&[(0.265, 0.80), (0.272, 0.94), (0.32, 1.0)], RED, 13.0, 1.0);
            k.dot((0.32, 0.80), 33.0, Some((RED, 1.0)), None);
            k.dot((0.32, 0.80), 13.0, Some((WHITE, 1.0)), None);
        }
        Flag::Wildfires => {
            k.outlines(false);
            for (u, v, s) in [(0.30f32, 0.38f32, 0.11f32), (0.66, 0.58, 0.15), (0.80, 0.24, 0.07)] {
                let ring: Vec<(f32, f32)> = (0..18).map(|i| { let a = i as f32 * 0.349; let r = s * (0.75 + 0.5 * hash(i, (u * 100.0) as i32)); (u + a.cos() * r * 0.7, v + a.sin() * r * 1.1) }).collect();
                k.poly(&ring, Some((RED, 0.55)), Some((ORANGE, 5.0)));
                k.dot((u, v), 9.0, Some((YELLOW, 1.0)), None);
            }
        }
        Flag::Drought => {
            let levels: Vec<(f32, Rgb)> = (0..5u8).map(|i| { let (r, g, b) = crate::map::extras::drought_rgb(i); (0.24 + 0.15 * i as f32, [r, g, b]) }).collect();
            k.levels(&levels, |u, v| {
                let (u, v) = warp(u, v, 27.0, 0.36);
                (bump(u, v, 0.28, 0.50, 0.40) + 0.5 * bump(u, v, 0.62, 0.36, 0.2) + (cloud(u * 7.0, v * 5.0) - 0.5) * 0.3).clamp(0.0, 1.0)
            });
            k.outlines(false);
        }
        Flag::Quakes => {
            k.outlines(false);
            for i in 0..26 {
                let west = hash(i, 4) < 0.7;
                let p = if west { (0.05 + 0.16 * hash(i, 6), 0.16 + 0.60 * hash(i, 8)) } else { (0.46 + 0.22 * hash(i, 6), 0.40 + 0.24 * hash(i, 8)) };
                let r = 5.0 + 24.0 * hash(i, 11).powi(3);
                let c = if hash(i, 14) > 0.7 { RED } else if hash(i, 14) > 0.35 { ORANGE } else { YELLOW };
                k.dot(p, r, Some((c, 0.55)), Some((c, 3.0)));
            }
        }
    }
}

#[test]
#[ignore]
fn make_layer_pictures() {
    let shapes = load();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = root.join("assets/layers");
    std::fs::create_dir_all(&dir).unwrap();
    let mut list = String::from("//! The sample pictures of the Map layers panel. Written by `make_layer_pictures`\n//! (layer_pictures_make.rs); don't edit by hand.\n\nconst PICTURES: &[(&str, &[u8])] = &[\n");
    let mut sheet = RgbaImage::new(10 * 160, (tiles().len() as u32).div_ceil(10) * 92);
    for (i, t) in tiles().iter().enumerate() {
        let picture = draw(t.picks[0].1, &shapes);
        let rgb = image::DynamicImage::ImageRgba8(picture.clone()).to_rgb8();
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 86).encode_image(&rgb).unwrap();
        std::fs::write(dir.join(format!("{}.jpg", t.key)), &bytes).unwrap();
        list.push_str(&format!("    (\"{0}\", include_bytes!(\"../../assets/layers/{0}.jpg\")),\n", t.key));
        let small = image::imageops::resize(&picture, 156, 88, FilterType::Triangle);
        image::imageops::overlay(&mut sheet, &small, (i as i64 % 10) * 160, (i as i64 / 10) * 92);
    }
    list.push_str("];\n\npub fn get(key: &str) -> Option<&'static [u8]> {\n    PICTURES.iter().find(|(k, _)| *k == key).map(|(_, bytes)| *bytes)\n}\n");
    std::fs::write(root.join("src/ui/layer_pictures.rs"), list).unwrap();
    if let Ok(path) = std::env::var("CWX_SHEET") {
        sheet.save(path).unwrap();
    }
    println!("{} pictures", tiles().len());
}
