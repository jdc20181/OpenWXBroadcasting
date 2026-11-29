//! "Data as CSV": the numbers and text a graphic shows, saved for the website, emergency
//! managers or checking. Every `{{binding}}` the graphic uses becomes a row; a catalog graphic's
//! live payload adds its own table (values, rows, chart points, map places).
use super::bind::Bindings;
use super::model::GraphicDoc;

fn csv(v: &str) -> String {
    let v = v.replace(['\r', '\n'], " ");
    if v.contains([',', '"']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v }
}

/// Every `{{key}}` in the graphic, in first-seen order.
pub fn keys(doc: &GraphicDoc) -> Vec<String> {
    let text = serde_json::to_string(doc).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else { break };
        let key = after[..end].trim().to_string();
        if !key.is_empty() && key.len() < 200 && !out.contains(&key) {
            out.push(key);
        }
        rest = &after[end + 2..];
    }
    out
}

/// The CSV text for a graphic.
pub fn csv_text(doc: &GraphicDoc, b: &Bindings) -> String {
    let mut out = format!("Graphic,{}\nExported,{}\n\nField,Value\n", csv(&doc.name), chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    let overrides: std::collections::HashMap<&str, &str> = doc.data_overrides.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut tables = Vec::new();
    for key in keys(doc) {
        let value = overrides.get(key.as_str()).map(|v| v.to_string()).unwrap_or_else(|| b.apply(&format!("{{{{{key}}}}}")));
        if key.starts_with("set.") && (value.starts_with("live:") || value.starts_with('{')) {
            if let Some(table) = doc.template.as_deref().and_then(|t| crate::gfx::sets::catalog_table(t, &value)) {
                tables.push((key, table));
            }
            continue;
        }
        out.push_str(&format!("{},{}\n", csv(&key), csv(&value)));
    }
    for (key, rows) in tables {
        out.push_str(&format!("\n{}\n", csv(&key)));
        for row in rows {
            out.push_str(&row.iter().map(|c| csv(c)).collect::<Vec<_>>().join(","));
            out.push('\n');
        }
    }
    out
}

/// A short description of what the graphic shows, for screen readers on social posts: its
/// visible text with live values filled in, then a catalog graphic's main values.
pub fn alt_text(doc: &GraphicDoc, b: &Bindings) -> String {
    let overrides: std::collections::HashMap<&str, &str> = doc.data_overrides.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let fill = |text: &str| -> String {
        let mut t = text.to_string();
        for (k, v) in &overrides {
            t = t.replace(&format!("{{{{{k}}}}}"), v);
        }
        b.apply(&t)
    };
    let mut parts: Vec<String> = Vec::new();
    for l in doc.layers.iter().filter(|l| l.visible) {
        if let super::model::LayerKind::Text { text, .. } | super::model::LayerKind::Ticker { text, .. } = &l.kind {
            let v = fill(text).split_whitespace().collect::<Vec<_>>().join(" ");
            if !v.is_empty() && v != "--" && !v.starts_with("live:") && !parts.iter().any(|p| p.eq_ignore_ascii_case(&v)) {
                parts.push(v);
            }
        }
    }
    if let Some(t) = doc.template.as_deref() {
        for key in keys(doc).into_iter().filter(|k| k.starts_with("set.") && k.contains("payload")) {
            let raw = overrides.get(key.as_str()).map(|v| v.to_string()).unwrap_or_else(|| b.apply(&format!("{{{{{key}}}}}")));
            if let Some(rows) = crate::gfx::sets::catalog_table(t, &raw) {
                for row in rows.into_iter().skip(2).take(8) {
                    let line = row.into_iter().filter(|c| !c.is_empty()).collect::<Vec<_>>().join(": ");
                    if !line.is_empty() && !parts.contains(&line) {
                        parts.push(line);
                    }
                }
            }
        }
    }
    let mut out = format!("{}. ", doc.name.trim_end_matches('.'));
    for p in parts {
        if out.chars().count() + p.chars().count() > 480 {
            break;
        }
        out.push_str(&p);
        out.push_str(". ");
    }
    out.trim().to_string()
}

/// Write the CSV to Exports and return its path.
pub fn export(doc: &GraphicDoc, b: &Bindings) -> anyhow::Result<std::path::PathBuf> {
    let dir = crate::library::exports_dir();
    std::fs::create_dir_all(&dir)?;
    let clean: String = doc.name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let path = dir.join(format!("{clean}_data_{}.csv", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S")));
    std::fs::write(&path, csv_text(doc, b))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_keys_once_and_quotes_values() {
        let mut d = GraphicDoc::new("Test", "Test", None);
        d.layers.push(crate::gfx::model::Layer::text("a", 0., 0., 10., 10., "{{temp}} and {{ temp }} at {{station}}", "$display", 20., crate::gfx::text::Weight::Bold, "#FFFFFF", crate::gfx::text::Align::Left));
        assert_eq!(super::keys(&d), vec!["temp".to_string(), "station".to_string()]);
        assert_eq!(super::csv("a, b"), "\"a, b\"");
        let b = crate::gfx::bind::Bindings::default();
        d.data_overrides.push(("temp".into(), "47°F".into()));
        let alt = super::alt_text(&d, &b);
        assert!(alt.starts_with("Test. ") && alt.contains("47°F"), "{alt}");
    }
    use super::GraphicDoc;
}
