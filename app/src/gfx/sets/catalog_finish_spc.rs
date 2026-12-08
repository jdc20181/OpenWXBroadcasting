// County risk map (B0098) review samples (Claude takeover of the Codex catalog campaign, Dec 5 2026).
// The real live SPC producer (`spc` in catalog_live.rs) draws these from a fixed, explicitly
// synthetic Day 1-3 outlook: nested TSTM/MRGL/SLGT/ENH areas around the sample home on Day 1, a
// smaller Slight on Day 2, Marginal on Day 3. No fetching; the shared preview context is untouched.

fn finish_spc_ids(s: Spec) -> bool {
    base_title(s.title) == "County risk map" && spc_day(s.period).is_some()
}

fn finish_spc_context() -> &'static LiveCtx {
    static C: std::sync::OnceLock<LiveCtx> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        use crate::data::{SpcArea, SpcDay};
        let base = finish_preview_context();
        let mut data = base.data.clone();
        // A box around the sample home (38.39 N, 86.93 W), `r` degrees each way (lat), wider in lon.
        let boxed = |r: f64| {
            let (lat, lon) = (38.39, -86.93);
            vec![(lon - r * 1.4, lat - r), (lon + r * 1.4, lat - r), (lon + r * 1.4, lat + r), (lon - r * 1.4, lat + r), (lon - r * 1.4, lat - r)]
        };
        let area = |label: &str, rank: i32, r: f64| SpcArea { label: label.into(), rank, rings: vec![boxed(r)], ..Default::default() };
        data.spc = vec![
            SpcDay { day: 1, label: "SAMPLE Day 1".into(), categorical: vec![area("TSTM", 1, 2.6), area("MRGL", 2, 1.9), area("SLGT", 3, 1.2), area("ENH", 4, 0.5)], probabilities: vec![] },
            SpcDay { day: 2, label: "SAMPLE Day 2".into(), categorical: vec![area("TSTM", 1, 2.2), area("MRGL", 2, 1.4), area("SLGT", 3, 0.6)], probabilities: vec![] },
            SpcDay { day: 3, label: "SAMPLE Day 3".into(), categorical: vec![area("TSTM", 1, 2.0), area("MRGL", 2, 0.9)], probabilities: vec![] },
        ];
        LiveCtx { data, settings: base.settings.clone(), gen: base.gen, fp: base.fp, now: base.now }
    })
}

fn finish_spc_sample(s: Spec, d: &mut GraphicDoc) -> bool {
    if !finish_spc_ids(s) {
        return false;
    }
    let Some(mut p) = spc(s, finish_spc_context()) else { return false };
    p.source = cut(format!("SAMPLE ONLY • Synthetic SPC outlook • {}", p.source), 240);
    p.issued = "SAMPLE issue • Dec 03, 2026 12Z".into();
    for f in &mut p.frames {
        f.valid = cut(format!("SAMPLE • {}", f.valid), 100);
        f.note = cut(format!("SAMPLE ONLY • Not for broadcast • {}", f.note), 400);
        if let Some(sc) = &mut f.scene {
            for panel in &mut sc.panels {
                panel.valid = f.valid.clone();
                panel.detail = cut(format!("SAMPLE ONLY • {}", panel.detail), 150);
            }
        }
    }
    let raw = serde_json::to_string(&p).unwrap();
    if checked(s, &raw).is_none() {
        return false;
    }
    d.data_overrides.push((format!("{}.payload", prefix(s)), raw));
    d.data_overrides.extend([
        (format!("{}.source", prefix(s)), "SAMPLE ONLY • Synthetic SPC outlook • Not for broadcast".into()),
        (format!("{}.subtitle", prefix(s)), format!("SAMPLE • {}", purpose_subtitle(s))),
        (format!("{}.note", prefix(s)), "SAMPLE ONLY • Synthetic SPC outlook • Not for broadcast".into()),
    ]);
    true
}

#[cfg(test)]
mod finish_spc_tests {
    use super::*;

    #[test]
    fn county_risk_samples_fill_every_scope_county_with_a_real_spc_category() {
        let mut count = 0;
        for &s in SPECS.iter().filter(|s| finish_spc_ids(**s)) {
            let mut doc = build(s.key).unwrap();
            assert!(finish_spc_sample(s, &mut doc), "{} {}", s.id, s.title);
            let (_, raw) = doc.data_overrides.iter().find(|(k, _)| k.ends_with(".payload")).unwrap();
            let p = checked(s, raw).expect(s.id);
            assert!(p.source.starts_with("SAMPLE ONLY"));
            let sc = p.frames[0].scene.as_ref().unwrap();
            let fills = sc.panels[0].counties.as_ref().expect("county fills");
            assert!(!fills.is_empty());
            assert_eq!(sc.legend.last().unwrap().label, "No severe risk");
            // Day 1 puts Enhanced over the sample home county.
            if spc_day(s.period) == Some(1) {
                assert!(fills.values().any(|&v| sc.legend[v].label == "Enhanced"), "{}", s.id);
            }
            count += 1;
        }
        assert!(count >= 34, "{count}");
    }
}
