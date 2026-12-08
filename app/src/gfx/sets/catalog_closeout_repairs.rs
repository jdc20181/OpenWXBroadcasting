// Presentation-only closeout repairs. All estimates, periods and weather remain supplied.
fn snow_range(s:Spec)->bool {s.title.starts_with("Snow range (low / likely / high)")}
fn dayparts(s:Spec)->bool {s.title.starts_with("Morning / afternoon / evening")}
fn cloud_hours(s:Spec)->Option<usize> {if !s.title.starts_with("Cloud cover timeline"){return None;}s.period.split_whitespace().find_map(|v|v.parse().ok())}
fn closeout_contract(s:Spec,f:&Frame)->bool {
    if !purpose4_contract(s,f)||!tally_contract(s,f)||!finish_scalar_contract(s,f){return false;}
    if s.title=="Snow timeline" && ["Starts","Peaks","Ends"].iter().any(|label|!f.values.iter().any(|v|v.label==*label&&!v.value.trim().is_empty())){return false;}
    if snow_range(s) {
        if f.unit!="in" || f.columns.len()!=4 || f.rows.is_empty() || !f.amount_axis_max.is_finite() || f.amount_axis_max<=0. {return false;}
        for row in &f.rows {
            if row.len()!=4 || row[0].trim().is_empty(){return false;}
            let v:Option<Vec<f32>>=row[1..].iter().map(|v|v.parse::<f32>().ok()).collect();let Some(v)=v else{return false;};
            if v.iter().any(|v|!v.is_finite()||*v<0.||*v>f.amount_axis_max)||v[0]>v[1]||v[1]>v[2]{return false;}
        }
    }
    if let Some(hours)=cloud_hours(s) {
        if f.series.len()!=1 || f.series[0].unit!="%" || f.series[0].labels.len()!=hours || f.series[0].labels.iter().collect::<std::collections::HashSet<_>>().len()!=hours || f.series[0].values.iter().flatten().any(|v|!(0.0..=100.).contains(v)){return false;}
    }
    true
}
fn snow_range_draw(pm:&mut Pixmap,g:&mut GlyphCache,font:&str,f:&Frame,r:(f32,f32,f32,f32),compact:bool) {
    let n=f.rows.len().max(1);let cw=if compact{r.2/n as f32}else{r.2};let ch=if compact{r.3}else{r.3/n as f32};
    for (i,row) in f.rows.iter().enumerate(){let x=r.0+if compact{i as f32*cw}else{0.};let y=r.1+if compact{0.}else{i as f32*ch};
        panel(pm,(x+2.,y+2.,cw-4.,ch-4.),if i%2==0{"#19334E"}else{"#142B43"});
        text(pm,g,font,&row[0],(x+10.,y+3.,cw-20.,ch*0.26),if compact{18.}else{27.},"#FFFFFF");
        let caption=format!("Low {} • Likely {} • High {} in",row[1],row[2],row[3]);
        text(pm,g,font,&caption,(x+10.,y+ch*0.29,cw-20.,ch*0.28),if compact{16.}else{24.},"#B9C9D8");
        let v:Vec<f32>=row[1..].iter().map(|v|v.parse().unwrap_or(0.)).collect();let left=x+16.;let width=cw-32.;let axis=y+ch*0.79;
        panel(pm,(left,axis,width,2.),"#48657D");
        let rgb=crate::grid::snow_total_rgb(v[1]);let range_color=format!("#{:02X}{:02X}{:02X}",rgb[0],rgb[1],rgb[2]);
        panel(pm,(left+width*v[0]/f.amount_axis_max,axis-3.,(width*(v[2]-v[0])/f.amount_axis_max).max(2.),8.),&range_color);
        let dot_x=left+width*v[1]/f.amount_axis_max;panel(pm,(dot_x-4.,axis-8.,8.,18.),"#FFFFFF");
    }
}
fn closeout_sample(s:Spec,f:&mut Frame,frame:usize) {
    purpose4_sample(s,f);
    tally_sample(s,f);
    observed_map_sample(s,f);
    if snow_range(s){f.scene=None;f.values.clear();f.columns=["Town","Low (in)","Likely (in)","High (in)"].map(str::to_string).to_vec();
        let towns=if s.scope=="Point (home)"{vec!["SAMPLE Riverton"]}else{vec!["SAMPLE Riverton","SAMPLE Oakdale","SAMPLE Millbrook","SAMPLE Cedar Hill","SAMPLE Pine Grove"]};
        f.rows=towns.iter().enumerate().map(|(i,t)|vec![(*t).into(),["0.5","1.0","1.5","2.0","1.0"][i].into(),["2.0","3.0","4.0","5.0","3.0"][i].into(),["4.0","5.0","6.0","7.0","5.0"][i].into()]).collect();f.valid=format!("SAMPLE • Nov 25 00Z • {}",s.period);f.unit="in".into();f.amount_axis_max=8.;f.heading="SAMPLE • Supplied low / likely / high estimates".into();f.note="SAMPLE ONLY • Snow range in inches • Estimates supplied, not calculated • Axis 0–8 in".into();}
    if dayparts(s){f.values.clear();f.scene=None;f.columns=["Day part","Conditions","Temperature","Feels like","Rain chance","Wind"].map(str::to_string).to_vec();
        f.rows=[("Morning","Mostly sunny","38°F","34°F","10%","SW 5 mph"),("Afternoon","Partly cloudy","49°F","46°F","20%","SW 9 mph"),("Evening","Rain showers","43°F","39°F","60%","SW 7 mph")].iter().map(|r|[r.0,r.1,r.2,r.3,r.4,r.5].map(str::to_string).to_vec()).collect();f.valid=format!("SAMPLE • Nov {}",if s.period=="Tomorrow"{26}else if s.period=="Day 3"{27}else{25});f.heading=format!("SAMPLE • {} • Representative-point day parts",s.period);f.note="SAMPLE ONLY • Temperatures for each day part • County conditions vary".into();}
    if let Some(hours)=cloud_hours(s){f.series=vec![Series{name:"SAMPLE • Hourly sky cover".into(),unit:"%".into(),color:"#70D5EF".into(),labels:(0..hours).map(|i|format!("Nov {} {:02}Z",25+i/24,i%24)).collect(),values:(0..hours).map(|i|Some([20.,25.,35.,50.,65.,80.,90.,85.,70.,55.,40.,30.][i%12])).collect()}];f.valid="SAMPLE • Nov 25 • Hourly sky cover".into();f.heading="SAMPLE • Supplied hourly cloud cover".into();f.note="SAMPLE ONLY • Sky cover in percent • Distinct hourly timestamps".into();}
    if s.kind==Kind::MultiImagery && s.title.starts_with("Futurecast 4-panel"){f.heading="SAMPLE • Future radar".into();let hours=s.period.split_whitespace().find_map(|v|v.parse::<i64>().ok()).unwrap_or(12);let start=chrono::NaiveDate::from_ymd_opt(2026,11,25).unwrap().and_hms_opt(0,0,0).unwrap();f.valid=format!("SAMPLE • {}",(start+chrono::Duration::hours(hours*frame as i64/3)).format("%b %d %HZ"));f.note="SAMPLE ONLY • Supplied future radar imagery • Ordered frames".into();}
    if s.title.starts_with("Probabilistic snow (NWS office)"){let day=if s.period=="Tomorrow"{26}else if s.period=="Day 3"{27}else{25};f.columns=["Location","Snow threshold","Probability","Accumulation period","Units","Source"].map(str::to_string).to_vec();f.rows=["Riverton","Oakdale","Millbrook","Cedar Hill","Pine Grove"].iter().enumerate().map(|(i,t)|vec![format!("SAMPLE {t}"),"4 in".into(),format!("{}%",[20,30,40,50,60][i]),format!("SAMPLE Nov {day} • 24 h"),"%".into(),"SAMPLE NWS office".into()]).collect();f.valid=format!("SAMPLE • Nov {day} 00Z–Nov {} 00Z",day+1);f.heading="SAMPLE • Supplied snowfall probabilities".into();}
    if s.title.starts_with("Mardi Gras / Cinco de Mayo"){f.values=[("Event","SAMPLE Kwanzaa"),("Date","SAMPLE Dec 26, 2026"),("Days remaining","SAMPLE 31"),("Forecast","SAMPLE Mostly clear • 40°F"),("Timing","SAMPLE Evening"),("Location","SAMPLE Riverton")].map(|(a,b)|Datum{label:a.into(),value:b.into()}).to_vec();f.bullets=vec!["SAMPLE ONLY • Producer selects the community holiday and forecast".into()];f.valid="SAMPLE • Dec 26, 2026".into();f.heading="SAMPLE • Community holiday forecast".into();}
    if s.title=="Snow timeline"{f.values=[("Starts","SAMPLE Nov 25 • 8 PM"),("Peaks","SAMPLE Nov 26 • 2–5 AM"),("Ends","SAMPLE Nov 26 • 10 AM"),("Snow amount","SAMPLE 2–4 in"),("Confidence","SAMPLE Moderate"),("Location","SAMPLE Sample County")].map(|(a,b)|Datum{label:a.into(),value:b.into()}).to_vec();f.bullets.clear();}
}
#[cfg(test)]
mod closeout_contract_tests {
    use super::*;
    #[test]
    fn snow_timing_requires_start_peak_and_end_in_event_cards(){for &s in SPECS.iter().filter(|s|s.title=="Snow timeline"){assert!(s.kind==Kind::Cards);let mut f=Frame::default();closeout_sample(s,&mut f,0);assert!(closeout_contract(s,&f));f.values.retain(|v|v.label!="Peaks");assert!(!closeout_contract(s,&f));}}
    #[test]
    fn snow_range_rejects_reversed_or_unitless_estimates(){let &s=SPECS.iter().find(|s|snow_range(**s)).unwrap();let mut f=Frame::default();closeout_sample(s,&mut f,0);assert!(closeout_contract(s,&f));f.rows[0][1]="7".into();assert!(!closeout_contract(s,&f));f.rows[0][1]="0.5".into();f.unit.clear();assert!(!closeout_contract(s,&f));}
    #[test]
    fn cloud_cover_rejects_duplicate_hours_and_impossible_percentages(){let &s=SPECS.iter().find(|s|cloud_hours(**s).is_some()).unwrap();let mut f=Frame::default();closeout_sample(s,&mut f,0);assert!(closeout_contract(s,&f));f.series[0].values[0]=Some(101.);assert!(!closeout_contract(s,&f));f.series[0].values[0]=Some(20.);f.series[0].labels[1]=f.series[0].labels[0].clone();assert!(!closeout_contract(s,&f));}
}

fn closeout_metadata(s:Spec,p:&mut Input){if snow_range(s)||dayparts(s)||cloud_hours(s).is_some()||s.title.starts_with("Futurecast 4-panel")||s.title.starts_with("Probabilistic snow (NWS office)")||s.title.starts_with("Mardi Gras / Cinco de Mayo")||s.title=="Snow timeline"{p.issued="SAMPLE • Issued Nov 25, 2026 00Z".into();}}

// Exact supplied-product contracts for the four remaining repair-final families.
fn storm_arrival(s:Spec)->bool {s.title=="Storm arrival timeline"}
fn snow_probability(s:Spec)->bool {s.title.starts_with("Probability of 1 / 4 / 6 / 8 inches")}
fn heat_alert(s:Spec)->bool {s.title.starts_with("Heat advisory / extreme heat warning card")}
fn radar_rain(s:Spec)->bool {s.title.starts_with("Radar-estimated rain")}
fn purpose4_contract(s:Spec,f:&Frame)->bool {
    if storm_arrival(s) {
        let Some(sc)=&f.scene else{return false;};
        let Some(panel)=sc.panels.first() else{return false;};
        if s.kind!=Kind::Map || f.unit!="local time" || !sc.legend_title.contains("arrival")
            || panel.zones.as_ref().is_none_or(Vec::is_empty)
            || sc.legend.is_empty() || sc.legend.iter().any(|b|b.label.trim().is_empty()||b.label.contains("SAMPLE class"))
            || sc.legend.iter().map(|b|&b.label).collect::<std::collections::HashSet<_>>().len()!=sc.legend.len(){return false;}
    }
    if snow_probability(s) {
        let Some(sc)=&f.scene else{return false;};
        if f.unit!="%" || ![1,4,6,8].contains(&f.snow_threshold_in) || sc.palette!=board::Palette::Category
            || !sc.legend_title.contains(&format!("Snow >= {} in",f.snow_threshold_in))
            || sc.legend.iter().any(|b| !b.label.ends_with('%') || b.label.contains("SAMPLE class")) {return false;}
    }
    if heat_alert(s) {
        let has=|label:&str|f.values.iter().any(|v|v.label==label&&!v.value.trim().is_empty());
        if !(has("Alert")&&has("Areas")&&has("Until") || has("Status")&&has("Alert type")&&has("Area")&&has("Checked")){return false;}
    }
    if radar_rain(s) && f.unit!="in" {return false;}
    if observed_point_product(s)&&s.format==Format::Overlay {
        let Some(panel)=f.scene.as_ref().and_then(|sc|sc.panels.first()) else{return false;};
        if panel.points.as_ref().is_some_and(|p|!p.is_empty()) && panel.summary.as_ref().is_none_or(Vec::is_empty){return false;}
    }
    true
}
fn purpose4_sample(s:Spec,f:&mut Frame) {
    if storm_arrival(s) || snow_probability(s) {
        let sc=f.scene.as_mut().expect("map fixture");sc.palette=board::Palette::Category;
        sc.panels[0].counties=None;sc.panels[0].points=None;
        let labels:Vec<(&str,&str)>=if storm_arrival(s){vec![("6–8 PM EST","#70D5EF"),("8–10 PM EST","#E3C565"),("10 PM–midnight EST","#C58BE6")]}else{vec![("0–<10%","#E7EEF8"),("10–<30%","#92C5DE"),("30–<50%","#4393C3"),("50–<70%","#2166AC"),("70–<90%","#7B3294"),("90–100%","#C51B7D")]};
        sc.legend=labels.into_iter().map(|(label,color)|board::Band{label:label.into(),color:color.into()}).collect();
        if let Some(all)=crate::map::boundaries::counties_named(){
            let selected=board::selected(&all,&sc.scope);
            let b=selected.iter().flat_map(|c|&c.rings).flatten().fold([f64::MAX,f64::MAX,f64::MIN,f64::MIN],|b,p|[b[0].min(p.0),b[1].min(p.1),b[2].max(p.0),b[3].max(p.1)]);
            if b[0]<b[2]&&b[1]<b[3]{
                let n=sc.legend.len();let dx=(b[2]-b[0])/n as f64;
                sc.panels[0].zones=Some((0..n).map(|i|{let left=b[0]+dx*i as f64;let right=left+dx;board::Zone{category:i,ring:vec![(left,b[1]),(right,b[1]),(right,b[3]),(left,b[3])],label:String::new(),label_at:None}}).collect());
            }
        }
        f.values.clear();f.series.clear();
        let day=if s.period=="Tomorrow"{27}else if s.period=="Day 3"{28}else{26};
        f.valid=if storm_arrival(s){"SAMPLE • Nov 26, 2026 • 6 PM–midnight EST".into()}else{format!("SAMPLE • Nov {day} 00Z–Nov {} 00Z",day+1)};
        sc.panels[0].valid=f.valid.clone();
        if storm_arrival(s){
            f.unit="local time".into();f.heading="SAMPLE • Supplied storm arrival windows".into();
            sc.legend_title="Storm arrival windows • Nov 26 • EST".into();sc.panels[0].title="SAMPLE • Storm arrival windows".into();
            sc.panels[0].detail="SAMPLE ONLY • Supplied timing zones • No motion or arrival calculation".into();
        }else{
            f.unit="%".into();f.snow_threshold_in=4;f.heading="SAMPLE • Chance of at least 4 inches of snow".into();
            sc.legend_title="Snow >= 4 in • Probability (%) • Supplied 24 h period".into();
            sc.panels[0].title="SAMPLE • Snow >= 4 in • Probability (%)".into();
            sc.panels[0].detail="SAMPLE ONLY • Synthetic supplied probability zones • Not a WPC forecast".into();
        }
        f.note=sc.panels[0].detail.clone();
    }
    if heat_alert(s){
        f.values=[("Alert","SAMPLE Heat Advisory"),("Areas","SAMPLE Home County"),("Until","SAMPLE Nov 27 • 8 PM EST"),("Issued","SAMPLE Nov 26 • 2 PM EST"),("Severity","SAMPLE Moderate"),("From","SAMPLE NWS office")].map(|(label,value)|Datum{label:label.into(),value:value.into()}).to_vec();
        f.heading="SAMPLE • Heat alert details".into();f.valid="SAMPLE • Nov 26, 2026 • 2 PM EST".into();
        f.bullets=vec!["SAMPLE ONLY • Drink water and take breaks in a cool place.".into()];
        f.note="SAMPLE ONLY • Supplied alert wording • No threshold or warning decision".into();
    }
    if radar_rain(s){
        f.unit="in".into();f.valid=format!("SAMPLE • {} ending Nov 26 12Z",s.period);f.heading="SAMPLE • Radar-estimated rainfall".into();
        f.credit="SAMPLE ONLY • Synthetic rainfall layout • Not MRMS observations".into();
        f.note="SAMPLE ONLY • Geographic rainfall fixture in inches".into();
        f.media=purpose4_rain_media(s);
    }
}
fn purpose4_rain_media(s:Spec)->String {
    let name=format!("sample-rain-{}",s.id);
    if live_image(&name).is_some(){return name;}
    let mut sc=board::empty(Layout::Single);sc.reviewed=true;sc.scope=default_scope(s,&Settings::default());sc.palette=board::Palette::RainTotal;
    sc.legend_title="SAMPLE • Radar-estimated rainfall • inches".into();
    sc.panels[0].title=format!("SAMPLE • {} rainfall",s.period);sc.panels[0].valid="SAMPLE • Ending Nov 26, 2026 12Z".into();
    sc.panels[0].detail="SAMPLE ONLY • Synthetic accumulation fixture • Not observed rainfall".into();
    let bins=board::bands(&sc).len();
    if let Some(all)=crate::map::boundaries::counties_named(){sc.panels[0].counties=Some(board::selected(&all,&sc.scope).iter().enumerate().map(|(i,c)|(c.fips.clone(),i%bins)).collect());}
    let (w,h)=if s.format==Format::Overlay{(700,400)}else{(1400,860)};
    let mut pm=Pixmap::new(w,h).unwrap();let mut glyphs=GlyphCache::default();
    board::draw(&mut pm,&mut glyphs,Transform::identity(),None,w as f32,h as f32,&format!("set:board:single:{}",serde_json::to_string(&sc).unwrap()),1.,"$display");
    live_images().write().unwrap().insert(name.clone(),(std::sync::Arc::new(pm),chrono::Utc::now().timestamp()));name
}
#[cfg(test)]
mod purpose4_tests {
    use super::*;
    fn fixture(s:Spec)->Input {let mut doc=build(s.key).unwrap();sample(&mut doc);let raw=&doc.data_overrides.iter().find(|(k,_)|k==&format!("{}.payload",prefix(s))).unwrap().1;checked(s,raw).expect(s.key)}
    #[test]
    fn supplied_arrival_and_probability_maps_reject_wrong_product_inputs(){
        for &s in SPECS.iter().filter(|s|storm_arrival(**s)||snow_probability(**s)){
            let p=fixture(s);let mut wrong=p.clone();wrong.frames[0].unit="SAMPLE units".into();assert!(checked(s,&serde_json::to_string(&wrong).unwrap()).is_none());
            let mut wrong=p.clone();if storm_arrival(s){wrong.frames[0].scene.as_mut().unwrap().panels[0].zones=None;}else{wrong.frames[0].snow_threshold_in=3;}
            assert!(checked(s,&serde_json::to_string(&wrong).unwrap()).is_none());
        }
    }
    #[test]
    fn supplied_heat_alerts_and_rainfall_require_named_fields_and_inches(){
        for &s in SPECS.iter().filter(|s|heat_alert(**s)||radar_rain(**s)){
            let mut p=fixture(s);if heat_alert(s){p.frames[0].values.retain(|v|v.label!="Alert");}else{assert!(live_image(&p.frames[0].media).is_some());p.frames[0].unit="mm".into();}
            assert!(checked(s,&serde_json::to_string(&p).unwrap()).is_none());
        }
    }
}

// Synthetic supplied observations for catalog QA; no observation fetching or weather calculation.
fn observed_map_sample(s:Spec,f:&mut Frame) {
    if s.kind!=Kind::Map{return;}
    let (metric,unit,labels,values):(&str,&str,[&str;4],[f32;4])=
        if s.title.starts_with("Visibility now") {("Visibility","mi",["<1 mi","1–<3 mi","3–<6 mi","6 mi+"],[0.5,2.,4.,10.])}
        else if s.title.starts_with("Dew point comfort map") {("Dew point","°F",["<30°F","30–<45°F","45–<60°F","60°F+"],[25.,40.,55.,65.])}
        else if s.title.starts_with("Wind now map") {("Wind speed","mph",["<5 mph","5–<10 mph","10–<20 mph","20 mph+"],[3.,8.,15.,25.])}
        else if s.title.starts_with("Gusts reported") {("Wind gust","mph",["<15 mph","15–<25 mph","25–<40 mph","40 mph+"],[10.,20.,30.,45.])}
        else if s.title.starts_with("Temperature change 24 h")||s.title.starts_with("Temperature change 1 h") {("Temperature change","°F",["<-5°F","-5–<0°F","0–<5°F","5°F+"],[-7.,-2.,3.,8.])}
        else if s.title.starts_with("Road temperature now") {("Road surface temperature","°F",["<28°F","28–<32°F","32–<40°F","40°F+"],[26.,30.,35.,42.])}
        else if s.title.starts_with("Feels-like temperature map") {("Feels-like temperature","°F",["<40°F","40–<50°F","50–<60°F","60°F+"],[35.,45.,55.,65.])}
        else if s.title.starts_with("Around the area")||s.title.starts_with("National temperatures") {("Temperature","°F",["<40°F","40–<50°F","50–<60°F","60°F+"],[35.,45.,55.,65.])}
        else{return;};
    let Some(sc)=&mut f.scene else{return;};sc.palette=board::Palette::Category;
    sc.legend=labels.into_iter().zip(["#4C81C5","#55B9C2","#E1BE57","#D57555"]).map(|(label,color)|board::Band{label:label.into(),color:color.into()}).collect();
    let interval=if s.title.starts_with("Temperature change 24 h"){ " • Past 24 h" }else if s.title.starts_with("Temperature change 1 h"){ " • Past 1 h" }else{ "" };
    sc.legend_title=format!("SAMPLE • {metric}{interval} • {unit}");
    let pts=if s.scope=="National" {[("Seattle",-122.33,47.60),("Denver",-104.99,39.74),("Chicago",-87.63,41.88),("New York",-74.00,40.71)]}else{[("Riverton",-86.931,38.392),("Oakdale",-86.956,38.299),("Millbrook",-86.862,38.225),("Cedar Hill",-86.697,38.317)]};
    sc.panels[0].counties=None;sc.panels[0].zones=None;
    sc.panels[0].points=Some(pts.into_iter().enumerate().map(|(i,(town,lon,lat))|{
        let value=values[i];let reading=if metric=="Temperature change"{format!("{value:+} {unit}")}else if metric=="Wind speed"{format!("SW {value} {unit}")}else{format!("{value} {unit}")};
        let sky=if s.title.starts_with("Around the area"){" • Partly cloudy"}else{""};
        board::ReportPoint{id:format!("SAMPLE-OBS-{i}"),lon,lat,label:format!("SAMPLE {town} • {reading}{sky}"),category:i,value:if value<0.{None}else{Some(value)}}
    }).collect());
    f.valid="SAMPLE • Nov 26, 2026 18Z".into();f.unit=unit.into();f.heading=format!("SAMPLE • {metric}{interval}");
    f.note="SAMPLE ONLY • Synthetic point observations • Conditions vary between stations".into();
    sc.panels[0].valid=f.valid.clone();sc.panels[0].title=f.heading.clone();sc.panels[0].detail=f.note.clone();
    if s.format==Format::Overlay {
        sc.panels[0].summary_title="Supplied town readings".into();
        sc.panels[0].summary=Some(sc.panels[0].points.as_ref().unwrap().iter().map(|p|{
            let (place,value)=p.label.split_once(" • ").unwrap_or((&p.label,""));(place.to_string(),value.to_string())
        }).collect());
    }
    f.values.clear();
}

fn observed_point_product(s:Spec)->bool {s.kind==Kind::Map && ["Around the area","Feels-like temperature map","Visibility now","Dew point comfort map","Wind now map","Gusts reported","Temperature change 24 h","Temperature change 1 h","National temperatures","Road temperature now"].iter().any(|p|s.title.starts_with(p))}
fn rain_overlay_draw(pm:&mut Pixmap,g:&mut GlyphCache,font:&str,f:&Frame,r:(f32,f32,f32,f32)) {
    text(pm,g,font,&f.heading,(r.0+8.,r.1+2.,r.2*0.66,34.),28.,"#FFFFFF");
    text(pm,g,font,&f.valid,(r.0+8.,r.1+36.,r.2*0.66,26.),18.,"#B9C9D8");
    let plot=(r.0+8.,r.1+68.,r.2*0.65,r.3-112.);
    if !image(pm,f,plot){text(pm,g,font,reference::MISSING,plot,28.,"#FFFFFF");}
    let x=r.0+r.2*0.69;let width=r.2*0.29;
    text(pm,g,font,"Rainfall • inches",(x,r.1+6.,width,35.),25.,"#70D5EF");
    let stops=crate::grid::RAIN_TOTAL_STOPS;let row=(r.3-92.)/stops.len() as f32;
    for (i,(min,rgb)) in stops.iter().enumerate(){let y=r.1+50.+i as f32*row;
        let ink=format!("#{:02X}{:02X}{:02X}",rgb[0],rgb[1],rgb[2]);panel(pm,(x,y+6.,18.,18.),&ink);
        text(pm,g,font,&format!("{min} in+"),(x+28.,y,width-28.,row-2.),23.,"#FFFFFF");
    }
    text(pm,g,font,&f.credit,(r.0+8.,r.1+r.3-34.,r.2-16.,30.),19.,"#B9C9D8");
}

// Owner-reference tally layout. Events and annual climatology are supplied, never fetched here.
fn tornado_tally(s:Spec)->bool {s.title.starts_with("Year-to-date tornado tally map")}
fn tally_contract(s:Spec,f:&Frame)->bool {
    if !tornado_tally(s){return true;}
    let Some(sc)=&f.scene else{return false;};let Some(panel)=sc.panels.first() else{return false;};let Some(points)=&panel.points else{return false;};
    if sc.palette!=board::Palette::Category || sc.legend.len()!=reference::EF.len() || sc.legend.iter().zip(reference::EF).any(|(a,(b,c))|a.label!=b||a.color!=c){return false;}
    let mut seen=std::collections::HashMap::new();
    for p in points {if seen.insert(&p.id,(p.lon.to_bits(),p.lat.to_bits(),p.category)).is_some_and(|prior|prior!=(p.lon.to_bits(),p.lat.to_bits(),p.category)){return false;}}
    let has=|label:&str|f.values.iter().any(|v|v.label==label&&!v.value.trim().is_empty());
    has("Full-year average")==has("Average baseline")
}
fn tally_draw(pm:&mut Pixmap,g:&mut GlyphCache,font:&str,f:&Frame,r:(f32,f32,f32,f32)) {
    let Some(sc)=&f.scene else{return;};let Some(points)=&sc.panels[0].points else{return;};
    let portrait=r.3>r.2;let map=if portrait{(r.0,r.1,r.2,r.3*0.56)}else{(r.0,r.1,r.2*0.64,r.3)};
    let card=if portrait{(r.0,r.1+r.3*0.58,r.2,r.3*0.42)}else{(r.0+r.2*0.66,r.1,r.2*0.34,r.3)};
    board::draw(pm,g,Transform::from_translate(map.0*draw_scale(),map.1*draw_scale()).pre_scale(draw_scale(),draw_scale()),None,map.2,map.3,&format!("set:board:single:{}",serde_json::to_string(sc).unwrap()),1.,font);
    panel(pm,card,"#19334E");let mut counts=[0usize;7];let mut seen=std::collections::HashSet::new();
    for p in points {if seen.insert(&p.id){counts[p.category]+=1;}}
    text(pm,g,font,"Confirmed tornadoes",(card.0+14.,card.1+8.,card.2-28.,card.3*0.09),26.,"#70D5EF");
    text(pm,g,font,&counts.iter().sum::<usize>().to_string(),(card.0+14.,card.1+card.3*0.10,card.2-28.,card.3*0.16),54.,"#FFFFFF");
    let cols=if portrait{4}else{1};let rows=7usize.div_ceil(cols);let cw=(card.2-20.)/cols as f32;let ch=card.3*0.50/rows as f32;
    for (i,(label,color)) in reference::EF.iter().enumerate(){let x=card.0+10.+(i%cols)as f32*cw;let y=card.1+card.3*0.28+(i/cols)as f32*ch;
        panel(pm,(x+2.,y+ch*0.25,5.,ch*0.4),color);text(pm,g,font,&format!("{label}: {}",counts[i]),(x+14.,y,cw-20.,ch-2.),if portrait{25.}else{27.},"#FFFFFF");
    }
    let datum=|label:&str|f.values.iter().find(|v|v.label==label).map(|v|v.value.as_str());
    text(pm,g,font,&datum("Full-year average").map(|v|format!("Full-year average: {v}")).unwrap_or_else(||"Annual average not available yet".into()),(card.0+14.,card.1+card.3*0.81,card.2-28.,card.3*0.09),24.,"#FFFFFF");
    text(pm,g,font,datum("Average baseline").unwrap_or(""),(card.0+14.,card.1+card.3*0.91,card.2-28.,card.3*0.08),18.,"#B9C9D8");
}
fn tally_sample(s:Spec,f:&mut Frame) {
    if !tornado_tally(s){return;}
    let Some(sc)=&mut f.scene else{return;};sc.palette=board::Palette::Category;
    sc.legend=reference::EF.iter().map(|(label,color)|board::Band{label:(*label).into(),color:(*color).into()}).collect();
    sc.legend_title="Enhanced Fujita rating • One marker per confirmed tornado".into();sc.panels[0].counties=None;sc.panels[0].zones=None;
    let pts=if s.scope=="National"{[("Seattle",-122.33,47.60),("Denver",-104.99,39.74),("Chicago",-87.63,41.88),("New York",-74.00,40.71),("Miami",-80.19,25.76),("Dallas",-96.80,32.78),("Los Angeles",-118.24,34.05)]}else{[("Riverton",-86.931,38.392),("Oakdale",-87.57,37.97),("Millbrook",-86.16,39.77),("Cedar Hill",-85.14,41.08),("Pine Grove",-86.25,41.68),("Fairview",-86.87,40.42),("Lakeside",-86.53,39.17)]};
    sc.panels[0].points=Some(pts.into_iter().enumerate().map(|(i,(town,lon,lat))|board::ReportPoint{id:format!("SAMPLE-TORNADO-{i}"),lon,lat,label:format!("SAMPLE {town} • {}",reference::EF[i].0),category:i,value:None}).collect());
    let year=if s.period=="Last year"{2025}else if s.period=="Year compared"{2024}else{2026};
    f.valid=format!("SAMPLE • Jan 1–Nov 26, {year}");f.heading=format!("SAMPLE • {year} tornadoes to Nov 26");
    sc.panels[0].title=f.heading.clone();sc.panels[0].valid=f.valid.clone();sc.panels[0].detail="SAMPLE ONLY • Seven supplied confirmed-event fixtures • Not an SPC event record".into();
    f.values=[("Full-year average","SAMPLE 10.4 tornadoes"),("Average baseline","SAMPLE • 1991–2020 • Full calendar years")].map(|(label,value)|Datum{label:label.into(),value:value.into()}).to_vec();
    f.unit="tornadoes".into();f.note="SAMPLE ONLY • Confirmed-event markers by EF rating • Annual average supplied".into();
}

#[cfg(test)]
mod tally_contract_tests {
    use super::*;
    #[test]
    fn tally_rejects_conflicting_event_ids_and_unpaired_average_metadata(){
        for &s in SPECS.iter().filter(|s|tornado_tally(**s)){
            let mut doc=build(s.key).unwrap();sample(&mut doc);let raw=&doc.data_overrides.iter().find(|(k,_)|k==&format!("{}.payload",prefix(s))).unwrap().1;
            let p=checked(s,raw).unwrap();let mut wrong=p.clone();let pts=wrong.frames[0].scene.as_mut().unwrap().panels[0].points.as_mut().unwrap();let mut duplicate=pts[0].clone();duplicate.category=1;pts.push(duplicate);assert!(checked(s,&serde_json::to_string(&wrong).unwrap()).is_none());
            let mut wrong=p.clone();wrong.frames[0].values.retain(|v|v.label!="Average baseline");assert!(checked(s,&serde_json::to_string(&wrong).unwrap()).is_none());
            let mut wrong=p;wrong.frames[0].scene.as_mut().unwrap().panels.clear();assert!(checked(s,&serde_json::to_string(&wrong).unwrap()).is_none());
        }
    }
}
