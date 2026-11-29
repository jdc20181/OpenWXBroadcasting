//! Line-up test pattern for Program: SMPTE-style 75% colour bars with a reverse-bar row and a
//! PLUGE strip, plus a caption naming the 1 kHz / -20 dBFS tone that plays with it.
use super::model::{Fill, GraphicDoc, Layer};
use super::text::{Align, Weight};

pub const NAME: &str = "Test pattern (bars and tone)";

pub fn doc() -> GraphicDoc {
    let (w, h) = (crate::config::FRAME_W as f32, crate::config::FRAME_H as f32);
    let mut d = GraphicDoc::new(NAME, "Station, branding and show", Some(Fill::solid("#000000")));
    d.duration = 0.;
    // Top two thirds: 75% white, yellow, cyan, green, magenta, red, blue.
    const BARS: [&str; 7] = ["#BFBFBF", "#BFBF00", "#00BFBF", "#00BF00", "#BF00BF", "#BF0000", "#0000BF"];
    let bw = w / 7.;
    let top = h * 0.67;
    for (i, c) in BARS.iter().enumerate() {
        d.layers.push(Layer::rect(&format!("Bar {}", i + 1), i as f32 * bw, 0., bw + 1., top, Fill::solid(c), 0.));
    }
    // Reverse bars: blue, black, magenta, black, cyan, black, 75% white.
    const REVERSE: [&str; 7] = ["#0000BF", "#131313", "#BF00BF", "#131313", "#00BFBF", "#131313", "#BFBFBF"];
    let mid = h * 0.08;
    for (i, c) in REVERSE.iter().enumerate() {
        d.layers.push(Layer::rect(&format!("Reverse bar {}", i + 1), i as f32 * bw, top, bw + 1., mid, Fill::solid(c), 0.));
    }
    // Bottom: -I, 100% white, +Q, black, then the PLUGE (super-black, black, slightly above black).
    let y = top + mid;
    let bh = h - y;
    let bottom: [(&str, f32); 7] = [("#00214C", 1.25), ("#FFFFFF", 1.25), ("#32006A", 1.25), ("#131313", 1.25), ("#090909", 0.33), ("#131313", 0.34), ("#1D1D1D", 0.33)];
    let mut x = 0.;
    for (i, (c, units)) in bottom.iter().enumerate() {
        let ww = units * bw;
        d.layers.push(Layer::rect(&format!("Lower block {}", i + 1), x, y, ww + 1., bh, Fill::solid(c), 0.));
        x += ww;
    }
    d.layers.push(Layer::rect("Caption plate", w * 0.5 - 420., top * 0.5 - 60., 840., 120., Fill::solid("#000000C0"), 12.));
    d.layers.push(Layer::text("Caption", w * 0.5 - 400., top * 0.5 - 52., 800., 60., "{{station}} • LINE-UP TEST", "$display", 44., Weight::Bold, "#FFFFFF", Align::Center));
    d.layers.push(Layer::text("Tone note", w * 0.5 - 400., top * 0.5 + 6., 800., 44., "Tone: 1 kHz at -20 dBFS • {{time}}", "$display", 30., Weight::SemiBold, "#D2DFEA", Align::Center));
    d
}

#[cfg(test)]
mod tests {
    #[test]
    fn pattern_fills_the_frame() {
        let d = super::doc();
        assert_eq!(d.name, super::NAME);
        let (w, h) = (crate::config::FRAME_W as f32, crate::config::FRAME_H as f32);
        let bars: f32 = d.layers.iter().filter(|l| l.name.starts_with("Bar ")).map(|l| l.w - 1.).sum();
        assert!((bars - w).abs() < 1.);
        assert!(d.layers.iter().all(|l| l.x >= -0.5 && l.y >= -0.5 && l.x + l.w <= w + 1.5 && l.y + l.h <= h + 1.5));
    }
}
