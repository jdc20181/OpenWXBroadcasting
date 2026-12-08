// Use existing reviewed reference copy in sample mode; never generic placeholder prose.
// Production producers and their reference content remain unchanged.
fn finish_reference_sample(s:Spec,d:&mut GraphicDoc)->bool {
    let Some(Fam::Text(i))=family(s)else{return false;};
    let Some(p)=text_card(s,i)else{return false;};
    let raw=serde_json::to_string(&p).unwrap();
    if checked(s,&raw).is_none(){return false;}
    d.data_overrides.extend([(format!("{}.payload",prefix(s)),raw),(format!("{}.source",prefix(s)),p.source.clone()),(format!("{}.subtitle",prefix(s)),"Educational reference • General guidance".into()),(format!("{}.note",prefix(s)),p.frames[0].note.clone())]);true
}
#[cfg(test)]
mod finish_reference_tests {
 use super::*;
 #[test]
 fn reviewed_reference_samples_use_existing_product_copy_and_attribution(){
  let mut count=0;
  for &s in SPECS.iter().filter(|s|matches!(family(**s),Some(Fam::Text(_)))){
   let Some(Fam::Text(i))=family(s)else{unreachable!()};let mut doc=build(s.key).unwrap();sample(&mut doc);
   let raw=&doc.data_overrides.iter().find(|(k,_)|k==&format!("{}.payload",prefix(s))).unwrap().1;let p=checked(s,raw).expect(s.key);
   assert_eq!(p.source,REFERENCE_TEXT[i].1);assert_eq!(p.frames[0].bullets,REFERENCE_TEXT[i].2.iter().map(|v|cut(v,350)).collect::<Vec<_>>());assert!(p.frames[0].values.is_empty());count+=1;
  }
  assert_eq!(count,366);
 }
 #[test]
 fn finish_producer_readiness_report(){
  let Some(path)=std::env::var_os("CWX_FINISH_READINESS_FILE")else{return;};let c=live_tests::fixture();let mut rows=Vec::new();
  for &s in SPECS {
   let family_name=family(s).map(|f|match f{Fam::Text(_)=>"Text".into(),v=>format!("{v:?}")});
   let valid=family_name.is_some()&&(0..s.pages.max(1)).all(|page|produce(s,page,&c).and_then(|p|checked(s,&serde_json::to_string(&p).unwrap())).is_some());
   rows.push(serde_json::json!({"id":s.id,"key":s.key,"title":s.title,"family":family_name,"valid":valid,"pages":s.pages,"scope":s.scope,"period":s.period}));
  }
  std::fs::write(path,serde_json::to_vec_pretty(&rows).unwrap()).unwrap();
 }
}
