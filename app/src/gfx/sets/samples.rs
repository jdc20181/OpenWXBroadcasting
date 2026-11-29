//! Sample payloads for every data-driven set: the Graphics Studio preview tiles render with these
//! (and the demo snapshot) so the library shows real-looking graphics at once, without a live
//! download per tile. Graphics added to a show or taken to air never carry them.

use crate::gfx::model::GraphicDoc;
use super::*;

pub(crate) fn sample(doc: &mut GraphicDoc) {
    comparison::sample(doc);
    mesoscale::sample(doc);
    river_crest::sample(doc);
    show::sample(doc);
    show_ident::sample(doc);
    show_schedule::sample(doc);
    sponsor_cards::sample(doc);
    catalog_completion::sample(doc);
    catalog_model_graphics::sample(doc);
    community_feature_cards::sample(doc);
    producer_story_cards::sample(doc);
    multi_day_forecast_cards::sample(doc);
    season_countdown_cards::sample(doc);
    forecast_editor_cards::sample(doc);
    viewer_cards::sample(doc);

    social_forecast::sample(doc);
    holiday_forecast::sample(doc);
    five_day::sample(doc);
    city_forecast::sample(doc);
    weather_word::sample(doc);
    town_forecast_maps::sample(doc);
    model_maps::sample(doc);
    spc_outlook::sample(doc);
    qpf::sample(doc);
    hourly_charts::sample(doc);
    weather_ticker::sample(doc);
    road_closures::sample(doc);
    point_report_overlays::sample(doc);
    nwps_gauges::sample(doc);
    zone_overlays::sample(doc);
    forecast_packaging::sample(doc);
    relief::sample(doc);
    social_alert::sample(doc);
    heat_risk::sample(doc);
    cpc::sample(doc);
    fire_weather::sample(doc);
    tornado_history::sample(doc);
    tornado_monthly::sample(doc);
    year_compare::sample(doc);
    climate_history::sample(doc);
    farm_cards::sample(doc);
    event_forecasts::sample(doc);
    social_promo::sample(doc);
    show_open::sample(doc);
    run_trend::sample(doc);
    observed::sample(doc);
    winter_alerts::sample(doc);
    cold::sample(doc);
    shelter::sample(doc);
    quakes::sample(doc);
    let mut put = |key: &str, value: &str| doc.data_overrides.push((key.into(), value.into()));
    put("set.tornado.period", "SAMPLE • Jan 1–Nov 13, 2026");
    put("set.tornado.scope", "Indiana • SAMPLE DATA");
    put("set.tornado.source", "SAMPLE ONLY • Not for broadcast");
    put(
        "set.tornado.note",
        "SAMPLE • One marker per unique tornado • Unrated events shown separately",
    );
    put(
        "set.tornado.payload",
        r#"{"state":"18","reviewed":true,"annual_average":24.0,"baseline":"SAMPLE baseline: 1991–2020","events":[{"id":"sample0","lon":-86.9,"lat":38.4,"ef":0},{"id":"sample1","lon":-86.5,"lat":39.2,"ef":1},{"id":"sample2","lon":-86.2,"lat":39.8,"ef":2},{"id":"sample3","lon":-85.4,"lat":40.5,"ef":3},{"id":"sample4","lon":-86.4,"lat":41.2,"ef":4},{"id":"sample5","lon":-85.2,"lat":41.2,"ef":5},{"id":"sample6","lon":-87.1,"lat":40.5,"ef":null}]}"#,
    );
    for (key, value) in [
        ("status", "Tornado confirmed • SAMPLE"),
        ("location", "Jeffersonville, Indiana"),
        ("rating", "EF2 • Preliminary"),
        ("wind", "120 mph • Estimated"),
        ("date", "November 13, 2026"),
        (
            "note",
            "SAMPLE survey • Map markers are synthetic layout fixtures, not actual events.",
        ),
    ] {
        put(&format!("set.survey.{key}"), value);
    }
    put("set.history.period", "SAMPLE • 1991–2025");
    put(
        "set.history.note",
        "SAMPLE • Full calendar years • Ties ranked by most recent year",
    );
    for (i, (year, total)) in [
        ("2011", "72"),
        ("2004", "65"),
        ("2017", "49"),
        ("2008", "42"),
        ("2023", "36"),
    ]
    .iter()
    .enumerate()
    {
        put(&format!("set.history.year{i}"), year);
        put(&format!("set.history.count{i}"), total);
    }
    {
        put(
            "set.survey.payload",
            r#"{"state":"18","reviewed":true,"events":[{"id":"sample-survey","lon":-85.74,"lat":38.28,"ef":2}]}"#,
        );
    }
}

#[cfg(test)]
mod render_check {
    /// Render chosen graphics with demo data to $CWX_RENDER_OUT (visual checks).
    #[test]
    #[ignore]
    fn render_named_graphics() {
        let out = std::path::PathBuf::from(std::env::var("CWX_RENDER_OUT").unwrap_or_else(|_| "render-out".into()));
        std::fs::create_dir_all(&out).unwrap();
        let keys = std::env::var("CWX_RENDER_KEYS").unwrap_or_else(|_| "seven_day,set_catalog__g00249".into());
        let settings = crate::config::Settings::default();
        for key in keys.split(',') {
            for look in ["modern", "classic"] {
                let Some(doc) = crate::gfx::templates::build_in(key, look) else { continue };
                let pm = crate::program::render_preview(&doc, &settings, doc.width, doc.height, None);
                pm.save_png(out.join(format!("{key}-{look}.png"))).unwrap();
            }
        }
    }
}
