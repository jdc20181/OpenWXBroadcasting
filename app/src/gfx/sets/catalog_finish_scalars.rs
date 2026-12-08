// Product-specific supplied-field presentations and explicitly synthetic preview inputs.
// No fetching, weather derivation, rainfall departures, or smoke/hail diagnosis is performed here.
#[derive(Clone,Copy)]
struct FinishScalar { metric:&'static str, unit:&'static str, palette:u8, labels:&'static [&'static str], sample_value:f32, sample_category:usize }
fn finish_scalar(s:Spec)->Option<FinishScalar> {
    let (metric,unit,palette,labels,value,category)=
    if s.title.starts_with("Rain totals forecast ("){("Forecast rainfall","in",1,&[][..],0.5,0)}
    else if s.title.starts_with("Rain totals observed ("){("Observed rainfall","in",1,&[][..],0.5,0)}
    else if s.title.starts_with("Snow totals forecast map ("){("Forecast snowfall","in",2,&[][..],2.,0)}
    else if s.title.starts_with("Hurricane rainfall ("){("Storm-associated rainfall","in",1,&[][..],0.5,0)}
    else if s.title.starts_with("Rain deficit / surplus map ("){("Rainfall departure from normal","in",0,&["<-3 in","-3–<-1 in","-1–<0 in","0–<1 in","1–<3 in","3 in+"][..],-2.,1)}
    else if s.title.starts_with("Ice accumulation map ("){("Ice accretion","in",0,&["0 in","0–<0.10 in","0.10–<0.25 in","0.25–<0.50 in","0.50–<0.75 in","0.75–<1 in","1 in+"][..],0.25,3)}
    else if s.title.starts_with("Smoke forecast ("){("Near-surface smoke concentration","ug/m3",0,&["0–<5 ug/m3","5–<15 ug/m3","15–<35 ug/m3","35–<75 ug/m3","75 ug/m3+"][..],10.,1)}
    else if s.title.starts_with("Max hail swath ("){("Radar-estimated maximum hail size (MESH)","in",0,&["0–<0.5 in","0.5–<1 in","1–<2 in","2–<3 in","3 in+"][..],1.5,2)}
    else if s.title.starts_with("Hail size estimate map ("){("Radar-estimated maximum hail size (MESH)","in",0,&["0–<0.5 in","0.5–<1 in","1–<2 in","2–<3 in","3 in+"][..],1.5,2)}
    else if s.title.starts_with("Rotation tracks ("){("Peak low-level azimuthal shear","s^-1",0,&["0–<0.005 s^-1","0.005–<0.010 s^-1","0.010–<0.015 s^-1","0.015–<0.020 s^-1","0.020 s^-1+"][..],0.0125,2)}
    else if s.title.starts_with("NWS forecast grids (NDFD)"){("NDFD temperature element","°F",0,&["<32°F","32–<50°F","50–<70°F","70°F+"][..],48.,1)}
    else{return None;};
    Some(FinishScalar{metric,unit,palette,labels,sample_value:value,sample_category:category})
}
fn finish_scalar_contract(s:Spec,f:&Frame)->bool {
    let Some(d)=finish_scalar(s) else{return true;};
    // Map units are drawn from the scene/typed palette. Frame.unit is auxiliary metadata
    // in existing rain-report and grid payloads; it is not printed by the map renderer.
    let unit_ok=if let Some(sc)=&f.scene {
        let title=sc.legend_title.to_ascii_lowercase();let bands=board::bands(sc);
        if s.title.starts_with("NWS forecast grids (NDFD)"){!f.unit.trim().is_empty()&&!f.unit.eq_ignore_ascii_case("SAMPLE units")}
        else if d.unit=="in"{matches!(sc.palette,board::Palette::RainTotal|board::Palette::SnowTotal)||title.contains("inch")||title.split_whitespace().any(|v|v=="in")||(!bands.is_empty()&&bands.iter().all(|b|b.label.contains(" in")))}
        else if d.unit=="s^-1"{["s^-1","s⁻¹","1/s"].iter().any(|u|title.contains(u))}
        else{["ug/m3","µg/m³","μg/m³","mg/m2","mg/m²"].iter().any(|u|title.contains(u))}
    }else{f.unit==d.unit};
    if !unit_ok{return false;}
    if finish_scalar_imagery(s)&&s.format==Format::Overlay && (f.image_legend.is_empty()||f.image_legend.len()>12||f.image_legend.iter().any(|b|b.label.trim().is_empty()||b.label.chars().count()>90||crate::gfx::parse_hex(&b.color).is_none())){return false;}
    if let Some(sc)=&f.scene {if sc.legend_title.to_ascii_lowercase().contains("supplied units") || board::bands(sc).iter().any(|b|b.label.starts_with("SAMPLE class")){return false;}}
    true
}
fn finish_scalar_valid(s:Spec)->String {
    let anchor=chrono::DateTime::parse_from_rfc3339("2026-12-03T12:00:00Z").unwrap();
    let n=s.period.split_whitespace().find_map(|v|v.parse::<i64>().ok());
    let (start,end)=if let Some(n)=n.filter(|_|s.period.starts_with("Next ")||s.period.starts_with("Past ")){
        let hours=n*if s.period.contains("day"){24}else{1};
        if s.period.starts_with("Past "){(anchor-chrono::Duration::hours(hours),anchor)}else{(anchor,anchor+chrono::Duration::hours(hours))}
    }else{match s.period {"Today"=>(anchor-chrono::Duration::hours(12),anchor+chrono::Duration::hours(12)),"Tonight"=>(anchor+chrono::Duration::hours(11),anchor+chrono::Duration::hours(24)),"Tomorrow"=>(anchor+chrono::Duration::hours(12),anchor+chrono::Duration::hours(36)),"Day 3"=>(anchor+chrono::Duration::hours(36),anchor+chrono::Duration::hours(60)),_=>(anchor,anchor+chrono::Duration::hours(24))}};
    format!("SAMPLE • {}–{}",start.format("%b %d %HZ"),end.format("%b %d %HZ"))
}
fn finish_scalar_sample(s:Spec,f:&mut Frame) {
    let Some(d)=finish_scalar(s) else{return;};
    let mut sc=board::empty(Layout::Single);sc.reviewed=true;sc.scope=default_scope(s,&Settings::default());
    sc.palette=match d.palette{1=>board::Palette::RainTotal,2=>board::Palette::SnowTotal,_=>board::Palette::Category};
    let colors=["#4E79A7","#71B9CD","#B7D8DD","#D5B64F","#E69849","#C96358","#8C5B9F"];
    sc.legend=d.labels.iter().enumerate().map(|(i,label)|board::Band{label:(*label).into(),color:colors[i%colors.len()].into()}).collect();
    let unit=d.unit;let metric=d.metric;sc.legend_title=format!("{metric} • {unit} • {}",s.period);
    f.valid=finish_scalar_valid(s);f.heading=format!("SAMPLE • {metric}");f.unit=unit.into();f.values.clear();f.series.clear();f.bullets.clear();
    sc.panels[0].title=f.heading.clone();sc.panels[0].valid=f.valid.clone();
    f.note=if s.title.starts_with("Rain deficit"){"SAMPLE ONLY • Supplied departures • Matched-period normal • Example baseline 1991–2020 • Not calculated"}
        else if s.title.starts_with("Max hail"){"SAMPLE ONLY • Supplied MESH estimate • Not a measured surface hail report"}
        else if s.title.starts_with("Rotation tracks"){"SAMPLE ONLY • Supplied azimuthal-shear swath • Radar rotation estimate, not a tornado diagnosis"}
        else if s.title.starts_with("Smoke"){"SAMPLE ONLY • Supplied near-surface layer • Synthetic concentration, not an air-quality warning"}
        else{"SAMPLE ONLY • Supplied synthetic field and town readings • Not a live weather product"}.into();
    sc.panels[0].detail=f.note.chars().take(125).collect();let bins=board::bands(&sc).len();
    let category=match d.palette{1=>crate::grid::RAIN_TOTAL_STOPS.iter().rposition(|(v,_)|*v<=d.sample_value).unwrap_or(0),2=>crate::grid::SNOW_TOTAL_STOPS.iter().rposition(|(v,_)|*v<=d.sample_value).unwrap_or(0),_=>d.sample_category};
    if let Some(all)=crate::map::boundaries::counties_named(){
        sc.panels[0].counties=Some(board::selected(&all,&sc.scope).iter().enumerate().map(|(i,c)|(c.fips.clone(),i%bins)).collect());
        for fips in ["18037","53033","08031","17031","36061"]{if let Some(v)=sc.panels[0].counties.as_mut().unwrap().get_mut(fips){*v=category;}}
    }
    let pts=if s.scope=="National"{[("Seattle",-122.33,47.60),("Denver",-104.99,39.74),("Chicago",-87.63,41.88),("New York",-74.00,40.71)]}else{[("Riverton",-86.931,38.392),("Oakdale",-86.956,38.299),("Millbrook",-86.862,38.225),("Cedar Hill",-86.697,38.317)]};
    let count=if s.scope=="Point (home)"{1}else{4};let value=d.sample_value;
    sc.panels[0].points=Some(pts.into_iter().take(count).enumerate().map(|(i,(town,lon,lat))|board::ReportPoint{id:format!("SAMPLE-SCALAR-{i}"),lon,lat,label:format!("SAMPLE {town} • {value} {unit}"),category,value:if value<0.{None}else{Some(value)}}).collect());
    if s.scope=="Point (home)"||s.title.starts_with("Rain totals observed ("){sc.panels[0].counties=None;}
    if s.format==Format::Overlay{
        sc.panels[0].summary_title="Supplied town readings".into();sc.panels[0].summary=Some(sc.panels[0].points.as_ref().unwrap().iter().map(|p|{let (a,b)=p.label.split_once(" • ").unwrap();(a.into(),b.into())}).collect());
    }
    if s.title.starts_with("Max hail swath (")||s.title.starts_with("Hail size estimate map (")||s.title.starts_with("Rotation tracks (") {
        if let Some(all)=crate::map::boundaries::counties_named(){let chosen=board::selected(&all,&sc.scope);let b=chosen.iter().flat_map(|c|&c.rings).flatten().fold([f64::MAX,f64::MAX,f64::MIN,f64::MIN],|b,p|[b[0].min(p.0),b[1].min(p.1),b[2].max(p.0),b[3].max(p.1)]);
            if b[0]<b[2]&&b[1]<b[3]{let dx=b[2]-b[0];let dy=b[3]-b[1];sc.panels[0].counties=None;sc.panels[0].points=None;sc.panels[0].summary=None;sc.panels[0].summary_title.clear();sc.panels[0].zones=Some((1..bins).map(|i|{let thick=0.15/(i as f64);board::Zone{category:i,ring:vec![(b[0]+dx*0.12,b[1]+dy*(0.20-thick)),(b[0]+dx*0.88,b[1]+dy*(0.80-thick)),(b[0]+dx*0.88,b[1]+dy*(0.80+thick)),(b[0]+dx*0.12,b[1]+dy*(0.20+thick))],label:String::new(),label_at:None}}).collect());}
        }
    }
    if matches!(s.kind,Kind::Imagery){
        let name=format!("sample-finish-scalar-{}",s.id);
        let size=if s.format==Format::Overlay{(700,400)}else{(1400,860)};
        finish_scalar_media().write().unwrap().insert(name.clone(),(size,sc.clone()));
        f.image_legend=board::bands(&sc);f.scene=None;f.media=name;f.credit=format!("SAMPLE ONLY • Synthetic {metric} imagery • Not source observations");
    }else{f.scene=Some(sc);}
}
#[cfg(test)]
mod finish_scalar_tests {
    use super::*;
    #[test]
    fn scalar_families_require_visible_units_and_reject_generic_category_fixtures(){
        let mut checked_families=std::collections::HashSet::new();
        for &s in SPECS.iter().filter(|s|finish_scalar(**s).is_some()){
            let d=finish_scalar(s).unwrap();if !checked_families.insert((d.metric,s.kind==Kind::Imagery)){continue;}
            let mut doc=build(s.key).unwrap();sample(&mut doc);let raw=&doc.data_overrides.iter().find(|(k,_)|k==&format!("{}.payload",prefix(s))).unwrap().1;
            let p=checked(s,raw).expect(s.key);let mut wrong=p.clone();wrong.frames[0].unit="SAMPLE units".into();
            if let Some(sc)=wrong.frames[0].scene.as_mut(){sc.palette=board::Palette::Category;sc.legend_title="Unspecified field".into();sc.legend=vec![board::Band{label:"SAMPLE class 1".into(),color:"#FFFFFF".into()}];}
            assert!(checked(s,&serde_json::to_string(&wrong).unwrap()).is_none());
        }
        assert_eq!(checked_families.len(),11);
    }
}

fn finish_scalar_imagery(s:Spec)->bool {s.kind==Kind::Imagery&&finish_scalar(s).is_some()}
type FinishScalarMedia=std::collections::HashMap<String,((u32,u32),Scene)>;
fn finish_scalar_media()->&'static std::sync::RwLock<FinishScalarMedia>{
    static STORE:std::sync::OnceLock<std::sync::RwLock<FinishScalarMedia>>=std::sync::OnceLock::new();STORE.get_or_init(Default::default)
}
fn finish_scalar_image(name:&str)->Option<std::sync::Arc<Pixmap>> {
    if !name.starts_with("sample-finish-scalar-"){return None;}
    let ((width,height),sc)=finish_scalar_media().read().ok()?.get(name)?.clone();
    let mut pm=Pixmap::new(width,height)?;let mut glyphs=GlyphCache::default();
    board::draw(&mut pm,&mut glyphs,Transform::identity(),None,width as f32,height as f32,&format!("set:board:single:{}",serde_json::to_string(&sc).ok()?),1.,"$display");
    let image=std::sync::Arc::new(pm);live_images().write().ok()?.insert(name.into(),(image.clone(),chrono::Utc::now().timestamp()));Some(image)
}
fn finish_scalar_overlay_draw(pm:&mut Pixmap,g:&mut GlyphCache,font:&str,f:&Frame,r:(f32,f32,f32,f32)) {
    text(pm,g,font,&f.heading,(r.0+8.,r.1+2.,r.2*0.66,36.),28.,"#FFFFFF");text(pm,g,font,&f.valid,(r.0+8.,r.1+39.,r.2*0.66,26.),18.,"#B9C9D8");
    let plot=(r.0+8.,r.1+70.,r.2*0.65,r.3-114.);if !image(pm,f,plot){text(pm,g,font,reference::MISSING,plot,28.,"#FFFFFF");}
    let x=r.0+r.2*0.69;let width=r.2*0.29;let row=(r.3-95.)/f.image_legend.len().max(1) as f32;
    text(pm,g,font,&format!("Supplied scale • {}",f.unit),(x,r.1+6.,width,34.),24.,"#70D5EF");
    for (i,b) in f.image_legend.iter().enumerate(){let y=r.1+48.+i as f32*row;panel(pm,(x,y+5.,18.,18.),&b.color);text(pm,g,font,&b.label,(x+28.,y,width-28.,row-2.),23.,"#FFFFFF");}
    text(pm,g,font,&f.credit,(r.0+8.,r.1+r.3-34.,r.2-16.,30.),18.,"#B9C9D8");
}
fn finish_cold_compare_sample(s:Spec,f:&mut Frame,i:usize){
    if s.kind!=Kind::CriteriaCompare{return;}
    f.valid="SAMPLE • Criteria example • Dec 03, 2026".into();f.unit="°F".into();f.heading="SAMPLE • Supplied wind chill criteria".into();f.note="SAMPLE ONLY • Supplied example thresholds • Not operational NWS criteria".into();
    if let Some(sc)=&mut f.scene {sc.legend_title="SAMPLE wind chill criterion • °F • Not operational criteria".into();sc.panels[0].valid=f.valid.clone();sc.panels[0].title=if i==0{"SAMPLE • Cold Weather Advisory: -10°F"}else{"SAMPLE • Extreme Cold Warning: -25°F"}.into();sc.panels[0].detail=f.note.clone();}
}
