//! Community event forecasts (CWXB-59) from the NWS hourly forecast at home: Friday night
//! football (kickoff, halftime, final whistle), Sunday morning (church and brunch hours) and the
//! school bus run (morning pickup and afternoon drop-off). 16:9, square and portrait.
use crate::{
    config::Settings,
    data::WxSnapshot,
    gfx::{bind::Bindings, model::{AnimKind, GraphicDoc}, text::Align},
};
use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone, Weekday};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Card {
    Football,
    Sunday,
    Bus,
}
const CARDS: [(Card, &str); 3] = [(Card::Football, "football"), (Card::Sunday, "sunday_morning"), (Card::Bus, "school_bus")];
const FORMATS: [(&str, Option<bool>); 3] = [("", None), ("_square", Some(false)), ("_portrait", Some(true))];

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn keys() -> Vec<String> {
    CARDS.iter().flat_map(|(_, c)| FORMATS.iter().map(move |(f, _)| format!("set_event__{c}{f}"))).collect()
}
fn parse_key(key: &str) -> Option<(Card, Option<bool>)> {
    let rest = key.strip_prefix("set_event__")?;
    for (suffix, format) in FORMATS.iter().rev() {
        if let Some(base) = rest.strip_suffix(suffix) {
            if let Some((card, _)) = CARDS.iter().find(|(_, c)| *c == base) {
                return Some((*card, *format));
            }
        }
    }
    None
}
fn prefix(card: Card) -> String {
    format!("set.event.{}", CARDS.iter().find(|c| c.0 == card).map(|c| c.1).unwrap_or(""))
}

/// The day the card is about, from `today`: next Friday (today when it's Friday), next Sunday,
/// or the next school day (tomorrow, skipping the weekend).
fn event_day(card: Card, today: NaiveDate) -> NaiveDate {
    let next = |wd: Weekday| {
        let ahead = (wd.num_days_from_monday() as i64 - today.weekday().num_days_from_monday() as i64).rem_euclid(7);
        today + Duration::days(ahead)
    };
    match card {
        Card::Football => next(Weekday::Fri),
        Card::Sunday => next(Weekday::Sun),
        Card::Bus => {
            let mut d = today + Duration::days(1);
            while matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
                d += Duration::days(1);
            }
            d
        }
    }
}
/// The three times shown (local hour, label).
fn slots(card: Card) -> [(u32, &'static str); 3] {
    match card {
        Card::Football => [(19, "KICKOFF"), (20, "HALFTIME"), (22, "FINAL WHISTLE")],
        Card::Sunday => [(8, "EARLY SERVICE"), (10, "LATE MORNING"), (12, "NOON")],
        Card::Bus => [(6, "EARLY PICKUP"), (7, "MORNING BUS"), (15, "AFTERNOON BUS")],
    }
}

fn dress(temp: f32, pop: f32, wind: f32) -> String {
    let feel = if temp < 50. && wind > 3. { temp - wind * 0.7 } else { temp };
    let base = if feel < 25. {
        "Winter coat, hat and gloves"
    } else if feel < 40. {
        "Heavy coat and gloves"
    } else if feel < 55. {
        "A warm jacket"
    } else if feel < 68. {
        "A light jacket or hoodie"
    } else {
        "Short sleeves"
    };
    if pop >= 40. {
        format!("{base}, plus rain gear")
    } else {
        base.to_string()
    }
}

fn fields(card: Card, data: &WxSnapshot, settings: &Settings, today: NaiveDate) -> Vec<(String, String)> {
    let missing = super::reference::MISSING.to_string();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut put = |k: &str, v: String| out.push((k.to_string(), v));
    put("scope", if settings.home_label.is_empty() { "Home".into() } else { settings.home_label.clone() });
    put("source", "Source: NWS hourly forecast for home".into());
    let day = event_day(card, today);
    put("period", day.format("%A, %B %-d").to_string());
    let mut temps = Vec::new();
    let mut worst_pop: f32 = 0.;
    for (i, (hour, name)) in slots(card).iter().enumerate() {
        put(&format!("s{i}.name"), name.to_string());
        let at = Local.with_ymd_and_hms(day.year(), day.month(), day.day(), *hour, 0, 0).earliest().map(|t| t.timestamp());
        let h = at.and_then(|t| data.home_hourly.iter().find(|h| h.t <= t && t < h.t + 3600));
        put(&format!("s{i}.time"), chrono::NaiveTime::from_hms_opt(*hour, 0, 0).map(|t| t.format("%-I %p").to_string()).unwrap_or_default());
        match h {
            Some(h) => {
                temps.push((h.temp, h.pop, h.wind_mph));
                worst_pop = worst_pop.max(h.pop);
                put(&format!("s{i}.temp"), format!("{:.0}°", h.temp));
                put(&format!("s{i}.sky"), h.short.clone());
                put(&format!("s{i}.detail"), format!("Rain {:.0}% • Wind {:.0} mph", h.pop, h.wind_mph));
            }
            None => {
                put(&format!("s{i}.temp"), "--".into());
                put(&format!("s{i}.sky"), missing.clone());
                put(&format!("s{i}.detail"), String::new());
            }
        }
    }
    if temps.is_empty() {
        put("tip", "Forecast not out that far yet".into());
        put("note", "The NWS hourly forecast covers about 7 days.".into());
        return out;
    }
    let (t, p, w) = temps.iter().fold((f32::MAX, 0f32, 0f32), |a, x| (a.0.min(x.0), a.1.max(x.1), a.2.max(x.2)));
    put("tip", format!("What to wear: {}", dress(t, p, w)));
    put(
        "note",
        if worst_pop >= 50. {
            "Rain is likely: check for schedule changes before you go".into()
        } else {
            "Times are typical. Check your school or event for the exact schedule.".into()
        },
    );
    out
}

pub(super) fn bind(b: &mut Bindings, data: &WxSnapshot, settings: &Settings) {
    let today = Local::now().date_naive();
    for (card, _) in CARDS {
        let p = prefix(card);
        for (k, v) in fields(card, data, settings, today) {
            b.set(&format!("{p}.{k}"), &v);
        }
    }
}

pub(super) fn build(key: &str) -> Option<GraphicDoc> {
    let (card, format) = parse_key(key)?;
    let p = prefix(card);
    let t = |f: &str| format!("{{{{{p}.{f}}}}}");
    let title = match card {
        Card::Football => "Friday Night Football Forecast",
        Card::Sunday => "Sunday Morning Forecast",
        Card::Bus => "School Bus Forecast",
    };
    let mut d = match format {
        None => super::reference::frame(title, "School and community", &t("period"), &t("source")),
        Some(portrait) => super::reference::social_frame(title, "School and community", &t("period"), &t("source"), portrait),
    };
    let (x, y0, w, bottom, social, portrait) = match format {
        None => (80., 190., 1760., 930., false, false),
        Some(false) => (54., 196., 972., 960., true, false),
        Some(true) => (54., 240., 972., 1730., true, true),
    };
    let label = super::reference::label;
    let small = if social { 26. } else { 30. };
    let note_h = if portrait { 60. } else { 44. };
    label(&mut d, "Scope", (x, y0, w, 56.), &t("scope"), if social { 32. } else { 38. }, "$text", Align::Left);
    let top = y0 + 76.;
    let tip_h = if social { 70. } else { 76. };
    let avail = bottom - note_h - 20. - tip_h - 16. - top;
    for i in 0..3 {
        let (px, py, pw, ph) = if portrait {
            let ph = (avail - 32.) / 3.;
            (x, top + i as f32 * (ph + 16.), w, ph)
        } else {
            let pw = (w - 36.) / 3.;
            (x + i as f32 * (pw + 18.), top, pw, avail)
        };
        d.layers.push(crate::gfx::templates::panel(&format!("Slot {i}"), px, py, pw, ph).with_anim(AnimKind::Rise, 0.2 + i as f32 * 0.08, 0.4));
        let s = |f: &str| t(&format!("s{i}.{f}"));
        if portrait {
            // Name and time on the left, temperature on the right.
            label(&mut d, &format!("Slot name {i}"), (px + 22., py + 16., pw * 0.55, 44.), &s("name"), small, "$primary", Align::Left);
            label(&mut d, &format!("Slot time {i}"), (px + 22., py + 64., pw * 0.55, 44.), &s("time"), small, "$muted", Align::Left);
            label(&mut d, &format!("Slot sky {i}"), (px + 22., py + 116., pw * 0.6, ph - 190.), &s("sky"), small * 0.95, "$text", Align::Left);
            label(&mut d, &format!("Slot detail {i}"), (px + 22., py + ph - 64., pw - 44., 48.), &s("detail"), small * 0.85, "$muted", Align::Left);
            label(&mut d, &format!("Slot temp {i}"), (px + pw * 0.6, py + 20., pw * 0.4 - 22., ph * 0.6), &s("temp"), 120., "$text", Align::Right);
        } else {
            let big = if social { 96. } else { 150. };
            label(&mut d, &format!("Slot name {i}"), (px + 16., py + 14., pw - 32., 44.), &s("name"), small * 0.95, "$primary", Align::Center);
            label(&mut d, &format!("Slot time {i}"), (px + 16., py + 58., pw - 32., 40.), &s("time"), small * 0.9, "$muted", Align::Center);
            label(&mut d, &format!("Slot temp {i}"), (px + 16., py + 104., pw - 32., big * 1.1), &s("temp"), big, "$text", Align::Center);
            let ly = py + 116. + big * 1.1;
            label(&mut d, &format!("Slot sky {i}"), (px + 16., ly, pw - 32., (ph - (ly - py) - 70.).max(40.)), &s("sky"), small * 0.9, "$text", Align::Center);
            label(&mut d, &format!("Slot detail {i}"), (px + 12., py + ph - 58., pw - 24., 44.), &s("detail"), if social { 19. } else { small * 0.8 }, "$muted", Align::Center);
        }
    }
    let ty = bottom - note_h - 20. - tip_h;
    d.layers.push(crate::gfx::templates::panel("Tip panel", x, ty, w, tip_h).with_anim(AnimKind::Fade, 0.45, 0.4));
    label(&mut d, "Tip", (x + 22., ty + 8., w - 44., tip_h - 16.), &t("tip"), small * 1.05, "$text", Align::Left);
    label(&mut d, "Note", (x, bottom - note_h, w, note_h), &t("note"), if social { 22. } else { 24. }, "$muted", Align::Left);
    d.template = Some(key.to_string());
    Some(d)
}

pub(super) fn sample(doc: &mut GraphicDoc) {
    let Some((card, _)) = doc.template.as_deref().and_then(parse_key) else { return };
    let p = prefix(card);
    let rows = [("48°", "Mostly Clear", "Rain 5% • Wind 8 mph"), ("45°", "Mostly Clear", "Rain 5% • Wind 7 mph"), ("41°", "Clear", "Rain 0% • Wind 6 mph")];
    let mut push = |k: &str, v: String| doc.data_overrides.push((format!("{p}.{k}"), v));
    for (i, ((hour, name), (temp, sky, detail))) in slots(card).iter().zip(rows).enumerate() {
        push(&format!("s{i}.name"), name.to_string());
        push(&format!("s{i}.time"), chrono::NaiveTime::from_hms_opt(*hour, 0, 0).map(|t| t.format("%-I %p").to_string()).unwrap_or_default());
        push(&format!("s{i}.temp"), temp.into());
        push(&format!("s{i}.sky"), sky.into());
        push(&format!("s{i}.detail"), detail.into());
    }
    push("scope", "SAMPLE • Sample County".into());
    push("source", "SAMPLE ONLY • Not for broadcast".into());
    push("period", "SAMPLE • Friday, December 4".into());
    push("tip", "What to wear: A warm jacket".into());
    push("note", "SAMPLE • Times are typical. Check your school or event for the exact schedule.".into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_days() {
        let sat = NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();
        assert_eq!(event_day(Card::Football, sat), NaiveDate::from_ymd_opt(2026, 12, 4).unwrap());
        assert_eq!(event_day(Card::Sunday, sat), NaiveDate::from_ymd_opt(2026, 11, 29).unwrap());
        assert_eq!(event_day(Card::Bus, sat), NaiveDate::from_ymd_opt(2026, 11, 30).unwrap());
        let fri = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        assert_eq!(event_day(Card::Football, fri), fri);
        assert_eq!(dress(35., 10., 12.), "Heavy coat and gloves");
        assert_eq!(dress(72., 60., 5.), "Short sleeves, plus rain gear");
    }

    #[test]
    fn fills_from_hourly_and_reports_missing() {
        let sat = NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();
        let mut data = WxSnapshot::default();
        let kickoff = Local.with_ymd_and_hms(2026, 12, 4, 19, 0, 0).earliest().unwrap().timestamp();
        for i in 0..2 {
            data.home_hourly.push(crate::homecast::Hour { t: kickoff + i * 3600, temp: 50. - i as f32, pop: 10., wind_mph: 6., short: "Clear".into(), is_day: false });
        }
        let f: std::collections::BTreeMap<String, String> = fields(Card::Football, &data, &Settings::default(), sat).into_iter().collect();
        assert_eq!(f["s0.temp"], "50°");
        assert_eq!(f["s1.temp"], "49°");
        assert_eq!(f["s2.temp"], "--"); // 10 PM is past the data
        assert!(f["tip"].starts_with("What to wear:"));
        let none: std::collections::BTreeMap<String, String> = fields(Card::Bus, &WxSnapshot::default(), &Settings::default(), sat).into_iter().collect();
        assert_eq!(none["tip"], "Forecast not out that far yet");
    }

    #[test]
    fn keys_build_inside_canvas_and_are_listed() {
        for key in keys() {
            let doc = build(&key).unwrap();
            assert!(super::super::TEMPLATES.iter().any(|t| t.key == key), "{key} missing");
            for l in &doc.layers {
                assert!(l.x >= 0. && l.y >= 0. && l.x + l.w <= doc.width as f32 + 0.5 && l.y + l.h <= doc.height as f32 + 0.5, "{key}: {}", l.name);
            }
        }
    }
}
