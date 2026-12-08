// Supplied climate/outlook fields and snow-plus-ice masks; synthetic previews, no weather derivation.
fn finish_outlook(s:Spec)->bool {matches!(base_title(s.title),"Snow and ice combined map"|"Climate at a glance"|"Monthly recap"|"CPC temperature outlook"|"CPC precipitation outlook"|"Season outlook") || (base_title(s.title)=="Drought outlook"&&matches!(s.period,"Next month"|"Next 3 months"))}
fn finish_outlook_contract(s:Spec,f:&Frame)->bool {
 if s.kind==Kind::SnowIceMap {
  let Some(sc)=&f.scene else{return false;};
  return sc.palette==board::Palette::Category&&sc.panels.first().is_some_and(|p|p.ice_hatch_counties.as_ref().is_some_and(|ids|p.counties.as_ref().is_some_and(|fills|ids.iter().all(|id|fills.contains_key(id)))))&&sc.legend.iter().any(|b|b.label=="Pink / hatch: ice >=0.10 in")&&sc.legend_title.contains("Snowfall")&&f.unit=="in";
 }
 if matches!(base_title(s.title),"Climate at a glance"|"Monthly recap") {
  return f.columns.len()==4&&f.rows.len()>=3&&f.note.contains("1991–2020")&&f.rows.iter().any(|r|r.iter().any(|v|v.contains("°F")))&&f.rows.iter().any(|r|r.iter().any(|v|v.contains(" in")))&&(!s.title.starts_with("Climate at a glance")||f.columns[3].contains("131"));
 }
 true
}
fn finish_outlook_valid(s:Spec)->String {
 let interval=match s.period {
 "6-10 day"=>"Dec 09–13, 2026","8-14 day"=>"Dec 11–17, 2026","Week 3-4"=>"Dec 18–31, 2026","Next month"=>"Jan 01–31, 2027","Next 3 months"=>"Jan 01–Mar 31, 2027",
 "Spring"=>"Mar 01–May 31, 2027","Summer"=>"Jun 01–Aug 31, 2027","Fall"=>"Sep 01–Nov 30, 2027","Winter"=>"Dec 01, 2026–Feb 28, 2027",_=>return finish_scalar_valid(s),
 };format!("SAMPLE • {interval}")
}
fn finish_outlook_frame(s:Spec)->Frame {
 let mut f=Frame{heading:format!("SAMPLE • {}",base_title(s.title)),valid:finish_outlook_valid(s),note:"SAMPLE ONLY • Supplied synthetic fields • Not an issued NOAA product".into(),unit:"%".into(),..Default::default()};
 if matches!(base_title(s.title),"Climate at a glance"|"Monthly recap") {
  let months=["January","February","March","April","May","June","July","August","September","October","November","December"];let i=months.iter().position(|m|*m==s.period).unwrap();let temp=[32.,36.,47.,58.,67.,76.,79.,78.,71.,59.,47.,36.][i];let snow=if i<3||i==11{2.5}else{0.};
  f.valid=format!("SAMPLE • {} 2025 • Complete month",s.period);f.unit="°F / in".into();
  if s.title.starts_with("Climate at a glance") {
   f.columns=["Metric","2025 value","Normal","Rank / 131"].map(str::to_string).to_vec();
   f.rows=vec![vec!["Mean temp".into(),format!("{temp:.1}°F"),format!("{:.1}°F",temp-2.),"21 warmest".into()],vec!["Precipitation".into(),"4.25 in".into(),"3.50 in".into(),"36 wettest".into()]];
   f.rows.push(vec!["Rank series".into(),"1895–2025".into(),"131 years".into(),"1 = highest".into()]);
   f.note="SAMPLE ONLY • Supplied monthly ranks • Rank 1 = warmest/wettest • 131 matched months, 1895–2025 • Normal 1991–2020".into();
  } else {
   f.columns=["Metric","2025 value","Normal","Departure"].map(str::to_string).to_vec();
   f.rows=vec![vec!["Mean temp".into(),format!("{temp:.1}°F"),format!("{:.1}°F",temp-2.),"+2.0°F".into()],vec!["Precipitation".into(),"4.25 in".into(),"3.50 in".into(),"+0.75 in".into()],vec!["Snowfall".into(),format!("{snow:.1} in"),format!("{:.1} in",if snow>0.{2.}else{0.}),if snow>0.{"+0.5 in"}else{"0.0 in"}.into()],vec!["Highest temp".into(),format!("{:.0}°F",temp+22.),"—".into(),"Day 14".into()],vec!["Lowest temp".into(),format!("{:.0}°F",temp-23.),"—".into(),"Day 06".into()],vec!["Wettest day".into(),"1.40 in".into(),"—".into(),"Day 22".into()]];
   f.note="SAMPLE ONLY • Supplied monthly totals, means and daily extremes • Normal 1991–2020 • Departures supplied, not calculated".into();
  }
  return f;
 }
 let mut sc=board::empty(Layout::Single);sc.reviewed=true;sc.scope=default_scope(s,&Settings::default());
 let snow=s.kind==Kind::SnowIceMap;let drought=base_title(s.title)=="Drought outlook";let precip=base_title(s.title)=="CPC precipitation outlook";let seasonal=base_title(s.title)=="Season outlook";
 if snow {
  let mut refsc=board::empty(Layout::Single);refsc.palette=board::Palette::SnowTotal;sc.legend=board::bands(&refsc);sc.legend.push(board::Band{label:"Pink / hatch: ice >=0.10 in".into(),color:"#FF85D1".into()});sc.legend_title="Snowfall • in • Pink diagonal hatch = supplied ice >=0.10 in".into();f.unit="in".into();f.note="SAMPLE ONLY • Supplied snowfall bands and independent ice-glaze mask • Hatching threshold 0.10 in • Not a live forecast".into();
  if s.period=="Storm total"{f.valid="SAMPLE • Storm total • Dec 03 12Z–Dec 06 12Z".into();}
 } else if drought {
  sc.legend=[("Drought persists","#9B6C3D"),("Drought improves","#D2B48C"),("Drought removal likely","#4BA04B"),("Drought development likely","#FFDE63"),("No drought indicated","#E9EFF3")].map(|(label,color)|board::Band{label:label.into(),color:color.into()}).to_vec();sc.legend_title="Supplied drought outlook categories • Not drought severity".into();f.unit="Outlook category".into();
 } else {
  sc.legend=[("Below normal","#389FDC"),("Near normal","#A0A0A0"),("Above normal","#DA5731"),("Equal chances","#FFFFFF")].map(|(label,color)|board::Band{label:label.into(),color:color.into()}).to_vec();if precip{sc.legend[0].color="#B97532".into();sc.legend[2].color="#338B58".into();}
  sc.legend_title=format!("Favored {} category • Probability, not amount",if precip{"precipitation"}else{"temperature"});f.note="SAMPLE ONLY • Supplied favored-category probabilities • Normal 1991–2020 • Equal chances is not near normal • Not an amount".into();
 }
 sc.panels[0].title=f.heading.chars().take(84).collect();sc.panels[0].valid=f.valid.clone();sc.panels[0].detail=if snow{"SAMPLE ONLY • Snow totals plus independent ice mask • Pink hatching marks ice >=0.10 in".into()}else if seasonal{"SAMPLE ONLY • Temperature: warmer favored • Precipitation: equal chances • Normal 1991–2020".into()}else{f.note.chars().take(130).collect()};
 let bins=if snow{sc.legend.len()-1}else{sc.legend.len()};
 if let Some(all)=crate::map::boundaries::counties_named(){let chosen=board::selected(&all,&sc.scope);sc.panels[0].counties=Some(chosen.iter().enumerate().map(|(i,c)|(c.fips.clone(),if seasonal{2}else{i%bins})).collect());if snow{sc.panels[0].ice_hatch_counties=Some(chosen.iter().enumerate().filter(|(i,_)|i%3==0).map(|(_,c)|c.fips.clone()).collect());}}
 if snow {sc.panels[0].headline="Pink / = ice >=0.10 in".into();}
 else if !drought {
  sc.panels[0].summary_title=if seasonal{"Season in plain words"}else{"Favored category • Chance"}.into();
  let cat=["Below 40%","Near 40%","Above 50%","Equal chances"];
  let rows=if seasonal{vec![("Temperature".into(),"Warmer favored (50%)".into()),("Precipitation".into(),"Equal chances".into()),("Meaning".into(),"Period average, not every day".into())]}else{vec![("SAMPLE area 1".into(),cat[0].into()),("SAMPLE area 2".into(),cat[1].into()),("SAMPLE area 3".into(),cat[2].into()),("SAMPLE area 4".into(),cat[3].into())]};
  sc.panels[0].summary=Some(rows);
 }
 f.scene=Some(sc);f
}
fn finish_outlooks_sample(s:Spec,d:&mut GraphicDoc)->bool {
 if !finish_outlook(s){return false;}
 let p=Input{id:s.id.into(),scope:s.scope.into(),period:s.period.into(),reviewed:true,source:"SAMPLE ONLY • Supplied synthetic climate/outlook fields • Not live data".into(),issued:"SAMPLE issue • Dec 03, 2026 12Z".into(),frames:vec![finish_outlook_frame(s)]};let k=prefix(s);
 d.data_overrides=vec![(format!("{k}.payload"),serde_json::to_string(&p).unwrap()),(format!("{k}.source"),p.source.clone()),(format!("{k}.note"),p.frames[0].note.clone()),(format!("{k}.subtitle"),format!("SAMPLE • {} • {}",s.scope,s.period))];true
}
#[cfg(test)]
mod finish_outlook_tests {
 use super::*;
 #[test]
 fn all_outlook_period_scope_and_format_samples_pass_exact_payload_contract(){let mut n=0;for &s in SPECS.iter().filter(|s|finish_outlook(**s)){let mut d=build(s.key).unwrap();sample(&mut d);let raw=&d.data_overrides.iter().find(|(k,_)|k==&format!("{}.payload",prefix(s))).unwrap().1;assert!(checked(s,raw).is_some(),"{}",s.key);n+=1;}assert_eq!(n,392);}
 #[test]
 fn snow_ice_missing_mask_is_not_reviewed_zero_and_malformed_masks_are_rejected(){let &s=SPECS.iter().find(|s|s.kind==Kind::SnowIceMap).unwrap();let mut f=finish_outlook_frame(s);assert!(finish_outlook_contract(s,&f));f.scene.as_mut().unwrap().panels[0].ice_hatch_counties=None;assert!(!finish_outlook_contract(s,&f));let sc=f.scene.as_mut().unwrap();sc.panels[0].ice_hatch_counties=Some(vec![]);assert!(board::parse(&serde_json::to_string(sc).unwrap(),Layout::Single).is_some());sc.panels[0].ice_hatch_counties=Some(vec!["bad".into()]);assert!(board::parse(&serde_json::to_string(sc).unwrap(),Layout::Single).is_none());sc.reviewed=false;assert!(board::parse(&serde_json::to_string(sc).unwrap(),Layout::Single).unwrap().panels[0].ice_hatch_counties.is_none());}
}
