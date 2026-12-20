//! "Watching now" counter (CWXB-134). While the station is streaming to YouTube, reads the public
//! live page from Settings > youtube_live_url once a minute and pulls out the "N watching now"
//! number. No API key, no paid service, nothing sent but a normal page request. The number is
//! bound as {{live.watching}} (e.g. "1,234") and {{live.watching_text}} ("1,234 watching");
//! both are empty when there is no count, so graphics can hide.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(60);

#[derive(Default)]
struct State {
    count: Option<u64>,
    last_try: Option<Instant>,
    busy: bool,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(State::default()))
}

/// The latest count, if the stream is live and the page showed one.
pub fn count() -> Option<u64> {
    state().lock().ok().and_then(|s| s.count)
}

/// Called on the app tick. `live` = streaming to YouTube now.
pub fn tick(settings: &crate::config::Settings, live: bool) {
    let url = settings.youtube_live_url.trim().to_string();
    let Ok(mut s) = state().lock() else { return };
    if !live || !is_youtube_url(&url) {
        s.count = None;
        s.last_try = None;
        return;
    }
    if s.busy || s.last_try.is_some_and(|t| t.elapsed() < EVERY) {
        return;
    }
    s.busy = true;
    s.last_try = Some(Instant::now());
    drop(s);
    crate::net::spawn(async move {
        let result = async {
            let resp = crate::net::http()
                .get(&url)
                .header("Accept-Language", "en-US,en;q=0.9")
                .timeout(Duration::from_secs(20))
                .send()
                .await?
                .error_for_status()?;
            anyhow::Ok(resp.text().await?)
        }
        .await;
        if let Ok(mut s) = state().lock() {
            s.busy = false;
            match result {
                Ok(html) => s.count = parse_watching(&html),
                Err(e) => log::debug!("watching-now counter: {e}"),
            }
        }
    });
}

fn is_youtube_url(url: &str) -> bool {
    let u = url.trim().to_lowercase();
    (u.starts_with("https://") || u.starts_with("http://")) && (u.contains("youtube.com/") || u.contains("youtu.be/"))
}

/// "1234" -> "1,234".
pub fn group(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn bind(b: &mut crate::gfx::bind::Bindings) {
    match count() {
        Some(n) => {
            b.set("live.watching", &group(n));
            b.set("live.watching_text", &format!("{} watching", group(n)));
        }
        None => {
            b.set("live.watching", "");
            b.set("live.watching_text", "");
        }
    }
}

/// Reads the viewer count from a YouTube live page. Tries the page data first
/// ("concurrentViewers":"123"), then the visible text ("1,234 watching now").
pub fn parse_watching(html: &str) -> Option<u64> {
    if let Some(i) = html.find("\"concurrentViewers\":\"") {
        let rest = &html[i + "\"concurrentViewers\":\"".len()..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse() {
            return Some(n);
        }
    }
    let i = html.find(" watching")?;
    // Walk back over the number, allowing the JSON-split form `"1,234"},{"text":" watching now`.
    let start = html[..i].char_indices().rev().nth(200).map(|(j, _)| j).unwrap_or(0);
    let head = html[start..i].replace("\"},{\"text\":\"", "");
    let head = head.trim_end_matches(|c: char| c == '"' || c.is_whitespace());
    let num: String = head.chars().rev().take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.').collect::<Vec<_>>().into_iter().rev().collect();
    let digits: String = num.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_counts_from_live_pages() {
        assert_eq!(parse_watching(r#"..."concurrentViewers":"4321"..."#), Some(4321));
        assert_eq!(parse_watching("<span>1,234 watching now</span>"), Some(1234));
        assert_eq!(parse_watching(r#"{"runs":[{"text":"57"},{"text":" watching now"}]}"#), Some(57));
        assert_eq!(parse_watching("no stream here"), None);
        assert_eq!(group(1234567), "1,234,567");
        assert_eq!(group(12), "12");
    }

    #[test]
    fn binds_empty_when_not_live() {
        let mut b = crate::gfx::bind::Bindings::default();
        bind(&mut b);
        assert_eq!(b.get("live.watching"), Some(""));
    }
}
