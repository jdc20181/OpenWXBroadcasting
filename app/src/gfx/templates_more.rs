//! Holiday forecast cards, the Weather Aware Day card and the county risk-map graphics (child
//! module of `templates`, sharing its layout helpers).

use super::*;
use crate::gfx::holidays;

/// Decorative motif image at (x, y), `size` square.
fn motif(name: &str, color: &str, x: f32, y: f32, size: f32, rotation: f32, opacity: f32, delay: f32) -> Layer {
    let mut l = Layer::new(
        &format!("Motif {name}"),
        x,
        y,
        size,
        size,
        LayerKind::Image { media: format!("motif:{name}:{color}"), fit: crate::gfx::model::ImageFit::Contain },
    );
    l.rotation = rotation;
    l.opacity = opacity;
    l.with_anim(AnimKind::Zoom, delay, 0.6)
}

/// A holiday forecast card: the holiday's colours and motifs around a framed card with the
/// forecast for that day (icon, high, rain chance, conditions).
pub fn holiday(id: &str) -> Option<GraphicDoc> {
    let h = holidays::get(id)?;
    let b = |field: &str| format!("{{{{holiday.{id}.{field}}}}}");
    let mut doc = GraphicDoc::new(&format!("{} Forecast", h.name), "Holidays", Some(Fill::linear(h.bg.0, h.bg.1, 135.0)));
    // Motifs: two loose columns either side of the card, larger toward the bottom.
    let slots = [
        (90.0, 120.0, 150.0, -12.0, 0.9),
        (230.0, 420.0, 120.0, 10.0, 0.75),
        (70.0, 640.0, 210.0, -6.0, 0.95),
        (250.0, 840.0, 130.0, 14.0, 0.7),
        (1650.0, 110.0, 150.0, 12.0, 0.9),
        (1560.0, 400.0, 120.0, -10.0, 0.75),
        (1640.0, 620.0, 210.0, 6.0, 0.95),
        (1520.0, 850.0, 130.0, -14.0, 0.7),
    ];
    for (i, (x, y, size, rot, op)) in slots.iter().enumerate() {
        let (name, color) = h.motifs[i % h.motifs.len()];
        doc.layers.push(motif(name, color, *x, *y, *size, *rot, *op, 0.1 + i as f32 * 0.06));
    }
    // Framed card.
    let (cx, cy, cw, ch) = (420.0, 150.0, 1080.0, 780.0);
    doc.layers.push(Layer::rect("Card frame", cx - 14.0, cy - 14.0, cw + 28.0, ch + 28.0, Fill::linear(h.frame, h.frame, 0.0), 30.0).with_anim(AnimKind::Zoom, 0.0, 0.55));
    doc.layers.push(Layer::rect("Card", cx, cy, cw, ch, Fill::linear(h.card, "#05070D", 90.0), 22.0).with_anim(AnimKind::Zoom, 0.05, 0.55));
    doc.layers.push(Layer::rect("Card sheen", cx, cy, cw, 8.0, Fill::solid(h.frame), 0.0).with_anim(AnimKind::Grow, 0.3, 0.5));
    doc.layers.push(caps(shadowed(text("Holiday name", (cx + 40.0, cy + 40.0, cw - 80.0, 120.0), h.name, DISPLAY, 96.0, Weight::Black, h.accent, Align::Center)), 2.0).with_anim(AnimKind::Rise, 0.25, 0.5));
    doc.layers.push(text("Holiday date", (cx + 40.0, cy + 160.0, cw - 80.0, 50.0), &b("date"), BODY, 34.0, Weight::SemiBold, "#C9D2E0", Align::Center).with_anim(AnimKind::Fade, 0.35, 0.4));
    // Icon and rain chance on the left, the high on the right.
    doc.layers.push(Layer::icon("Holiday icon", cx + 90.0, cy + 240.0, 320.0, &b("icon"), &b("daypart")).with_anim(AnimKind::Elastic, 0.45, 0.8));
    doc.layers.push(caps(text("Rain chance", (cx + 60.0, cy + 560.0, 380.0, 60.0), &b("pop_line"), DISPLAY, 40.0, Weight::Bold, h.accent, Align::Center), 1.0).with_anim(AnimKind::Rise, 0.6, 0.4));
    doc.layers.push(caps(text("High label", (cx + 500.0, cy + 250.0, 520.0, 50.0), &b("hi_label"), DISPLAY, 40.0, Weight::Bold, "#C9D2E0", Align::Center), 4.0).with_anim(AnimKind::Fade, 0.5, 0.4));
    doc.layers.push(shadowed(text("High", (cx + 500.0, cy + 280.0, 520.0, 300.0), &b("hi"), DISPLAY, 280.0, Weight::Black, h.accent, Align::Center)).with_anim(AnimKind::Zoom, 0.55, 0.6));
    doc.layers.push(Layer::rect("Condition rule", cx + 80.0, cy + 640.0, cw - 160.0, 3.0, Fill::solid(h.frame), 0.0).with_anim(AnimKind::Grow, 0.65, 0.5));
    doc.layers.push(wrapped(caps(text("Condition", (cx + 60.0, cy + 660.0, cw - 120.0, 100.0), &b("condition"), DISPLAY, 54.0, Weight::Black, "#FFFFFF", Align::Center), 1.0)).with_anim(AnimKind::Rise, 0.7, 0.45));
    doc.layers.push(text("Station", (60.0, 1010.0, 900.0, 50.0), "{{station}}", BODY, 30.0, Weight::Bold, "#FFFFFF", Align::Left).with_anim(AnimKind::Fade, 0.8, 0.4));
    doc.layers.push(text("Source", (960.0, 1010.0, 900.0, 50.0), &b("source"), BODY, 26.0, Weight::Regular, "#C9D2E0", Align::Right).with_anim(AnimKind::Fade, 0.8, 0.4));
    doc.look = "modern".into();
    doc.duration = 8.0;
    Some(doc)
}

/// The designed holiday card for social posts: portrait (1080x1920, stories) or square
/// (1080x1080, feeds). Same theme, frame, motifs and NWS forecast values as [`holiday`].
pub fn holiday_shaped(id: &str, portrait: bool) -> Option<GraphicDoc> {
    let h = holidays::get(id)?;
    let b = |field: &str| format!("{{{{holiday.{id}.{field}}}}}");
    let mut doc = GraphicDoc::new(&format!("{} Forecast", h.name), "Holidays", Some(Fill::linear(h.bg.0, h.bg.1, 135.0)));
    doc.width = 1080;
    doc.height = if portrait { 1920 } else { 1080 };
    // Motifs around the card: above and below it on a portrait card, in the corners on a square.
    let slots: &[(f32, f32, f32, f32, f32)] = if portrait {
        &[
            (60.0, 50.0, 170.0, -12.0, 0.9),
            (850.0, 60.0, 170.0, 12.0, 0.9),
            (330.0, 120.0, 110.0, 8.0, 0.75),
            (640.0, 110.0, 110.0, -8.0, 0.75),
            (30.0, 1600.0, 150.0, 10.0, 0.85),
            (900.0, 1590.0, 150.0, -10.0, 0.85),
            (-20.0, 820.0, 130.0, -6.0, 0.7),
            (970.0, 1060.0, 130.0, 6.0, 0.7),
        ]
    } else {
        &[(10.0, 0.0, 120.0, -12.0, 0.85), (950.0, 0.0, 120.0, 12.0, 0.85), (0.0, 930.0, 130.0, 8.0, 0.85), (950.0, 930.0, 130.0, -8.0, 0.85)]
    };
    for (i, (x, y, size, rot, op)) in slots.iter().enumerate() {
        let (name, color) = h.motifs[i % h.motifs.len()];
        doc.layers.push(motif(name, color, *x, *y, *size, *rot, *op, 0.1 + i as f32 * 0.06));
    }
    let (cx, cy, cw, ch) = if portrait { (90.0, 300.0, 900.0, 1340.0) } else { (90.0, 110.0, 900.0, 800.0) };
    doc.layers.push(Layer::rect("Card frame", cx - 14.0, cy - 14.0, cw + 28.0, ch + 28.0, Fill::linear(h.frame, h.frame, 0.0), 30.0).with_anim(AnimKind::Zoom, 0.0, 0.55));
    doc.layers.push(Layer::rect("Card", cx, cy, cw, ch, Fill::linear(h.card, "#05070D", 90.0), 22.0).with_anim(AnimKind::Zoom, 0.05, 0.55));
    doc.layers.push(Layer::rect("Card sheen", cx, cy, cw, 8.0, Fill::solid(h.frame), 0.0).with_anim(AnimKind::Grow, 0.3, 0.5));
    if portrait {
        // One column: name, date, icon, rain chance, the high, then the conditions.
        doc.layers.push(wrapped(caps(shadowed(text("Holiday name", (cx + 40.0, cy + 40.0, cw - 80.0, 220.0), h.name, DISPLAY, 92.0, Weight::Black, h.accent, Align::Center)), 2.0)).with_anim(AnimKind::Rise, 0.25, 0.5));
        doc.layers.push(text("Holiday date", (cx + 40.0, cy + 270.0, cw - 80.0, 50.0), &b("date"), BODY, 36.0, Weight::SemiBold, "#C9D2E0", Align::Center).with_anim(AnimKind::Fade, 0.35, 0.4));
        doc.layers.push(Layer::icon("Holiday icon", cx + (cw - 340.0) / 2.0, cy + 340.0, 340.0, &b("icon"), &b("daypart")).with_anim(AnimKind::Elastic, 0.45, 0.8));
        doc.layers.push(caps(text("Rain chance", (cx + 40.0, cy + 690.0, cw - 80.0, 60.0), &b("pop_line"), DISPLAY, 44.0, Weight::Bold, h.accent, Align::Center), 1.0).with_anim(AnimKind::Rise, 0.6, 0.4));
        doc.layers.push(caps(text("High label", (cx + 40.0, cy + 770.0, cw - 80.0, 50.0), &b("hi_label"), DISPLAY, 40.0, Weight::Bold, "#C9D2E0", Align::Center), 4.0).with_anim(AnimKind::Fade, 0.5, 0.4));
        doc.layers.push(shadowed(text("High", (cx + 40.0, cy + 810.0, cw - 80.0, 300.0), &b("hi"), DISPLAY, 260.0, Weight::Black, h.accent, Align::Center)).with_anim(AnimKind::Zoom, 0.55, 0.6));
        doc.layers.push(Layer::rect("Condition rule", cx + 80.0, cy + 1140.0, cw - 160.0, 3.0, Fill::solid(h.frame), 0.0).with_anim(AnimKind::Grow, 0.65, 0.5));
        doc.layers.push(wrapped(caps(text("Condition", (cx + 40.0, cy + 1160.0, cw - 80.0, 150.0), &b("condition"), DISPLAY, 56.0, Weight::Black, "#FFFFFF", Align::Center), 1.0)).with_anim(AnimKind::Rise, 0.7, 0.45));
        doc.layers.push(text("Station", (60.0, 1760.0, 960.0, 50.0), "{{station}}", BODY, 34.0, Weight::Bold, "#FFFFFF", Align::Center).with_anim(AnimKind::Fade, 0.8, 0.4));
        doc.layers.push(wrapped(text("Source", (60.0, 1815.0, 960.0, 70.0), &b("source"), BODY, 26.0, Weight::Regular, "#C9D2E0", Align::Center)).with_anim(AnimKind::Fade, 0.8, 0.4));
    } else {
        // Name and date across the top, the icon and rain chance left, the high right.
        doc.layers.push(wrapped(caps(shadowed(text("Holiday name", (cx + 30.0, cy + 30.0, cw - 60.0, 150.0), h.name, DISPLAY, 64.0, Weight::Black, h.accent, Align::Center)), 2.0)).with_anim(AnimKind::Rise, 0.25, 0.5));
        doc.layers.push(text("Holiday date", (cx + 30.0, cy + 185.0, cw - 60.0, 44.0), &b("date"), BODY, 30.0, Weight::SemiBold, "#C9D2E0", Align::Center).with_anim(AnimKind::Fade, 0.35, 0.4));
        doc.layers.push(Layer::icon("Holiday icon", cx + 60.0, cy + 245.0, 260.0, &b("icon"), &b("daypart")).with_anim(AnimKind::Elastic, 0.45, 0.8));
        doc.layers.push(caps(text("Rain chance", (cx + 20.0, cy + 515.0, 340.0, 50.0), &b("pop_line"), DISPLAY, 34.0, Weight::Bold, h.accent, Align::Center), 1.0).with_anim(AnimKind::Rise, 0.6, 0.4));
        doc.layers.push(caps(text("High label", (cx + 400.0, cy + 250.0, 470.0, 44.0), &b("hi_label"), DISPLAY, 34.0, Weight::Bold, "#C9D2E0", Align::Center), 4.0).with_anim(AnimKind::Fade, 0.5, 0.4));
        doc.layers.push(shadowed(text("High", (cx + 400.0, cy + 290.0, 470.0, 260.0), &b("hi"), DISPLAY, 230.0, Weight::Black, h.accent, Align::Center)).with_anim(AnimKind::Zoom, 0.55, 0.6));
        doc.layers.push(Layer::rect("Condition rule", cx + 60.0, cy + 600.0, cw - 120.0, 3.0, Fill::solid(h.frame), 0.0).with_anim(AnimKind::Grow, 0.65, 0.5));
        doc.layers.push(wrapped(caps(text("Condition", (cx + 30.0, cy + 620.0, cw - 60.0, 140.0), &b("condition"), DISPLAY, 48.0, Weight::Black, "#FFFFFF", Align::Center), 1.0)).with_anim(AnimKind::Rise, 0.7, 0.45));
        // Between the bottom corner motifs.
        doc.layers.push(text("Station", (150.0, 1000.0, 780.0, 36.0), "{{station}}", BODY, 26.0, Weight::Bold, "#FFFFFF", Align::Center).with_anim(AnimKind::Fade, 0.8, 0.4));
        doc.layers.push(text("Source", (150.0, 1038.0, 780.0, 34.0), &b("source"), BODY, 20.0, Weight::Regular, "#C9D2E0", Align::Center).with_anim(AnimKind::Fade, 0.8, 0.4));
    }
    doc.look = "modern".into();
    doc.duration = 8.0;
    Some(doc)
}

/// Weather Aware Day: a bold card for a day with a real severe weather risk. The station block
/// takes the brand kit colour behind the logo (`$stationblock`), else its own reds.
pub fn alert_day(day: u8) -> GraphicDoc {
    let p = format!("alertday{day}");
    let mut doc = GraphicDoc::new("Weather Aware Day", "Severe", Some(Fill::linear("#4A0508", "#1A0204", 160.0)));
    // Top band: station name and the title, on red and white bars.
    doc.layers.push(Layer::rect("Red band", 0.0, 60.0, 1920.0, 150.0, Fill::linear("#B3080F", "#E01B22", 0.0), 0.0).with_anim(AnimKind::Wipe, 0.0, 0.45));
    doc.layers.push(Layer::rect("White band", 0.0, 210.0, 1920.0, 140.0, Fill::solid("#FFFFFF"), 0.0).with_anim(AnimKind::Wipe, 0.1, 0.45));
    doc.layers.push(Layer::plate("Station block", 120.0, 40.0, 470.0, 330.0, Fill::linear("$stationblock|#7A0A10", "$stationblock|#D0161E", 135.0), 0.0, true).with_anim(AnimKind::Zoom, 0.15, 0.55));
    doc.layers.push(wrapped(caps(shadowed(text("Station", (140.0, 150.0, 430.0, 200.0), "{{station_short}}", DISPLAY, 84.0, Weight::Black, "#FFFFFF", Align::Center)), 1.0)).with_anim(AnimKind::Rise, 0.3, 0.45));
    doc.layers.push(caps(text("Title top", (640.0, 66.0, 1220.0, 140.0), "{{dayname.top}}", DISPLAY, 118.0, Weight::Black, "#FFFFFF", Align::Center), 2.0).with_anim(AnimKind::SlideLeft, 0.25, 0.5));
    doc.layers.push(caps(text("Title bottom", (640.0, 214.0, 1220.0, 132.0), "{{dayname.bottom}}", DISPLAY, 112.0, Weight::Black, "#C8101A", Align::Center), 6.0).with_anim(AnimKind::SlideLeft, 0.35, 0.5));
    // Body: when, then three plain lines.
    doc.layers.push(caps(shadowed(text("When", (100.0, 400.0, 1720.0, 230.0), &format!("{{{{{p}.when}}}}"), DISPLAY, 210.0, Weight::Black, "#FFFFFF", Align::Center)), 2.0).with_anim(AnimKind::Zoom, 0.5, 0.55));
    for i in 1..=3 {
        let y = 640.0 + (i - 1) as f32 * 112.0;
        doc.layers.push(shadowed(text(&format!("Line {i}"), (100.0, y, 1720.0, 104.0), &format!("{{{{{p}.line{i}}}}}"), DISPLAY, 84.0, Weight::Black, "#FFFFFF", Align::Center)).with_anim(AnimKind::Rise, 0.65 + i as f32 * 0.12, 0.45));
    }
    doc.layers.push(text("Source", (960.0, 1010.0, 900.0, 50.0), "Source: NWS Storm Prediction Center", BODY, 26.0, Weight::Regular, "#F2C9CB", Align::Right).with_anim(AnimKind::Fade, 1.0, 0.4));
    doc.look = "modern".into();
    doc.duration = 9.0;
    doc
}

/// A row of coloured scale chips (legend) above a risk map.
fn chips(doc: &mut GraphicDoc, name: &str, x: f32, y: f32, w: f32, chips: &[(&str, &str, &str)], delay: f32) {
    let cw = w / chips.len() as f32;
    for (i, (label, fill, ink)) in chips.iter().enumerate() {
        let cx = x + i as f32 * cw;
        doc.layers.push(Layer::rect(&format!("{name} chip {i}"), cx + 2.0, y, cw - 4.0, 46.0, Fill::solid(fill), 4.0).with_anim(AnimKind::Grow, delay + i as f32 * 0.04, 0.35));
        doc.layers.push(text(&format!("{name} chip {i} label"), (cx + 2.0, y, cw - 4.0, 46.0), label, DISPLAY, 28.0, Weight::Black, ink, Align::Center).with_anim(AnimKind::Fade, delay + 0.1 + i as f32 * 0.04, 0.3));
    }
}

// WPC flooding-rain levels 1-4 (words don't fit these small chips; codes like MRGL aren't for air).
const FLOOD_CHIPS: &[(&str, &str, &str)] = &[("1", "#5CB85C", "#0B1020"), ("2", "#F2E35B", "#0B1020"), ("3", "#E8473B", "#FFFFFF"), ("4", "#D24BD2", "#FFFFFF")];
const WIND_CHIPS: &[(&str, &str, &str)] = &[("5%", "#8B4726", "#FFFFFF"), ("15%", "#F2D21E", "#0B1020"), ("30%", "#E8473B", "#FFFFFF"), ("45%", "#E83EE8", "#FFFFFF")];
const HAIL_CHIPS: &[(&str, &str, &str)] = WIND_CHIPS;
const TORNADO_CHIPS: &[(&str, &str, &str)] = &[("2%", "#008B00", "#FFFFFF"), ("5%", "#8B4726", "#FFFFFF"), ("10%", "#F2D21E", "#0B1020"), ("15%", "#E8473B", "#FFFFFF")];
const RISK_CHIPS: &[(&str, &str, &str)] = &[("TSTM", "#C1E9C1", "#0B1020"), ("MRGL", "#66A366", "#FFFFFF"), ("SLGT", "#F6F67B", "#0B1020"), ("ENH", "#E6C27A", "#0B1020"), ("MDT", "#E67F7F", "#FFFFFF"), ("HIGH", "#FF66FF", "#FFFFFF")];

/// Four county maps side by side: flooding, wind, hail and tornado chances for the day.
pub fn risks_overview(day: u8) -> GraphicDoc {
    let mut doc = GraphicDoc::new("Severe Risks Overview", "Severe", Some(Fill::linear("#050B18", "#0E1E38", 160.0)));
    header(&mut doc, &format!("Severe Risks {{{{spc.day{day}.weekday}}}}"), "{{location}}");
    let panels: [(&str, &str, &[(&str, &str, &str)]); 4] = [("Flood", "flood", FLOOD_CHIPS), ("Wind", "wind", WIND_CHIPS), ("Hail", "hail", HAIL_CHIPS), ("Tornado", "tornado", TORNADO_CHIPS)];
    let (x0, pw, gap) = (60.0, 430.0, 20.0);
    for (i, (name, key, scale)) in panels.iter().enumerate() {
        let x = x0 + i as f32 * (pw + gap);
        let d = 0.2 + i as f32 * 0.12;
        doc.layers.push(Layer::rect(&format!("{name} head"), x, 190.0, pw, 76.0, Fill::solid("#FFFFFF"), 4.0).with_anim(AnimKind::Grow, d, 0.4));
        doc.layers.push(caps(text(&format!("{name} title"), (x, 192.0, pw, 72.0), name, DISPLAY, 56.0, Weight::Black, "#0B1020", Align::Center), 1.0).with_anim(AnimKind::Rise, d + 0.05, 0.4));
        chips(&mut doc, name, x, 272.0, pw, scale, d + 0.1);
        doc.layers.push(Layer::risk_map(&format!("{name} map"), x, 330.0, pw, 560.0, &format!("{key}:{day}")).with_anim(AnimKind::Fade, d + 0.2, 0.5));
    }
    footer(&mut doc, "{{station}}", "Source: NWS Storm Prediction Center and Weather Prediction Center");
    doc.look = "modern".into();
    doc
}

/// One large county map of the overall severe risk with its scale.
pub fn risk_map_big(day: u8) -> GraphicDoc {
    let mut doc = GraphicDoc::new("Severe Risk Map", "Severe", Some(Fill::linear("#050B18", "#0E1E38", 160.0)));
    header(&mut doc, &format!("Severe Risk {{{{spc.day{day}.weekday}}}}"), &format!("{{{{spc.day{day}.home.number}}}}"));
    doc.layers.push(Layer::risk_map("Risk map", 80.0, 170.0, 1180.0, 790.0, &format!("categorical:{day}")).with_anim(AnimKind::Fade, 0.2, 0.5));
    doc.layers.push(panel("Scale panel", 1300.0, 190.0, 540.0, 760.0).with_anim(AnimKind::Fade, 0.3, 0.4));
    doc.layers.push(caps(text("Scale title", (1320.0, 210.0, 500.0, 60.0), "Risk levels", DISPLAY, 44.0, Weight::Black, "#FFFFFF", Align::Left), 2.0).with_anim(AnimKind::Rise, 0.35, 0.4));
    let names = ["Thunderstorms", "1 Marginal", "2 Slight", "3 Enhanced", "4 Moderate", "5 High"];
    for (i, (_, fill, _)) in RISK_CHIPS.iter().enumerate() {
        let y = 300.0 + i as f32 * 104.0;
        let d = 0.4 + i as f32 * 0.07;
        doc.layers.push(Layer::rect(&format!("Level {i} swatch"), 1330.0, y, 80.0, 80.0, Fill::solid(fill), 10.0).with_anim(AnimKind::Zoom, d, 0.4));
        doc.layers.push(caps(text(&format!("Level {i} name"), (1430.0, y + 8.0, 390.0, 64.0), names[i], DISPLAY, 40.0, Weight::Bold, "#FFFFFF", Align::Left), 1.0).with_anim(AnimKind::Rise, d, 0.4));
    }
    footer(&mut doc, &format!("{{{{location}}}}: {{{{spc.day{day}.home}}}}"), "Source: NWS Storm Prediction Center");
    doc.look = "modern".into();
    doc
}

/// Indiana's Winter Storm Warning snow criteria by county (6, 5 or 4 inches).
pub fn wsw_criteria() -> GraphicDoc {
    let mut doc = GraphicDoc::new("Winter Storm Warning Criteria", "Winter", Some(Fill::linear("#06142A", "#123058", 160.0)));
    header(&mut doc, "Winter Storm Warning", "Snow needed in 12 hours");
    doc.layers.push(Layer::risk_map("Criteria map", 120.0, 165.0, 760.0, 800.0, "wsw").with_anim(AnimKind::Fade, 0.2, 0.5));
    let rows = [("6 in", "Northern third", crate::gfx::riskmap::WSW_COLORS[0].1), ("5 in", "Central Indiana", crate::gfx::riskmap::WSW_COLORS[1].1), ("4 in", "Far south and southeast", crate::gfx::riskmap::WSW_COLORS[2].1)];
    for (i, (inches, area, color)) in rows.iter().enumerate() {
        let y = 250.0 + i as f32 * 220.0;
        let d = 0.35 + i as f32 * 0.12;
        doc.layers.push(panel(&format!("Row {i} panel"), 960.0, y, 880.0, 190.0).with_anim(AnimKind::Rise, d, 0.45));
        doc.layers.push(Layer::rect(&format!("Row {i} swatch"), 990.0, y + 25.0, 140.0, 140.0, Fill::solid(color), 18.0).with_anim(AnimKind::Zoom, d + 0.05, 0.45));
        doc.layers.push(shadowed(text(&format!("Row {i} inches"), (990.0, y + 25.0, 140.0, 140.0), inches, DISPLAY, 56.0, Weight::Black, "#0B1020", Align::Center)).with_anim(AnimKind::Fade, d + 0.1, 0.4));
        doc.layers.push(caps(text(&format!("Row {i} area"), (1160.0, y + 50.0, 660.0, 90.0), area, DISPLAY, 50.0, Weight::Bold, "#FFFFFF", Align::Left), 1.0).with_anim(AnimKind::Rise, d + 0.1, 0.4));
    }
    footer(&mut doc, "{{station}}", "Source: NWS Indianapolis. County bands approximate; other NWS offices may differ");
    doc.look = "modern".into();
    doc
}

/// Storm timing: counties shaded by when the moving storms reach them, in hour bands.
pub fn storm_timing() -> GraphicDoc {
    let mut doc = GraphicDoc::new("Storm Timing", "Severe", Some(Fill::linear("#050B18", "#0E1E38", 160.0)));
    header(&mut doc, "Storm Timing", "{{location}}");
    doc.layers.push(Layer::risk_map("Timing map", 80.0, 170.0, 1180.0, 790.0, "timing").with_anim(AnimKind::Fade, 0.2, 0.5));
    doc.layers.push(panel("Legend panel", 1300.0, 190.0, 540.0, 760.0).with_anim(AnimKind::Fade, 0.3, 0.4));
    doc.layers.push(caps(text("Legend title", (1320.0, 210.0, 500.0, 60.0), "Storms arrive", DISPLAY, 44.0, Weight::Black, "#FFFFFF", Align::Left), 2.0).with_anim(AnimKind::Rise, 0.35, 0.4));
    for i in 0..3 {
        let y = 310.0 + i as f32 * 150.0;
        let d = 0.4 + i as f32 * 0.1;
        doc.layers.push(Layer::rect(&format!("Band {i} swatch"), 1330.0, y, 90.0, 110.0, Fill::solid(crate::gfx::riskmap::TIMING_COLORS[i]), 12.0).with_anim(AnimKind::Zoom, d, 0.4));
        doc.layers.push(wrapped(caps(text(&format!("Band {i} time"), (1440.0, y + 6.0, 380.0, 100.0), &format!("{{{{timing.band{}}}}}", i + 1), DISPLAY, 40.0, Weight::Bold, "#FFFFFF", Align::Left), 1.0)).with_anim(AnimKind::Rise, d, 0.4));
    }
    doc.layers.push(wrapped(text("Legend note", (1330.0, 770.0, 490.0, 160.0), "Based on the current movement of storms on radar. Timing can change.", BODY, 28.0, Weight::SemiBold, "#B9C6DA", Align::Left)).with_anim(AnimKind::Fade, 0.8, 0.4));
    footer(&mut doc, "{{station}}", "Radar: LibreWXR storm cells");
    doc.look = "modern".into();
    doc
}

/// When will it arrive (CWXB-233): counties shaded by when the model brings snow (or any
/// precipitation) in three time windows, little to none in grey, with a calendar date badge.
pub fn arrival_map(snow: bool) -> GraphicDoc {
    let key = if snow { "snow" } else { "precip" };
    let (title, none) = if snow { ("When Will the Snow Arrive?", "Little to no snow") } else { ("When Will the Rain Arrive?", "Little to none") };
    let mut doc = GraphicDoc::new(title, if snow { "Winter" } else { "Forecast" }, Some(Fill::linear("#050B18", "#0E1E38", 160.0)));
    header(&mut doc, title, "{{location}}");
    doc.layers.push(Layer::risk_map("Arrival map", 80.0, 170.0, 1180.0, 790.0, &format!("arrival:{key}")).with_anim(AnimKind::Fade, 0.2, 0.5));
    doc.layers.push(panel("Legend panel", 1300.0, 190.0, 540.0, 760.0).with_anim(AnimKind::Fade, 0.3, 0.4));
    doc.layers.push(caps(text("Legend title", (1320.0, 205.0, 500.0, 56.0), &format!("Early look | {{{{arrival.{key}.model}}}}"), DISPLAY, 32.0, Weight::Black, "#FFFFFF", Align::Left), 1.5).with_anim(AnimKind::Rise, 0.35, 0.4));
    for i in 0..4 {
        let y = 280.0 + i as f32 * 125.0;
        let d = 0.4 + i as f32 * 0.1;
        let (color, label) = if i < 3 {
            (crate::gfx::riskmap::ARRIVAL_COLORS[i], format!("{{{{arrival.{key}.band{}}}}}", i + 1))
        } else {
            (crate::gfx::riskmap::ARRIVAL_NONE, none.to_string())
        };
        doc.layers.push(Layer::rect(&format!("Band {i} swatch"), 1330.0, y, 96.0, 100.0, Fill::solid(color), 12.0).with_anim(AnimKind::Zoom, d, 0.4));
        doc.layers.push(wrapped(caps(text(&format!("Band {i} time"), (1446.0, y + 4.0, 230.0, 92.0), &label, DISPLAY, if i < 3 { 44.0 } else { 30.0 }, Weight::Black, "#FFFFFF", Align::Left), 1.0)).with_anim(AnimKind::Rise, d, 0.4));
    }
    doc.layers.push(Layer::date_badge("Date badge", 1690.0, 300.0, 140.0, 190.0, &format!("{{{{arrival.{key}.date}}}}"), false).with_anim(AnimKind::Zoom, 0.6, 0.45));
    doc.layers.push(wrapped(text("Legend note", (1330.0, 800.0, 490.0, 140.0), "First hour the model shows it in each county. Timing can change with new model runs.", BODY, 26.0, Weight::SemiBold, "#B9C6DA", Align::Left)).with_anim(AnimKind::Fade, 0.8, 0.4));
    footer(&mut doc, "{{station}}", &format!("Model: {{{{arrival.{key}.model}}}} (NOAA)"));
    doc.look = "modern".into();
    doc
}

/// Legend swatch layers of a chance map are named "Chance step 1".."Chance step 9" (10%..90%+),
/// so the Graphics Studio can recolour them when the map switches between snow, ice and rain.
pub const CHANCE_STEP: &str = "Chance step ";

/// "Chance of X" map (CWXB-234): the home area shaded by NOAA's chance of more than an amount
/// (snow / ice from WPC, rain from the NBM), a stepped 10-90% legend, town percentages on the
/// map, the home value, the date badge for the window's first day and the source tag. The amount
/// and period are the map layer's spec (`chance:snow:2:72`), picked in the inspector.
pub fn chance_map(spec: &str) -> GraphicDoc {
    let parsed = crate::gfx::chance_map::parse(spec).unwrap_or_else(|| crate::gfx::chance_map::parse("chance").expect("default spec"));
    let mut doc = GraphicDoc::new(&parsed.title(), if parsed.kind == crate::gfx::chance_map::Kind::Rain { "Forecast" } else { "Winter" }, Some(Fill::linear("#050B18", "#0E1E38", 160.0)));
    header(&mut doc, "{{chance.title}}", "{{chance.window}}");
    doc.layers.push(Layer::risk_map("Chance map", 80.0, 170.0, 1180.0, 790.0, &parsed.to_spec()).with_anim(AnimKind::Fade, 0.2, 0.5));
    doc.layers.push(panel("Legend panel", 1300.0, 190.0, 540.0, 760.0).with_anim(AnimKind::Fade, 0.3, 0.4));
    doc.layers.push(caps(text("Legend title", (1320.0, 205.0, 330.0, 56.0), "Chance", DISPLAY, 34.0, Weight::Black, "#FFFFFF", Align::Left), 1.5).with_anim(AnimKind::Rise, 0.35, 0.4));
    doc.layers.push(wrapped(text("Legend what", (1320.0, 250.0, 340.0, 40.0), "of {{chance.what}}", BODY, 26.0, Weight::SemiBold, "#B9C6DA", Align::Left)).with_anim(AnimKind::Rise, 0.4, 0.4));
    // Highest step on top, like a thermometer.
    let colors = parsed.kind.colors();
    for i in (0..9).rev() {
        let row = 8 - i;
        let y = 305.0 + row as f32 * 58.0;
        let d = 0.45 + row as f32 * 0.04;
        doc.layers.push(Layer::rect(&format!("{CHANCE_STEP}{}", i + 1), 1330.0, y, 84.0, 50.0, Fill::solid(colors[i]), 8.0).with_anim(AnimKind::Zoom, d, 0.35));
        let label = if i == 8 { "90%+".to_string() } else { format!("{}%", (i + 1) * 10) };
        doc.layers.push(text(&format!("Step {} label", i + 1), (1430.0, y + 4.0, 160.0, 46.0), &label, DISPLAY, 34.0, Weight::Black, "#FFFFFF", Align::Left).with_anim(AnimKind::Rise, d, 0.35));
    }
    doc.layers.push(Layer::date_badge("Date badge", 1680.0, 305.0, 140.0, 190.0, "{{chance.date}}", false).with_anim(AnimKind::Zoom, 0.6, 0.45));
    doc.layers.push(Layer::rect("Home rule", 1330.0, 838.0, 480.0, 3.0, Fill::solid("rgba(255,255,255,0.18)"), 0.0).with_anim(AnimKind::Grow, 0.8, 0.4));
    doc.layers.push(wrapped(caps(text("Home value", (1330.0, 852.0, 480.0, 84.0), "{{location}}: {{chance.home}}", DISPLAY, 40.0, Weight::Black, "$primary", Align::Left), 1.0)).with_anim(AnimKind::Rise, 0.85, 0.4));
    footer(&mut doc, "{{station}}", "{{chance.source}} • {{chance.issued}}");
    doc.look = "modern".into();
    doc
}

/// NOAA MRMS map (hail swath, rotation tracks or radar rain estimate): the home area shaded from
/// the latest MRMS grid, a legend of the product's bands, town values, the home value, date badge
/// and source. `spec` is `mrms:hail`, `mrms:rotation` or `mrms:rain:24`.
pub fn mrms_map(spec: &str) -> GraphicDoc {
    let product = crate::gfx::mrms_map::Product::parse(spec).unwrap_or(crate::gfx::mrms_map::Product::Hail);
    let mut doc = GraphicDoc::new(&product.title(), if matches!(product, crate::gfx::mrms_map::Product::Rain(_) | crate::gfx::mrms_map::Product::Obs(_) | crate::gfx::mrms_map::Product::Qpf7) { "Forecast" } else { "Severe" }, Some(Fill::linear("#050B18", "#0E1E38", 160.0)));
    header(&mut doc, "{{mrms.title}}", "{{mrms.time}}");
    doc.layers.push(Layer::risk_map("MRMS map", 80.0, 170.0, 1180.0, 790.0, spec).with_anim(AnimKind::Fade, 0.2, 0.5));
    doc.layers.push(panel("Legend panel", 1300.0, 190.0, 540.0, 760.0).with_anim(AnimKind::Fade, 0.3, 0.4));
    let heading = match product {
        crate::gfx::mrms_map::Product::Hail => "Largest hail",
        crate::gfx::mrms_map::Product::Rotation => "Rotation",
        crate::gfx::mrms_map::Product::Rain(_) | crate::gfx::mrms_map::Product::Obs(_) | crate::gfx::mrms_map::Product::Qpf7 => "Rain",
        crate::gfx::mrms_map::Product::Coverage => "Lowest beam",
    };
    doc.layers.push(caps(text("Legend title", (1320.0, 205.0, 330.0, 56.0), heading, DISPLAY, 34.0, Weight::Black, "#FFFFFF", Align::Left), 1.5).with_anim(AnimKind::Rise, 0.35, 0.4));
    let (_, labels) = product.bands();
    let colors = product.colors();
    let n = labels.len();
    let row_h = (520.0 / n as f32).min(70.0);
    for i in (0..n).rev() {
        let row = n - 1 - i;
        let y = 285.0 + row as f32 * row_h;
        let d = 0.45 + row as f32 * 0.04;
        doc.layers.push(Layer::rect(&format!("Band {} swatch", i + 1), 1330.0, y, 70.0, row_h - 10.0, Fill::solid(colors[i]), 8.0).with_anim(AnimKind::Zoom, d, 0.35));
        doc.layers.push(wrapped(text(&format!("Band {} label", i + 1), (1414.0, y + 2.0, 250.0, row_h - 8.0), labels[i], BODY, (row_h * 0.45).min(28.0), Weight::Bold, "#FFFFFF", Align::Left)).with_anim(AnimKind::Rise, d, 0.35));
    }
    doc.layers.push(Layer::date_badge("Date badge", 1680.0, 285.0, 140.0, 190.0, "{{mrms.date}}", false).with_anim(AnimKind::Zoom, 0.6, 0.45));
    doc.layers.push(Layer::rect("Home rule", 1330.0, 838.0, 480.0, 3.0, Fill::solid("rgba(255,255,255,0.18)"), 0.0).with_anim(AnimKind::Grow, 0.8, 0.4));
    doc.layers.push(wrapped(caps(text("Home value", (1330.0, 852.0, 480.0, 84.0), "{{location}}: {{mrms.home}}", DISPLAY, 40.0, Weight::Black, "$primary", Align::Left), 1.0)).with_anim(AnimKind::Rise, 0.85, 0.4));
    footer(&mut doc, "{{station}}", "{{mrms.source}}");
    doc.look = "modern".into();
    doc
}

/// Tropical Rain Outlook: WPC's 7-day rain forecast with the active storm's name, or a clear
/// "No active storms" when the tropics are quiet (the map still shows the week's rain).
pub fn tropical_rain() -> GraphicDoc {
    let mut doc = mrms_map("mrms:wpc:7");
    doc.name = "Tropical Rain Outlook".into();
    for l in doc.layers.iter_mut() {
        if let crate::gfx::model::LayerKind::Text { text, .. } = &mut l.kind {
            match l.name.as_str() {
                "Title" => *text = "Tropical Rain Outlook".into(),
                "Header right" => *text = "{{tropical.name}} • {{mrms.time}}".into(),
                _ => {}
            }
        }
    }
    doc
}

/// Storms Possible with the county risk map: the map beside the level and hazard meters.
pub fn severe_day_map(day: u8) -> GraphicDoc {
    let p = if day == 1 { "spc.home".to_string() } else { format!("spc.day{day}.home") };
    let mut doc = GraphicDoc::new("Severe Storms Possible", "Severe", Some(Fill::linear("#050E1C", "#12305A", 155.0)));
    header(&mut doc, &format!("Severe Storms Possible {{{{spc.day{day}.weekday}}}}"), &format!("{{{{{p}.number}}}}"));
    doc.layers.push(Layer::risk_map("Risk map", 60.0, 170.0, 1000.0, 790.0, &format!("categorical:{day}")).with_anim(AnimKind::Fade, 0.2, 0.5));
    let hazards = [("Tornado", "tornado"), ("Damaging wind", "wind"), ("Large hail", "hail"), ("Flash flooding", "flood")];
    for (i, (name, key)) in hazards.iter().enumerate() {
        let y = 190.0 + i as f32 * 150.0;
        let d = 0.35 + i as f32 * 0.1;
        doc.layers.push(panel(&format!("{name} row"), 1100.0, y, 760.0, 132.0).with_anim(AnimKind::Rise, d, 0.45));
        doc.layers.push(caps(text(&format!("{name} name"), (1130.0, y + 10.0, 700.0, 56.0), name, DISPLAY, 42.0, Weight::Bold, "#FFFFFF", Align::Left), 1.0).with_anim(AnimKind::Rise, d, 0.45));
        doc.layers.push(Layer::meter(&format!("{name} meter"), 1130.0, y + 74.0, 700.0, 40.0, &format!("{{{{{p}.{key}.level}}}}"), "blocks").with_anim(AnimKind::Fade, d + 0.1, 0.3));
    }
    doc.layers.push(Layer::plate("Timing plate", 1100.0, 800.0, 760.0, 80.0, Fill::solid("#F2B705"), 0.0, true).with_anim(AnimKind::Grow, 0.8, 0.5));
    doc.layers.push(wrapped(caps(text("Timing label", (1120.0, 804.0, 720.0, 72.0), &format!("{{{{spc.day{day}.window}}}}"), DISPLAY, 32.0, Weight::Black, "#10131A", Align::Center), 1.0)).with_anim(AnimKind::Rise, 0.85, 0.4));
    footer(&mut doc, "{{station}}", "Source: NWS Storm Prediction Center");
    doc.look = "modern".into();
    doc
}

/// The map area of [`winter_map`] graphics (x, y, w, h), for painting counties by click.
pub const WINTER_MAP_RECT: (f32, f32, f32, f32) = (50.0, 165.0, 1200.0, 805.0);

/// A full-screen winter map (Winter Studio) in the station's own look: the station header and
/// footer, the state map on the left and the legend as swatch rows on a side panel.
pub fn winter_map(map: &crate::winter::WinterMap) -> GraphicDoc {
    let mut doc = GraphicDoc::new(&map.title, "Winter", Some(Fill::linear("#050B18", "#0E1E38", 160.0)));
    // The legend heading carries the date; the header says the window, so the date isn't
    // printed twice (CWXB-84).
    let right = if !map.subtitle.trim().is_empty() {
        map.subtitle.clone()
    } else if map.start > 0 {
        // A window that starts later: the legend heading names the days.
        format!("{} hours", map.hours)
    } else {
        format!("Next {} hours", map.hours)
    };
    header(&mut doc, &map.title, &right);
    let (mx, my, mw, mh) = WINTER_MAP_RECT;
    doc.layers.push(Layer::risk_map("Winter map", mx, my, mw, mh, &format!("winter:{}", map.id)).with_anim(AnimKind::Fade, 0.2, 0.5));
    // Legend: a side panel with a heading and one swatch row per band.
    let (lx, ly, lw, lh) = (1290.0, 185.0, 570.0, 770.0);
    doc.layers.push(panel("Legend panel", lx, ly, lw, lh).with_anim(AnimKind::Fade, 0.3, 0.4));
    doc.layers.push(wrapped(caps(text("Period", (lx + 30.0, ly + 22.0, lw - 60.0, 64.0), &map.period, DISPLAY, 36.0, Weight::Black, "$primary", Align::Left), 1.0)).with_anim(AnimKind::Rise, 0.35, 0.4));
    doc.layers.push(Layer::rect("Legend rule", lx + 30.0, ly + 96.0, lw - 60.0, 3.0, Fill::solid("rgba(255,255,255,0.18)"), 0.0).with_anim(AnimKind::Grow, 0.4, 0.4));
    // Snow-and-ice maps add a row for the hatched glaze.
    let mut rows: Vec<crate::winter::Band> = map.bands.clone();
    if map.kind.with_ice() {
        rows.push(crate::winter::Band { label: "Ice (pink stripes)".into(), color: crate::winter::ICE_HATCH.into(), min: 0.0 });
    }
    // CWXB-56: each labelled hand-drawn zone ("Flakes possible") gets its own legend row, once
    // per label, so the legend builds itself as the forecaster draws.
    for zone in map.zones.iter().filter(|z| !z.open && !z.label.trim().is_empty() && z.shape != "arrow") {
        if !rows.iter().any(|r| r.label.eq_ignore_ascii_case(zone.label.trim())) {
            rows.push(crate::winter::Band { label: zone.label.trim().to_string(), color: if zone.color.is_empty() { "#7FB2F0".into() } else { zone.color.clone() }, min: f32::INFINITY });
        }
    }
    let n = rows.len().max(1) as f32;
    let gap = 18.0;
    let top = ly + 122.0;
    let note = map.empty_note();
    let avail = lh - 150.0 - if note.is_some() { 110.0 } else { 0.0 };
    let rh = ((avail - gap * (n - 1.0)) / n).min(110.0);
    for (i, band) in rows.iter().enumerate() {
        let y = top + i as f32 * (rh + gap);
        let d = 0.45 + i as f32 * 0.07;
        let sw = rh.min(96.0);
        doc.layers.push(Layer::rect(&format!("Band {} swatch", i + 1), lx + 30.0, y + (rh - sw) / 2.0, sw * 1.5, sw, Fill::solid(&band.color), 10.0).with_anim(AnimKind::Zoom, d, 0.4));
        let size = (rh * 0.46).min(46.0);
        doc.layers.push(wrapped(caps(text(&format!("Band {} label", i + 1), (lx + 60.0 + sw * 1.5, y + (rh - size * 1.3) / 2.0, lw - 90.0 - sw * 1.5, size * 1.3), &band.label, DISPLAY, size, Weight::Bold, "$text", Align::Left), 1.0)).with_anim(AnimKind::Rise, d, 0.4));
    }
    // Nothing reaches the lowest band anywhere: say so instead of a bare legend.
    if let Some(note) = note {
        let y = top + rows.len() as f32 * (rh + gap);
        {
            doc.layers.push(wrapped(text("Empty note", (lx + 30.0, y, lw - 60.0, (ly + lh - y - 20.0).min(120.0)), note, BODY, 36.0, Weight::SemiBold, "$muted", Align::Left)).with_anim(AnimKind::Fade, 0.7, 0.4));
        }
    }
    footer(&mut doc, "{{station}}", &map.source_text());
    crate::gfx::look::apply(&mut doc, &map.look);
    doc.duration = 10.0;
    doc
}

#[cfg(test)]
mod brand_kit_render_tests {
    /// Visual check (run with --ignored): the Weather Aware Day card with a brand kit (logo in the
    /// station block, kit navy behind it). CWX_KIT_DIR = folder holding the kit logos;
    /// CWX_BRAND_PNG = output file. Uses absolute logo paths, so the media library is untouched.
    #[test]
    #[ignore]
    fn render_brand_kit_sample() {
        let kit = std::path::PathBuf::from(std::env::var("CWX_KIT_DIR").expect("CWX_KIT_DIR"));
        let mut settings = crate::config::Settings::default();
        settings.logo_on_graphics = true;
        settings.station_name = "OpenWX".into();
        settings.station_short = "OpenWX".into();
        settings.brand.logo_media = Some(kit.join("OpenWX_Horizontal.png").to_string_lossy().into_owned());
        settings.brand.logo_stacked_media = Some(kit.join("OpenWX_Stacked.png").to_string_lossy().into_owned());
        settings.brand.kit_colors = vec![("navy".into(), "#132f42".into()), ("blue".into(), "#4795bf".into()), ("white".into(), "#ffffff".into())];
        settings.brand.station_block = "#132f42".into();
        let data = crate::data::WxSnapshot { updated_at: Some(chrono::Local::now()), ..Default::default() };
        let doc = super::alert_day(2);
        let pm = crate::program::render_graphic(&doc, &settings, &data, crate::gfx::render::SETTLED, 1920, 1080, None);
        let out = std::env::var("CWX_BRAND_PNG").unwrap_or_else(|_| "brand-kit.png".into());
        std::fs::write(out, crate::ops::pixmap_png(&pm).unwrap()).unwrap();
    }
}
