//! Find and replace across saved graphics and shows: change a sponsor name, phone number or
//! slogan everywhere at once. Only text is touched; ids, media paths, fonts, colours, bindings
//! keys and other machine fields are skipped, so nothing stops working after a replace.
use serde_json::Value;

/// Field names that hold machine values, never words shown on air.
fn skip_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k == "id"
        || k.ends_with("_id")
        || k.ends_with("id")
            && k.len() > 2
            && !k.ends_with("valid")
        || ["media", "path", "file", "font", "color", "colour", "src", "url", "icon", "kind", "fit", "ease", "binding", "template", "folder", "category", "anim", "effect", "diagram", "palette", "tags", "approved_by"]
            .iter()
            .any(|w| k.contains(w))
}

/// Count matches of `find` in `text`.
fn count_in(text: &str, find: &str, case: bool) -> usize {
    if find.is_empty() {
        return 0;
    }
    if case {
        text.matches(find).count()
    } else {
        text.to_lowercase().matches(&find.to_lowercase()).count()
    }
}

/// Replace every match (case-insensitive keeps the rest of the text as it was).
fn replace_text(text: &str, find: &str, with: &str, case: bool) -> String {
    if find.is_empty() {
        return text.to_string();
    }
    if case {
        return text.replace(find, with);
    }
    let (lower, needle) = (text.to_lowercase(), find.to_lowercase());
    // Lowercasing can change byte lengths for a few scripts; fall back to exact matching then.
    if lower.len() != text.len() {
        return text.replace(find, with);
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (i, _) in lower.match_indices(&needle) {
        out.push_str(&text[last..i]);
        out.push_str(with);
        last = i + needle.len();
    }
    out.push_str(&text[last..]);
    out
}

/// Walk a JSON value; count (and, with `with`, replace) matches in text fields. Returns the count.
pub fn walk(v: &mut Value, find: &str, with: Option<&str>, case: bool) -> usize {
    match v {
        Value::String(s) => {
            let n = count_in(s, find, case);
            if n > 0 {
                if let Some(w) = with {
                    *s = replace_text(s, find, w, case);
                }
            }
            n
        }
        Value::Array(a) => a.iter_mut().map(|x| walk(x, find, with, case)).sum(),
        Value::Object(m) => m.iter_mut().filter(|(k, _)| !skip_key(k)).map(|(_, x)| walk(x, find, with, case)).sum(),
        _ => 0,
    }
}

/// Count, and optionally replace, in one serialisable item. Returns (count, changed item).
pub fn apply_to<T: serde::Serialize + serde::de::DeserializeOwned>(item: &T, find: &str, with: Option<&str>, case: bool) -> (usize, Option<T>) {
    let Ok(mut v) = serde_json::to_value(item) else { return (0, None) };
    let n = walk(&mut v, find, with, case);
    if n == 0 || with.is_none() {
        return (n, None);
    }
    (n, serde_json::from_value(v).ok())
}

/// One place a match was found.
#[derive(Clone, Debug)]
pub struct Hit {
    pub kind: &'static str,
    pub name: String,
    pub count: usize,
}

/// Matches across the saved library (graphics, then shows).
pub fn preview(find: &str, case: bool) -> Vec<Hit> {
    let mut out = Vec::new();
    for g in crate::library::list_graphics() {
        let (count, _) = apply_to(&g, find, None, case);
        if count > 0 {
            out.push(Hit { kind: "Graphic", name: g.name.clone(), count });
        }
    }
    for s in crate::library::list_shows() {
        let (count, _) = apply_to(&s, find, None, case);
        if count > 0 {
            out.push(Hit { kind: "Show", name: s.name.clone(), count });
        }
    }
    out
}

/// Replace across the saved library. Each changed graphic keeps a version first (save_graphic
/// does that), so a replace can be undone from the graphic's Versions list.
/// Returns (matches replaced, items changed).
pub fn replace_all(find: &str, with: &str, case: bool) -> anyhow::Result<(usize, usize)> {
    let (mut total, mut items) = (0, 0);
    for g in crate::library::list_graphics() {
        if let (n, Some(mut changed)) = apply_to(&g, find, Some(with), case) {
            crate::library::save_graphic(&mut changed)?;
            total += n;
            items += 1;
        }
    }
    for s in crate::library::list_shows() {
        if let (n, Some(mut changed)) = apply_to(&s, find, Some(with), case) {
            crate::library::save_show(&mut changed)?;
            total += n;
            items += 1;
        }
    }
    Ok((total, items))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replaces_words_but_not_machine_fields() {
        let mut v = serde_json::json!({
            "id": "acme-1",
            "name": "Acme Hardware forecast",
            "layers": [
                { "kind": "Text", "text": "Sponsored by ACME HARDWARE • 555-0100", "font": "Acme Sans", "media": "acme.png" },
                { "text": "acme hardware" }
            ]
        });
        assert_eq!(walk(&mut v.clone(), "acme hardware", None, false), 3);
        assert_eq!(walk(&mut v.clone(), "Acme Hardware", None, true), 1);
        walk(&mut v, "acme hardware", Some("Smith Lumber"), false);
        assert_eq!(v["id"], "acme-1");
        assert_eq!(v["name"], "Smith Lumber forecast");
        assert_eq!(v["layers"][0]["text"], "Sponsored by Smith Lumber • 555-0100");
        assert_eq!(v["layers"][0]["font"], "Acme Sans");
        assert_eq!(v["layers"][0]["media"], "acme.png");
        assert_eq!(v["layers"][1]["text"], "Smith Lumber");
    }
}
