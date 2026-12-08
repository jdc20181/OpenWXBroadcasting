// Independently owned fixed-time, explicitly synthetic preview inputs. No fetching.
// Existing producers consume these supplied inputs; their algorithms remain unchanged.
fn finish_preview_context()-> &'static LiveCtx {
 static C:std::sync::OnceLock<LiveCtx>=std::sync::OnceLock::new();
 C.get_or_init(|| {
        use crate::data::*;
        let mut settings = Settings::default();
        settings.home.lat = 38.39;
        settings.home.lon = -86.93;
        settings.home_label = "SAMPLE Riverton area".into();
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-03T12:00:00Z").unwrap().with_timezone(&chrono::Local);
        let t = now.timestamp();
        let iso = |dt: i64| local(dt).to_rfc3339();
        let mut data = WxSnapshot { updated_at: Some(now), ..Default::default() };
        let mut forecast = Vec::new();
        for i in 0..14 {
            let day = i % 2 == 0;
            forecast.push(Period { name: format!("Period {i}"), start_time: Some(iso(t + i as i64 * 43200)), end_time: Some(iso(t + (i as i64 + 1) * 43200)), is_daytime: day, temperature: Some(if day { 55. } else { 38. }), temperature_unit: Some("F".into()), short_forecast: "Partly Cloudy".into(), detailed_forecast: "Partly cloudy.".into(), wind_speed: Some("5 to 10 mph".into()), wind_direction: Some("SW".into()), precipitation_probability: Some(20.) });
        }
        data.overview = Some(Overview { current: Current { station_label: Some("SAMPLE Airport".into()), timestamp: Some(iso(t - 600)), text_description: Some("Cloudy".into()), temperature_f: Some(47.), dewpoint_f: Some(35.), wind_speed_mph: Some(8.), wind_gust_mph: Some(15.), wind_direction_cardinal: Some("SW".into()), relative_humidity: Some(62.), barometric_pressure_in_hg: Some(30.01), visibility_miles: Some(10.), wind_chill_f: Some(43.), ..Default::default() }, forecast, ..Default::default() });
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
        data.outages.counties = vec![crate::outages::CountyOutage { name: "Sample County".into(), out: 120, served: 5000, etr: "Tonight".into(), utilities: vec![], peak: 300 }];
        data.outages.history = vec![(t - 7200, 300), (t - 3600, 200), (t, 120)];
        data.hazards.drought_month = vec![crate::hazards::Shape { label: "Development".into(), rings: vec![ring.clone()], lines: vec![], value: 4. }];
        data.hazards.drought_month_target = "Dec 2026".into();
        data.hazards.fire_days = vec![(3, vec![crate::hazards::Shape { label: "Wind / RH 40%".into(), rings: vec![ring.clone()], lines: vec![], value: 40. }]), (4, vec![crate::hazards::Shape { label: "Probability Too Low".into(), rings: vec![ring.clone()], lines: vec![], value: 0. }]), (5, vec![crate::hazards::Shape { label: "Dry thunderstorms 10%".into(), rings: vec![ring.clone()], lines: vec![], value: 10. }])];
        LiveCtx { data, settings, gen: 1, fp: (0, 0, 0, 0, 0), now }
 })
}
const FINISH_SUPPLIED_IDS:&[&str]=&[
    "G00003",
    "G00005",
    "G00010",
    "G00011",
    "G00028",
    "G00029",
    "G00044",
    "G00045",
    "G00047",
    "G00048",
    "G00051",
    "G00053",
    "G00056",
    "G00057",
    "G00059",
    "G00060",
    "G00098",
    "G00099",
    "G00153",
    "G00154",
    "G00232",
    "G00233",
    "G00234",
    "G00235",
    "G00236",
    "G00237",
    "G00238",
    "G00239",
    "G00240",
    "G00241",
    "G00242",
    "G00243",
    "G00244",
    "G00245",
    "G00246",
    "G00247",
    "G00292",
    "G00293",
    "G00294",
    "G00295",
    "G00296",
    "G00297",
    "G00298",
    "G00299",
    "G00300",
    "G00301",
    "G00302",
    "G00303",
    "G00304",
    "G00305",
    "G00306",
    "G00307",
    "G00308",
    "G00309",
    "G00310",
    "G00311",
    "G00312",
    "G00313",
    "G00314",
    "G00315",
    "G00316",
    "G00317",
    "G00318",
    "G00319",
    "G00320",
    "G00321",
    "G00322",
    "G00323",
    "G00324",
    "G00325",
    "G00326",
    "G00327",
    "G00328",
    "G00329",
    "G00330",
    "G00331",
    "G00332",
    "G00333",
    "G00334",
    "G00335",
    "G00336",
    "G00337",
    "G00338",
    "G00339",
    "G00340",
    "G00341",
    "G00342",
    "G00343",
    "G00344",
    "G00345",
    "G00346",
    "G00347",
    "G00348",
    "G00349",
    "G00350",
    "G00351",
    "G00352",
    "G00353",
    "G00354",
    "G00355",
    "G00382",
    "G00384",
    "G00388",
    "G00390",
    "G00395",
    "G00396",
    "G00397",
    "G00419",
    "G00420",
    "G00421",
    "G00443",
    "G00444",
    "G00445",
    "G00467",
    "G00468",
    "G00469",
    "G00587",
    "G00588",
    "G00589",
    "G00611",
    "G00612",
    "G00613",
    "G00635",
    "G00636",
    "G00637",
    "G00659",
    "G00660",
    "G00661",
    "G00777",
    "G00778",
    "G00835",
    "G00836",
    "G00867",
    "G00868",
    "G00869",
    "G00870",
    "G00871",
    "G00872",
    "G00873",
    "G00938",
    "G00939",
    "G00940",
    "G00941",
    "G00942",
    "G00943",
    "G00944",
    "G00945",
    "G00946",
    "G00947",
    "G00948",
    "G00949",
    "G00975",
    "G00976",
    "G01034",
    "G01035",
    "G01036",
    "G01037",
    "G01038",
    "G01039",
    "G01040",
    "G01041",
    "G01042",
    "G01043",
    "G01044",
    "G01045",
    "G01046",
    "G01047",
    "G01048",
    "G01049",
    "G01050",
    "G01051",
    "G01052",
    "G01053",
    "G01054",
    "G01055",
    "G01056",
    "G01058",
    "G01059",
    "G01060",
    "G01061",
    "G01062",
    "G01063",
    "G01064",
    "G01065",
    "G01066",
    "G01067",
    "G01068",
    "G01069",
    "G01070",
    "G01071",
    "G01072",
    "G01073",
    "G01074",
    "G01075",
    "G01076",
    "G01077",
    "G01078",
    "G01079",
    "G01080",
    "G01081",
    "G01082",
    "G01083",
    "G01084",
    "G01085",
    "G01086",
    "G01087",
    "G01088",
    "G01089",
    "G01090",
    "G01091",
    "G01092",
    "G01093",
    "G01094",
    "G01095",
    "G01096",
    "G01106",
    "G01107",
    "G01110",
    "G01112",
    "G01114",
    "G01116",
    "G01118",
    "G01122",
    "G01125",
    "G01126",
    "G01127",
    "G01128",
    "G01129",
    "G01131",
    "G01133",
    "G01134",
    "G01136",
    "G01137",
    "G03101",
    "G03102",
    "G03103",
    "G03104",
    "G03105",
    "G03107",
    "G04033",
    "G04034",
    "G04035",
    "G04036",
    "G04037",
    "G04038",
    "G04039",
    "G04040",
    "G04041",
    "G04042",
    "G04043",
    "G04044",
    "G04045",
    "G04046",
    "G04047",
    "G04048",
    "G04049",
    "G04050",
    "G04051",
    "G04052",
    "G04053",
    "G04054",
    "G04055",
    "G04056",
    "G04057",
    "G04058",
    "G04059",
    "G04060",
    "G04061",
    "G04062",
    "G04063",
    "G04064",
    "G04388",
    "G04389",
    "G04390",
    "G05451",
    "G05452",
    "G05453",
    "G05454",
    "G05455",
    "G05456",
    "G05457",
    "G05458",
    "G05459",
    "G05460",
    "G05461",
    "G05462",
    "G05493",
    "G05494",
    "G05495",
    "G05496",
    "G05497",
    "G05498",
    "G05499",
    "G05500",
    "G05501",
    "G05502",
    "G05503",
    "G05504",
    "G05505",
    "G05506",
    "G05507",
    "G05508",
    "G05509",
    "G05510",
    "G05511",
    "G05512",
    "G05513",
    "G05514",
    "G05515",
    "G05516",
    "G05517",
    "G05518",
    "G05520",
    "G05521",
    "G05522",
    "G05523",
    "G05524",
    "G05525",
    "G05526",
    "G05527",
    "G06053",
    "G06054",
    "G06059",
    "G06060",
    "G06061",
    "G06062",
    "G06107",
    "G06108",
    "G06109",
    "G06110",
    "G06111",
    "G06112",
    "G06113",
    "G06114",
    "G06115",
    "G06116",
    "G06117",
    "G06118",
    "G06119",
    "G06120",
    "G06125",
    "G06126",
    "G06127",
    "G06128",
    "G06130",
    "G06131",
    "G06133",
    "G06134",
    "G06135",
    "G06136",
    "G06137",
    "G06138",
    "G06139",
    "G06140",
    "G06545",
    "G06546",
    "G06547",
    "G06548",
    "G06549",
    "G06551",
    "G07057",
    "G07058",
    "G07059",
    "G07060",
    "G07061",
    "G07062",
    "G07063",
    "G07064",
    "G08018",
    "G08019",
    "G08020",
    "G08021",
    "G08022",
    "G08023",
    "G08024",
    "G08025",
    "G08026",
    "G08027",
    "G08028",
    "G08029",
    "G08030",
    "G08031",
    "G08032",
    "G08033",
];
fn finish_planner(s:Spec)->bool {s.title.starts_with("Day planner (one day) (")}
fn finish_planner_contract(s:Spec,f:&Frame)->bool {
 if !finish_planner(s){return true;}
 ["High / low","Conditions","Rain","Wind","UV","Sunset"].iter().all(|label|f.values.iter().any(|d|d.label==*label&&!d.value.trim().is_empty()))
}
fn finish_planner_input(s:Spec)->Input {
 let fields=[("High / low","55°F / 38°F"),("Conditions","Partly cloudy"),("Rain","20%"),("Wind","SW 8–15 mph"),("UV","2 • Low"),("Sunset","4:29 PM EST")];
 let f=Frame{valid:finish_scalar_valid(s),heading:"SAMPLE • One-day planner".into(),note:"SAMPLE ONLY • Supplied home-point forecast, UV and sunset • County conditions vary • Not for broadcast".into(),unit:"°F • % • mph • UV index • local time".into(),values:fields.into_iter().map(|(label,value)|Datum{label:label.into(),value:value.into()}).collect(),..Default::default()};
 Input{id:s.id.into(),scope:s.scope.into(),period:s.period.into(),reviewed:true,source:"SAMPLE ONLY • Synthetic supplied day-planner fields".into(),issued:"SAMPLE issue • Dec 03, 2026 12Z".into(),frames:vec![f]}
}
fn finish_supplied_sample(s:Spec,d:&mut GraphicDoc)->bool {
 if !FINISH_SUPPLIED_IDS.contains(&s.id){return false;}
 let c=finish_preview_context();let mut payloads=Vec::new();
 for page in 0..s.pages.max(1) {
  let mut p=if finish_planner(s){finish_planner_input(s)}else{let Some(p)=produce(s,page,c)else{return false;};p};
  if !finish_planner(s){
   p.source=cut(format!("SAMPLE ONLY • Synthetic input • {}",p.source),240);p.issued="SAMPLE issue • Dec 03, 2026 12Z".into();
   for f in &mut p.frames {
    f.valid=cut(format!("SAMPLE • {}",f.valid),100);f.note=cut(format!("SAMPLE ONLY • Not for broadcast • {}",f.note),400);
    if let Some(sc)=&mut f.scene {for panel in &mut sc.panels{panel.valid=f.valid.clone();panel.detail=cut(format!("SAMPLE ONLY • {}",panel.detail),150);}}
   }
  }
  let raw=serde_json::to_string(&p).unwrap();if checked(s,&raw).is_none(){return false;}
  let field=if s.pages>1{format!("payload_{page}")}else{"payload".into()};payloads.push((format!("{}.{field}",prefix(s)),raw));
 }
 d.data_overrides.extend(payloads);
 d.data_overrides.extend([(format!("{}.source",prefix(s)),"SAMPLE ONLY • Synthetic supplied inputs • Not for broadcast".into()),(format!("{}.subtitle",prefix(s)),format!("SAMPLE • {}",purpose_subtitle(s))),(format!("{}.note",prefix(s)),"SAMPLE ONLY • Supplied synthetic input • Not for broadcast".into())]);true
}
fn finish_planner_draw(pm:&mut Pixmap,g:&mut GlyphCache,font:&str,f:&Frame,r:(f32,f32,f32,f32),compact:bool){
 let value=|label:&str|f.values.iter().find(|v|v.label==label).map(|v|v.value.as_str()).unwrap_or(reference::MISSING);let condition=value("Conditions");let u=draw_scale();
 if compact {
  let side=r.3.min(90.);super::city_forecast::draw_map(pm,Transform::from_translate((r.0+5.)*u,(r.1+5.)*u),None,side*u,side*u,&format!("set:cityforecast-icon:{}",super::weather_word::icon_for(condition,false)),1.);
  text(pm,g,font,&format!("{} • {}",condition,value("High / low")),(r.0+side+18.,r.1+2.,r.2-side-25.,r.3*0.46),32.,"#FFFFFF");
  text(pm,g,font,&format!("Rain {} • Wind {} • UV {} • Sunset {}",value("Rain"),value("Wind"),value("UV"),value("Sunset")),(r.0+side+18.,r.1+r.3*0.51,r.2-side-25.,r.3*0.44),25.,"#70D5EF");return;
 }
 let top=r.3*0.43;panel(pm,(r.0+4.,r.1+4.,r.2-8.,top-8.),"#19334E");let side=(top*0.77).min(r.2*0.31);
 super::city_forecast::draw_map(pm,Transform::from_translate((r.0+20.)*u,(r.1+(top-side)*0.5)*u),None,side*u,side*u,&format!("set:cityforecast-icon:{}",super::weather_word::icon_for(condition,false)),1.);
 let x=r.0+r.2*0.36;let width=r.2*0.61;text(pm,g,font,condition,(x,r.1+top*0.13,width,top*0.23),38.,"#70D5EF");text(pm,g,font,value("High / low"),(x,r.1+top*0.40,width,top*0.42),74.,"#FFFFFF");
 let gap=12.;let cw=(r.2-gap)/2.;let ch=(r.3-top-gap)/2.;
 for (i,label) in ["Rain","Wind","UV","Sunset"].iter().enumerate(){let x=r.0+(i%2)as f32*(cw+gap);let y=r.1+top+(i/2)as f32*(ch+gap);panel(pm,(x+3.,y+3.,cw-6.,ch-6.),"#19334E");text(pm,g,font,label,(x+18.,y+ch*0.10,cw-36.,ch*0.24),26.,"#70D5EF");text(pm,g,font,value(label),(x+18.,y+ch*0.44,cw-36.,ch*0.40),42.,"#FFFFFF");}
}
#[cfg(test)]
mod finish_supplied_tests {
 use super::*;
 #[test]
 fn selected_supplied_samples_are_valid_and_explicitly_synthetic(){
  let mut count=0;
  for &s in SPECS.iter().filter(|s|FINISH_SUPPLIED_IDS.contains(&s.id)){
   let mut doc=build(s.key).unwrap();assert!(finish_supplied_sample(s,&mut doc),"{} {}",s.id,s.title);
   for (_,raw) in doc.data_overrides.iter().filter(|(k,_)|k.contains(".payload")) {let p=checked(s,raw).expect(s.id);assert!(p.source.starts_with("SAMPLE ONLY"));assert!(p.frames.iter().all(|f|f.note.contains("SAMPLE ONLY")));}
   count+=1;
  }
  assert_eq!(count,384);
 }
 #[test]
 fn day_planner_requires_uv_and_sunset_as_well_as_weather_fields(){
  let s=*SPECS.iter().find(|s|finish_planner(**s)).unwrap();let p=finish_planner_input(s);assert!(checked(s,&serde_json::to_string(&p).unwrap()).is_some());
  for label in ["High / low","Conditions","Rain","Wind","UV","Sunset"]{let mut missing=p.clone();missing.frames[0].values.retain(|v|v.label!=label);assert!(checked(s,&serde_json::to_string(&missing).unwrap()).is_none(),"{label}");}
 }
}
