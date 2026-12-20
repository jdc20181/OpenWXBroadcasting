// Coverage and contract tests for the live catalog producers (included into catalog_completion.rs).
#[cfg(test)]
mod live_tests {
    use super::*;

    pub(super) fn fixture() -> LiveCtx {
        use crate::data::*;
        let mut settings = Settings::default();
        settings.home.lat = 38.39;
        settings.home.lon = -86.93;
        settings.home_label = "Test Town".into();
        let now = chrono::Local::now();
        let t = now.timestamp();
        let iso = |dt: i64| local(dt).to_rfc3339();
        let mut data = WxSnapshot { updated_at: Some(now), ..Default::default() };
        let mut forecast = Vec::new();
        for i in 0..14 {
            let day = i % 2 == 0;
            forecast.push(Period { name: format!("Period {i}"), start_time: Some(iso(t + i as i64 * 43200)), end_time: Some(iso(t + (i as i64 + 1) * 43200)), is_daytime: day, temperature: Some(if day { 55. } else { 38. }), temperature_unit: Some("F".into()), short_forecast: "Partly Cloudy".into(), detailed_forecast: "Partly cloudy.".into(), wind_speed: Some("5 to 10 mph".into()), wind_direction: Some("SW".into()), precipitation_probability: Some(20.) });
        }
        data.overview = Some(Overview { current: Current { station_label: Some("Test Airport".into()), timestamp: Some(iso(t - 600)), text_description: Some("Cloudy".into()), temperature_f: Some(47.), dewpoint_f: Some(35.), wind_speed_mph: Some(8.), wind_gust_mph: Some(15.), wind_direction_cardinal: Some("SW".into()), relative_humidity: Some(62.), barometric_pressure_in_hg: Some(30.01), visibility_miles: Some(10.), wind_chill_f: Some(43.), ..Default::default() }, forecast, ..Default::default() });
        data.home_hourly = (0..72).map(|i| crate::homecast::Hour { t: t / 3600 * 3600 + i * 3600, temp: 40. + (i % 10) as f32, pop: (i % 5) as f32 * 10., wind_mph: 8., short: "Mostly Cloudy".into(), is_day: (i % 24) < 12 }).collect();
        data.metars = [("KHNB", -86.95, 38.25), ("KEVV", -87.53, 38.04), ("KBMG", -86.62, 39.15), ("KSDF", -85.74, 38.17)].iter().map(|(id, lon, lat)| Metar { id: (*id).into(), name: (*id).into(), lat: *lat, lon: *lon, temp_f: Some(45.), dew_f: Some(33.), wind_dir: Some(220.), wind_kt: Some(9.), gust_kt: Some(18.), visibility: "10+".into(), flight_category: "VFR".into(), obs_time: t - 900 }).collect();
        let ring = vec![(-87.5, 38.0), (-86.5, 38.0), (-86.5, 38.8), (-87.5, 38.8), (-87.5, 38.0)];
        data.spc = vec![SpcDay { day: 1, label: "Today".into(), categorical: vec![SpcArea { label: "SLGT".into(), rank: 3, rings: vec![ring.clone()], ..Default::default() }], probabilities: vec![] }];
        data.spc_day48 = vec![
            SpcDay { day: 4, label: "Sun Nov 29".into(), categorical: vec![], probabilities: vec![SpcHazard { key: "severe".into(), label: "Severe chance".into(), areas: vec![SpcArea { label: "15%".into(), rank: 15, rings: vec![ring.clone()], ..Default::default() }] }] },
            SpcDay { day: 5, label: "Mon Nov 30 • Predictability too low".into(), ..Default::default() },
        ];
        data.ero[0] = vec![SpcArea { label: "MRGL".into(), rings: vec![ring.clone()], ..Default::default() }];
        data.winter_prob[0][0] = vec![SpcArea { label: "Moderate (40-69%)".into(), rank: 2, rings: vec![ring.clone()], ..Default::default() }];
        data.winter_prob[0][3] = vec![SpcArea { label: "Slight (10-39%)".into(), rank: 1, rings: vec![ring.clone()], ..Default::default() }];
        data.local_alerts = vec![Alert { id: "a1".into(), event: "Winter Weather Advisory".into(), headline: "Winter Weather Advisory until 6 PM".into(), severity: "Moderate".into(), area_desc: "Test County".into(), sender: "NWS Test".into(), sent: Some(iso(t - 3600)), expires: Some(iso(t + 7200)), fips: vec!["18037".into()], county_based: true, ..Default::default() }];
        data.map_alerts = data.local_alerts.clone();
        data.reports = vec![StormReport { lat: 38.4, lon: -86.9, kind: "S".into(), text: "Snow".into(), magnitude: "3.5".into(), city: "Testville".into(), county: "Test, IN".into(), source: "Trained spotter".into(), remark: String::new(), time: t - 3600 }];
        data.rivers = vec![crate::feeds::RiverGauge { lid: "TSTI3".into(), location: "Test River at Testville".into(), lat: 38.38, lon: -86.95, status: "minor".into(), observed: Some(16.2), flood: Some(15.), units: "ft".into(), ..Default::default() }];
        data.quakes = vec![crate::quakes::Quake { id: "q1".into(), mag: 2.7, place: "10 km N of Test".into(), time: t - 7200, lat: 38.6, lon: -87.2, depth_km: 9., ..Default::default() }];
        data.lightning = vec![Strike { lat: 38.4, lon: -86.9, time_ms: t * 1000 - 120_000 }];
        let mut normals = crate::climate::DayNormals::default();
        normals.hi = vec![50.; 366];
        normals.lo = vec![32.; 366];
        normals.rec_hi = vec![(75., 1950); 366];
        normals.rec_lo = vec![(-5., 1977); 366];
        normals.month_precip = vec![3.5; 12];
        normals.last_freeze = Some(105);
        normals.first_freeze = Some(290);
        normals.growing_days = Some(185);
        normals.years = "1991-2020".into();
        data.climate.normals = Some(normals);
        data.climate.mtd_precip = Some(1.2);
        let start = t / 3600 * 3600 - 3600;
        data.grid = Some(std::sync::Arc::new(crate::grid::WxGrid::synthetic((55., 20., -130., -60.), 71, 36, (0..200).map(|h| start + h * 3600).collect(), |v, h, lat, _lon| match v {
            0 | 1 => 70. - lat as f32 + (h % 24) as f32 * 0.5,
            2 => 30.,
            3 => 70.,
            4 => 12.,
            5 | 6 => 5.,
            7 => 25.,
            8 => 1012.,
            9 => 60.,
            10 => if h % 6 == 0 { 0.05 } else { 0. },
            11 => 0.02,
            13 => h as f32 * 0.02,
            14 => h as f32 * 0.05,
            _ => 0.,
        })));
        data.outages.updated = t;
        data.outages.total_out = 120;
        data.outages.counties = vec![crate::outages::CountyOutage { name: "Dubois".into(), out: 120, served: 5000, etr: "Tonight".into(), utilities: vec![], peak: 300 }];
        data.outages.history = vec![(t - 7200, 300), (t - 3600, 200), (t, 120)];
        data.hazards.drought_month = vec![crate::hazards::Shape { label: "Development".into(), rings: vec![ring.clone()], lines: vec![], value: 4. }];
        data.hazards.drought_month_target = "Dec 2026".into();
        data.hazards.fire_days = vec![(3, vec![crate::hazards::Shape { label: "Wind / RH 40%".into(), rings: vec![ring.clone()], lines: vec![], value: 40. }]), (4, vec![crate::hazards::Shape { label: "Probability Too Low".into(), rings: vec![ring.clone()], lines: vec![], value: 0. }]), (5, vec![crate::hazards::Shape { label: "Dry thunderstorms 10%".into(), rings: vec![ring.clone()], lines: vec![], value: 10. }])];
        LiveCtx { data, settings, gen: 1, fp: (0, 0, 0, 0, 0), now }
    }

    #[test]
    fn live_payloads_pass_each_graphics_contract() {
        let c = fixture();
        let mut made = 0;
        let mut by_family: std::collections::BTreeMap<String, (usize, usize)> = std::collections::BTreeMap::new();
        let mut failures = Vec::new();
        for &s in SPECS {
            let Some(f) = family(s) else { continue };
            let key = match f { Fam::Text(_) => "Text".to_string(), other => format!("{other:?}") };
            let e = by_family.entry(key).or_default();
            e.0 += 1;
            let mut ok = true;
            for page in 0..s.pages.max(1) {
                match produce(s, page, &c) {
                    Some(p) => {
                        if checked(s, &serde_json::to_string(&p).unwrap()).is_none() {
                            failures.push(format!("{} {} ({}) page {page}", s.id, s.title, s.scope));
                            ok = false;
                        }
                    }
                    None => ok = false,
                }
            }
            if ok {
                e.1 += 1;
                made += 1;
            }
        }
        let covered: usize = SPECS.iter().filter(|s| family(**s).is_some()).count();
        eprintln!("catalog entries with a live family: {covered} of {}; filled from the test fixture: {made}", SPECS.len());
        for (k, (n, ok)) in &by_family {
            eprintln!("  {k:<12} {ok:>4} / {n}");
        }
        assert!(failures.is_empty(), "{} payloads rejected by their contract: {:?}", failures.len(), &failures[..failures.len().min(40)]);
    }

    #[test]
    #[ignore = "downloads NOAA images"]
    fn live_noaa_images_fill_the_imagery_graphics() {
        let c = fixture();
        tokio::runtime::Runtime::new().unwrap().block_on(refresh_images(c.settings.home));
        let (mut ok, mut all) = (0, 0);
        for &s in SPECS.iter().filter(|s| family(**s) == Some(Fam::Imagery)) {
            all += 1;
            if let Some(p) = produce(s, 0, &c) {
                assert!(checked(s, &serde_json::to_string(&p).unwrap()).is_some(), "{}", s.title);
                ok += 1;
            } else {
                eprintln!("not filled: {} ({} {})", s.title, s.scope, s.period);
            }
        }
        eprintln!("imagery filled {ok} of {all}");
        for (name, _, _) in image_sources(c.settings.home) {
            eprintln!("{name}: {:?}", live_image(&name).map(|p| (p.width(), p.height())));
        }
        assert!(ok * 10 >= all * 7);
    }

    #[test]
    #[ignore = "writes review PNGs to CWX_LIVE_PNG_DIR"]
    fn render_live_samples() {
        let Some(dir) = std::env::var_os("CWX_LIVE_PNG_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let c = fixture();
        tokio::runtime::Runtime::new().unwrap().block_on(refresh_images(c.settings.home));
        let picks = ["Current conditions (Now)", "Winter weather advisory card", "7-day forecast", "Hour by hour", "Highs map", "Rain totals forecast", "Tornado formation", "Satellite now", "Around the area", "Active alerts map", "SPC categorical outlook map", "Sun and moon", "Moon phases this month", "Snow and ice combined map", "Cold weather advisory vs extreme cold warning", "Radar-estimated rain", "Advisory vs warning side-by-side maps", "Snow day predictor", "Storm reports map (Year to date)", "Largest hail reported (Month to date)", "SPC categorical outlook map (Days 4-8)", "SPC fire weather outlook (Days 4-8)", "SPC fire weather outlook (Day 3)", "Flooding rain risk (ERO) (Day 4)", "CPC temperature outlook (Week 3-4)", "Winter weather probabilities (Today)", "Probability of 1 / 4 / 6 / 8 inches (Today)", "Air quality map (Now)", "Smoke forecast (Next 24 hours)", "Air quality forecast (Tomorrow)"];
        tokio::runtime::Runtime::new().unwrap().block_on(super::super::cpc::refresh(c.settings.home));
        tokio::runtime::Runtime::new().unwrap().block_on(super::super::report_archive::refresh(c.settings.home));
        for pick in picks {
            let Some(&s) = SPECS.iter().find(|s| s.title.starts_with(pick) && family(**s).is_some() && produce(**s, 0, &c).is_some() && matches!(s.format, Format::Wide | Format::Lower)) .or_else(|| SPECS.iter().find(|s| s.title.starts_with(pick) && family(**s).is_some() && produce(**s, 0, &c).is_some())) else { eprintln!("no sample for {pick}"); continue };
            let doc = crate::gfx::templates::build_in(s.key, "modern").unwrap();
            let pm = crate::program::render_graphic_mode(&doc, &c.settings, &c.data, 3., doc.width / 2, doc.height / 2, None, crate::gfx::check::PreviewData::Live);
            pm.save_png(dir.join(format!("{}-{}.png", s.id, pick.replace(['/', ' ', '(', ')'], "_")))).unwrap();
        }
    }

    #[test]
    #[ignore = "downloads IEM storm reports"]
    fn live_report_archive_fills_month_and_year_to_date() {
        let c = fixture();
        tokio::runtime::Runtime::new().unwrap().block_on(super::super::report_archive::refresh(c.settings.home));
        let (mut ok, mut all) = (0, 0);
        for &s in SPECS.iter().filter(|s| matches!(family(**s), Some(Fam::Reports | Fam::ReportTable)) && matches!(s.period, "Month to date" | "Year to date")) {
            all += 1;
            match produce(s, 0, &c) {
                Some(p) => {
                    assert!(checked(s, &serde_json::to_string(&p).unwrap()).is_some(), "{} {} rejected", s.id, s.title);
                    ok += 1;
                }
                None => eprintln!("not filled: {} ({} {})", s.title, s.scope, s.period),
            }
        }
        eprintln!("month / year to date filled {ok} of {all}");
        assert!(ok * 2 >= all);
    }

    #[test]
    #[ignore = "downloads CPC outlooks"]
    fn live_cpc_week34_fills_its_graphics() {
        let c = fixture();
        tokio::runtime::Runtime::new().unwrap().block_on(super::super::cpc::refresh(c.settings.home));
        let (mut ok, mut all) = (0, 0);
        for &s in SPECS.iter().filter(|s| family(**s) == Some(Fam::Cpc) && s.period == "Week 3-4") {
            all += 1;
            if let Some(p) = produce(s, 0, &c) {
                assert!(checked(s, &serde_json::to_string(&p).unwrap()).is_some(), "{} {} rejected", s.id, s.title);
                ok += 1;
            } else {
                eprintln!("not filled: {} ({} {})", s.title, s.scope, s.period);
            }
        }
        eprintln!("week 3-4 filled {ok} of {all}");
        assert!(ok * 2 >= all);
    }

    /// CWXB-248: every snow / winter catalog entry, grouped by why it would say "Data not available
    /// yet": no feed wired (no family), a period the feed can't fill, or live with the fixture
    /// data. `cargo test snow_winter_coverage -- --ignored --nocapture`.
    /// CWXB-248: with two models on hand, the snow range table, the best / worst case map and the
    /// model comparison fill, and the snow-and-ice map and a forecast "Storm total" fill from the grid.
    #[test]
    fn multi_model_snow_and_storm_totals_fill() {
        let c = fixture();
        let start = c.now.timestamp() / 3600 * 3600 - 3600;
        let mut other = crate::grid::WxGrid::synthetic((55., 20., -130., -60.), 71, 36, (0..200).map(|h| start + h * 3600).collect(), |v, h, lat, _lon| match v {
            0 | 1 => 70. - lat as f32,
            14 => h as f32 * 0.1,
            _ => 0.,
        });
        other.model = crate::grid::GridModel::Nbm;
        other.fetched_at = chrono::Utc::now().timestamp();
        super::super::catalog_model_graphics::insert_test_grid(other);
        let pick = |title: &str, kind: Kind, scope: &str| SPECS.iter().find(|s| s.title.starts_with(title) && s.kind == kind && s.scope == scope && s.period == "Next 24 hours").copied();
        let range = pick("Snow range (low / likely / high)", Kind::Table, "County").expect("snow range entry");
        let p = produce(range, 0, &c).expect("snow range fills with two models");
        assert!(checked(range, &serde_json::to_string(&p).unwrap()).is_some());
        let row = &p.frames[0].rows[0];
        let (low, high): (f32, f32) = (row[1].parse().unwrap(), row[3].parse().unwrap());
        assert!(low < high, "low {low} under high {high}");
        for title in ["Best / likely / worst case snow", "Model snow comparison"] {
            let s = SPECS.iter().find(|s| s.title.starts_with(title) && s.kind == Kind::Map && s.period == "Next 24 hours").copied().expect(title);
            let p = produce(s, 0, &c).unwrap_or_else(|| panic!("{title} fills"));
            assert!(checked(s, &serde_json::to_string(&p).unwrap()).is_some(), "{title} passes its contract");
        }
        let snow_ice = SPECS.iter().find(|s| s.kind == Kind::SnowIceMap && s.period == "Next 24 hours").copied().unwrap();
        let p = produce(snow_ice, 0, &c).expect("snow and ice map fills");
        assert!(checked(snow_ice, &serde_json::to_string(&p).unwrap()).is_some(), "snow and ice map passes its contract");
        let storm = SPECS.iter().find(|s| base_title(s.title) == "Snow totals forecast map" && s.period == "Storm total").copied().unwrap();
        let p = produce(storm, 0, &c).expect("storm total fills");
        assert!(p.frames[0].valid.contains("Storm total (next 72 hours)"));
        // Review pictures when asked (CWX_LIVE_PNG_DIR), drawn with this test's data.
        if let Some(dir) = std::env::var_os("CWX_LIVE_PNG_DIR").map(std::path::PathBuf::from) {
            std::fs::create_dir_all(&dir).unwrap();
            let _ = live_remember(&c.data, &c.settings);
            for s in [range, snow_ice, storm, SPECS.iter().find(|s| s.title.starts_with("Best / likely / worst case snow") && s.kind == Kind::Map && s.period == "Next 24 hours" && s.format == Format::Wide).copied().unwrap()] {
                let doc = crate::gfx::templates::build_in(s.key, "modern").unwrap();
                let pm = crate::program::render_graphic_mode(&doc, &c.settings, &c.data, 3., doc.width / 2, doc.height / 2, None, crate::gfx::check::PreviewData::Live);
                pm.save_png(dir.join(format!("{}-{}.png", s.id, base_title(s.title).replace(['/', ' ', '(', ')'], "_")))).unwrap();
            }
        }
    }

    #[test]
    #[ignore = "report only"]
    fn snow_winter_coverage() {
        let wintry = |t: &str| {
            let t = t.to_lowercase();
            ["snow", "winter", "ice ", "icy", "freez", "sleet", "blizzard", "wind chill", "frost"].iter().any(|w| t.contains(w))
        };
        let c = fixture();
        let mut groups: std::collections::BTreeMap<(u8, String), usize> = std::collections::BTreeMap::new();
        for &s in SPECS.iter().filter(|s| wintry(s.title)) {
            // family() is None both when no feed is wired and when the feed can't fill the period.
            let state = match family(s) {
                None => 0u8,
                Some(_) => if produce(s, 0, &c).is_some() { 3 } else { 2 },
            };
            *groups.entry((state, format!("{} | {} | {}", base_title(s.title), s.scope, s.period))).or_default() += 1;
        }
        let names = ["NO FEED (or period the feed can't fill)", "-", "FEED BUT EMPTY WITH FIXTURE", "LIVE"];
        for (state, name) in names.iter().enumerate() {
            let rows: Vec<_> = groups.iter().filter(|((s, _), _)| *s as usize == state).collect();
            let total: usize = rows.iter().map(|(_, n)| **n).sum();
            eprintln!("== {name}: {} groups, {total} entries", rows.len());
            for ((_, k), n) in rows {
                eprintln!("{n:>4}  {k}");
            }
        }
    }

    /// The biggest groups of catalog entries that still have no live family, to pick the next
    /// feed to wire: `cargo test --bin openwx-broadcaster unfilled_groups -- --ignored --nocapture`.
    #[test]
    #[ignore = "report only"]
    fn unfilled_groups() {
        let mut groups: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for &s in SPECS.iter().filter(|s| family(**s).is_none()) {
            *groups.entry(format!("{} | {}", base_title(s.title), s.period)).or_default() += 1;
        }
        let mut v: Vec<_> = groups.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        eprintln!("{} groups without a family", v.len());
        for (k, n) in v.iter().take(120) {
            eprintln!("{n:>4}  {k}");
        }
    }

    #[test]
    fn every_reference_title_matches_a_catalog_entry() {
        for (title, _, lines) in REFERENCE_TEXT {
            assert!(SPECS.iter().any(|s| base_title(s.title) == *title), "{title} has no catalog entry");
            assert!(!lines.is_empty() && lines.len() <= 4 && lines.iter().all(|l| l.chars().count() <= 350), "{title}");
        }
    }

    /// Live: the SPC archive fills the tornado history maps (CWXB-64). Downloads ~8 MB.
    #[test]
    #[ignore]
    fn live_tornado_history_fills() {
        let c = fixture();
        crate::net::runtime().block_on(async { super::super::tornado_history::refresh().await; super::super::report_archive::refresh(c.settings.home).await; });
        let specs: Vec<_> = SPECS.iter().copied().filter(|s| matches!(family(*s), Some(Fam::TornadoHistory))).collect();
        let mut filled = 0;
        for s in &specs {
            match produce(*s, 0, &c).and_then(|p| checked(*s, &serde_json::to_string(&p).unwrap())) {
                Some(p) => { filled += 1; println!("OK   {} ({} / {}) {}", s.title, s.scope, s.period, p.frames[0].scene.as_ref().map(|sc| sc.panels[0].headline.clone()).unwrap_or_default()); }
                None => println!("NONE {} ({} / {})", s.title, s.scope, s.period),
            }
        }
        println!("tornado history: {filled} of {}", specs.len());
        assert!(filled > 0);
    }

    /// An observed-tornado warning fills the confirmed callout with a track and towns ahead.
    #[test]
    fn tornado_confirmed_callout_from_observed_warning() {
        let mut c = fixture();
        c.data.map_alerts = vec![crate::data::Alert {
            id: "t1".into(), event: "Tornado Warning".into(), message_type: "Alert".into(),
            description: "HAZARD...Damaging tornado. SOURCE...Weather spotters confirmed tornado.".into(),
            area_desc: "Dubois, IN".into(),
            polygons: vec![vec![(-87.3, 38.2), (-86.6, 38.2), (-86.6, 38.7), (-87.3, 38.7), (-87.3, 38.2)]],
            motion_text: Some("2026-11-28T01:00:00-00:00...storm...245DEG...30KT...38.30,-87.20".into()),
            ..Default::default()
        }];
        let s = SPECS.iter().copied().find(|s| s.title.starts_with("Tornado confirmed callout map") && s.format == Format::Wide).unwrap();
        let p = produce(s, 0, &c).expect("produced");
        assert!(checked(s, &serde_json::to_string(&p).unwrap()).is_some(), "passes the contract");
    }
}
