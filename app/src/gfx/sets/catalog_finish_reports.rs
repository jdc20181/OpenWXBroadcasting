// Purpose-specific observed-report maps/lists. Inputs remain supplied; these fixtures are synthetic.
#[derive(Clone,Copy,PartialEq,Eq)]
enum FinishReport { Storm, Local, Flood, SnowMap, RainTop, Gust, Hail, SnowTop, ViewerRain, ViewerSnow }
fn finish_report(s:Spec)->Option<FinishReport>{Some(match base_title(s.title){
 "Storm reports map"=>FinishReport::Storm,"Local storm reports list"=>FinishReport::Local,"Flood reports and rainfall"=>FinishReport::Flood,"Snow totals observed map"=>FinishReport::SnowMap,"Rain gauge leaderboard"=>FinishReport::RainTop,"Peak wind gusts reported"=>FinishReport::Gust,"Largest hail reported"=>FinishReport::Hail,"Snow totals leaderboard"=>FinishReport::SnowTop,"Rain gauge reports from viewers"=>FinishReport::ViewerRain,"Snow totals from viewers"=>FinishReport::ViewerSnow,_=>return None,
})}
fn finish_report_top(s:Spec)->bool {matches!(finish_report(s),Some(FinishReport::RainTop|FinishReport::SnowTop))}
fn finish_report_contract(s:Spec,f:&Frame)->bool {
 let Some(kind)=finish_report(s)else{return true;};
 if s.kind==Kind::Map {
  let Some(sc)=&f.scene else{return false;};let Some(panel)=sc.panels.first()else{return false;};let Some(points)=&panel.points else{return false;};
  if sc.panels[0].counties.as_ref().is_some_and(|c|!c.is_empty())||sc.legend_title.contains("Supplied units")||board::bands(sc).iter().any(|b|b.label.starts_with("SAMPLE class")){return false;}
  if points.is_empty(){return true;}
  if matches!(kind,FinishReport::Gust|FinishReport::Hail|FinishReport::ViewerSnow)&&panel.summary.as_ref().is_none_or(|rows|rows.is_empty()){return false;}
  if kind==FinishReport::Hail&&panel.summary.as_ref().is_none_or(|rows|rows.iter().any(|(_,value)|!["softball","baseball","tennis","golf","quarter","penny","marble","pea","coin","ball"].iter().any(|word|value.to_ascii_lowercase().contains(word)))){return false;}
  let unit=if kind==FinishReport::Gust{"mph"}else{"in"};
  if matches!(kind,FinishReport::Storm|FinishReport::Flood){return true;}
  matches!(sc.palette,board::Palette::RainTotal|board::Palette::SnowTotal)||sc.legend_title.split_whitespace().any(|v|v==unit)||points.iter().all(|p|p.label.contains(&format!(" {unit}")))
 }else if s.kind==Kind::Table {
  if f.columns.len()==1&&f.columns[0]=="Status"&&f.rows.len()==1{return true;}
  if kind==FinishReport::Local{return f.columns.iter().any(|c|c=="Time")&&f.columns.iter().any(|c|c=="Type")&&f.columns.iter().any(|c|c=="Source");}
  f.columns.iter().any(|c|c.contains("(in)")||c.contains("inches"))&&f.rows.iter().all(|row|row.get(2).and_then(|v|v.parse::<f32>().ok()).is_some_and(|v|v.is_finite()&&v>=0.))
 }else{false}
}
fn finish_report_valid(s:Spec)->String {
 use chrono::Datelike;
 let end=chrono::DateTime::parse_from_rfc3339("2026-12-03T12:00:00Z").unwrap();
 let start=match s.period {
  "Month to date"=>end.with_day(1).unwrap()-chrono::Duration::hours(12),
  "Year to date"=>end.with_month(1).unwrap().with_day(1).unwrap()-chrono::Duration::hours(12),
  "Today"=>end-chrono::Duration::hours(12),
  _=>{let n=s.period.split_whitespace().find_map(|v|v.parse::<i64>().ok()).unwrap_or(24);end-chrono::Duration::hours(n*if s.period.contains("day"){24}else{1})}
 };
 format!("SAMPLE • {}–{} UTC",start.format("%b %d %H:%M"),end.format("%b %d %H:%M"))
}
fn finish_report_frame(s:Spec,kind:FinishReport)->Frame {
 let valid=finish_report_valid(s);let viewer=matches!(kind,FinishReport::ViewerRain|FinishReport::ViewerSnow);
 let mut f=Frame{valid:valid.clone(),heading:format!("SAMPLE • {}",base_title(s.title)),note:if viewer{"SAMPLE ONLY • Community measurements • Not official gauges • Supplied, unverified examples"}else{"SAMPLE ONLY • Supplied synthetic reports • UTC times • Reports can be revised • Not for broadcast"}.into(),unit:if kind==FinishReport::Gust{"mph"}else if matches!(kind,FinishReport::Storm|FinishReport::Local){"Reported event type"}else{"in"}.into(),..Default::default()};
 let towns=if s.scope=="National"{vec![("Seattle",-122.33,47.60),("Denver",-104.99,39.74),("Chicago",-87.63,41.88),("New York",-74.00,40.71),("Dallas",-96.80,32.78),("Miami",-80.19,25.76),("Los Angeles",-118.24,34.05),("Portland",-122.68,45.52),("Boston",-71.06,42.36),("Atlanta",-84.39,33.75)]}else{vec![("Riverton",-86.931,38.392),("Oakdale",-86.956,38.299),("Millbrook",-86.862,38.225),("Cedar Hill",-86.697,38.317),("Pine Grove",-87.003,38.414),("Maple Ridge",-87.037,38.246),("Fairview",-86.776,38.383),("Lakeside",-86.812,38.445),("Brookfield",-86.920,38.480),("Elm Creek",-86.922,38.195)]};
 if s.kind==Kind::Table {
  if kind==FinishReport::Local {
   f.columns=["Time","Type","Location","Magnitude","Source"].map(str::to_string).to_vec();
   f.rows=towns.iter().take(7).enumerate().map(|(i,(name,_,_))|vec![format!("Dec 03 {:02}:00Z",10-i),["Tornado","Hail","Wind"][i%3].into(),(*name).into(),["Not rated","1.75 in","65 mph"][i%3].into(),"SAMPLE spotter".into()]).collect();
  }else {
   let snow=kind==FinishReport::SnowTop;let n=if finish_report_top(s){10}else{7};f.columns=["Rank","Town",if snow{"Snow (in)"}else{"Rain (in)"},"Time (UTC)","Source"].map(str::to_string).to_vec();
   let amounts=[10.0,8.5,7.0,5.5,4.0,3.0,2.0,1.5,1.0,0.5];
   f.rows=towns.iter().take(n).enumerate().map(|(i,(name,_,_))|vec![(i+1).to_string(),(*name).into(),format!("{:.2}",amounts[i]),format!("Dec 03 {:02}:00Z",10-i),if viewer{"SAMPLE viewer"}else{"SAMPLE gauge"}.into()]).collect();
   f.note=format!("SAMPLE ONLY • Top {n} of {n} supplied synthetic totals • {}",if viewer{"Viewer measurements, not official gauges"}else{"Individual reports, not interpolated areas"});
  }
  return f;
 }
 let mut sc=board::empty(Layout::Single);sc.reviewed=true;sc.scope=default_scope(s,&Settings::default());
 let labels:&[(&str,&str)]=match kind {
  FinishReport::Storm=>&[("Tornado report","#E61E28"),("Hail report","#28C850"),("Wind / damage report","#2878F0")],
  FinishReport::Flood=>&[("Rain-total report (in)","#2878F0"),("Flood report","#2EC4D6")],
  FinishReport::Gust=>&[("<40 mph","#4E79A7"),("40–<58 mph","#71B9CD"),("58–<75 mph","#E69849"),("75 mph+","#C96358")],
  FinishReport::Hail=>&[("<1 in","#28C850"),("1–<2 in","#E8D449"),("2–<3 in","#E69849"),("3 in+","#B52643")],_=>&[],
 };
 sc.palette=if matches!(kind,FinishReport::SnowMap|FinishReport::ViewerSnow){board::Palette::SnowTotal}else{board::Palette::Category};
 sc.legend=labels.iter().map(|(label,color)|board::Band{label:(*label).into(),color:(*color).into()}).collect();
 sc.legend_title=match kind{FinishReport::Storm=>"Supplied report type • Not warnings",FinishReport::Flood=>"Report type • Rain totals (in) in labels",FinishReport::Gust=>"Reported peak gust • mph",FinishReport::Hail=>"Reported hail diameter • in • Object comparisons in list",_=>"Reported snowfall • in"}.into();
 sc.panels[0].title=f.heading.clone();sc.panels[0].valid=valid;sc.panels[0].detail=f.note.chars().take(150).collect();sc.panels[0].headline="7 supplied reports • No area interpolation".into();sc.panels[0].summary_title=if kind==FinishReport::Gust{"Top gusts"}else if kind==FinishReport::Hail{"Hail / object comparison"}else{"Supplied reports"}.into();
 let mut points=Vec::new();let mut summary=Vec::new();
 for (i,(town,lon,lat)) in towns.iter().take(7).enumerate(){
  let (category,amount,description)=match kind {
   FinishReport::Storm=>(i%3,None,["Tornado • unrated","Hail • 1.75 in","Wind • 65 mph"][i%3].to_string()),
   FinishReport::Flood=>if i<4{(0,None,format!("{:.1} in rain",[0.5,1.5,2.5,3.5][i]))}else{(1,None,"Flood report".into())},
   FinishReport::Gust=>{let v=[90.,80.,70.,65.,55.,45.,35.][i];([3,3,2,2,1,1,0][i],None,format!("{v:.0} mph"))},
   FinishReport::Hail=>{let v=[4.,2.75,2.5,1.75,1.,0.75,0.5][i];([3,2,2,1,1,0,0][i],None,format!("{v:.2} in • {}",["Softball","Baseball","Tennis ball","Golf ball","Quarter","Penny","Marble"][i]))},
   _=>{let v=[10.,8.5,7.,5.5,4.,3.,2.][i];(0,Some(v),format!("{v:.1} in"))}
  };
  points.push(board::ReportPoint{id:format!("SAMPLE-{}-{i}",s.id),lon:*lon,lat:*lat,label:format!("{town} • {description}"),category,value:amount});summary.push((format!("{}. {town}",i+1),description));
 }
 sc.panels[0].points=Some(points);sc.panels[0].summary=Some(summary);f.scene=Some(sc);f
}
fn finish_reports_sample(s:Spec,d:&mut GraphicDoc)->bool {
 let kind=finish_report(s);let swath=s.title.starts_with("Hail size estimate map (")||s.title.starts_with("Rotation tracks (");if kind.is_none()&&!swath{return false;}
 let f=if let Some(kind)=kind{finish_report_frame(s,kind)}else{let mut f=Frame::default();finish_scalar_sample(s,&mut f);f};
 let p=Input{id:s.id.into(),scope:s.scope.into(),period:s.period.into(),reviewed:true,source:"SAMPLE ONLY • Supplied synthetic reports / estimated fields • Not live data".into(),issued:"SAMPLE issue • Dec 03, 2026 12Z".into(),frames:vec![f]};let raw=serde_json::to_string(&p).unwrap();
 if checked(s,&raw).is_none(){return false;}
 d.data_overrides.extend([(format!("{}.payload",prefix(s)),raw),(format!("{}.source",prefix(s)),p.source),(format!("{}.subtitle",prefix(s)),format!("SAMPLE • {}",purpose_subtitle(s))),(format!("{}.note",prefix(s)),p.frames[0].note.clone())]);true
}
fn finish_report_strip(pm:&mut Pixmap,g:&mut GlyphCache,font:&str,f:&Frame,r:(f32,f32,f32,f32)){
 if f.columns.len()==1&&f.columns[0]=="Status" {let status=f.rows.first().and_then(|r|r.first()).map(String::as_str).unwrap_or(reference::MISSING);text(pm,g,font,status,r,28.,"#FFFFFF");return;}
 let total=f.rows.len();let names=f.rows.iter().take(3).map(|row|f.columns.iter().zip(row).map(|(a,b)|format!("{a}: {b}")).collect::<Vec<_>>().join(" • ")).collect::<Vec<_>>().join(" | ");
 text(pm,g,font,&format!("{} shown of {total} supplied • {}",total.min(3),f.valid),(r.0,r.1,r.2,r.3*0.28),22.,"#70D5EF");text(pm,g,font,&names,(r.0,r.1+r.3*0.32,r.2,r.3*0.65),25.,"#FFFFFF");
}
#[cfg(test)]
mod finish_report_tests {
 use super::*;
 #[test]
 fn report_products_require_points_or_unit_labelled_lists_and_preserve_empty_results(){
  let mut kinds=std::collections::HashSet::new();
  for &s in SPECS.iter().filter(|s|finish_report(**s).is_some()) {
   let kind=finish_report(s).unwrap();if !kinds.insert(kind as u8){continue;}
   let mut doc=build(s.key).unwrap();assert!(finish_reports_sample(s,&mut doc),"{}",s.id);let raw=&doc.data_overrides.iter().find(|(k,_)|k==&format!("{}.payload",prefix(s))).unwrap().1;let p=checked(s,raw).expect(s.id);let mut wrong=p.clone();
   if s.kind==Kind::Map{let sc=wrong.frames[0].scene.as_mut().unwrap();sc.panels[0].points=None;assert!(checked(s,&serde_json::to_string(&wrong).unwrap()).is_none());let mut empty=p.clone();empty.frames[0].scene.as_mut().unwrap().panels[0].points=Some(vec![]);empty.frames[0].scene.as_mut().unwrap().panels[0].headline="0 reports • Reviewed empty".into();empty.frames[0].scene.as_mut().unwrap().panels[0].summary=Some(vec![("None reported".into(),"Selected period".into())]);assert!(checked(s,&serde_json::to_string(&empty).unwrap()).is_some());}
   else{wrong.frames[0].columns.iter_mut().for_each(|c|*c="Generic class".into());assert!(checked(s,&serde_json::to_string(&wrong).unwrap()).is_none());}
   if kind==FinishReport::Hail{let mut no_comparison=p.clone();for (_,value) in no_comparison.frames[0].scene.as_mut().unwrap().panels[0].summary.as_mut().unwrap(){*value="1.75 in".into();}assert!(checked(s,&serde_json::to_string(&no_comparison).unwrap()).is_none());}
   if finish_report_top(s){assert_eq!(p.frames[0].rows.len(),10);}
  }
  assert_eq!(kinds.len(),10);
 }
 #[test]
 fn observed_report_sample_dates_start_at_month_or_year_boundary(){
  let mut s=*SPECS.iter().find(|s|finish_report(**s).is_some()).unwrap();s.period="Month to date";assert!(finish_report_valid(s).contains("Dec 01 00:00"));s.period="Year to date";assert!(finish_report_valid(s).contains("Jan 01 00:00"));
 }
}
