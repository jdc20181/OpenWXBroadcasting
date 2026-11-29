//! As-run log: what went to air, when, and for how long, written as one CSV per day in the
//! Exports folder ("As-run log 2026-11-26.csv"). Proof of play for sponsors and a record for
//! storm days. A row is written when the item leaves air (or the app closes).
use chrono::{DateTime, Local};
use std::io::Write;

#[derive(Default)]
pub struct AsRun {
    current: Option<(String, DateTime<Local>)>,
}

fn csv(v: &str) -> String {
    if v.contains([',', '"', '\n']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.to_string() }
}

pub fn path_for(day: chrono::NaiveDate) -> std::path::PathBuf {
    crate::library::exports_dir().join(format!("As-run log {}.csv", day.format("%Y-%m-%d")))
}

impl AsRun {
    /// Note what is on air now; when it changed, the previous item's row is written.
    pub fn note(&mut self, on_air: &str, black: bool) {
        let label = if black { "Black (output faded to black)" } else { on_air };
        if self.current.as_ref().is_some_and(|(l, _)| l == label) {
            return;
        }
        self.flush();
        self.current = Some((label.to_string(), Local::now()));
    }

    /// Write the item on air now (it ends now).
    pub fn flush(&mut self) {
        let Some((label, start)) = self.current.take() else { return };
        let end = Local::now();
        let secs = (end - start).num_milliseconds() as f64 / 1000.;
        if secs < 0.5 {
            return;
        }
        let path = path_for(start.date_naive());
        let new = !path.exists();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) else {
            log::warn!("as-run log: can't write {}", path.display());
            return;
        };
        if new {
            let _ = writeln!(f, "Started,Ended,Seconds,On air");
        }
        let _ = writeln!(f, "{},{},{:.1},{}", start.format("%Y-%m-%d %H:%M:%S"), end.format("%Y-%m-%d %H:%M:%S"), secs, csv(&label));
    }
}

impl Drop for AsRun {
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn quotes_commas() {
        assert_eq!(super::csv("Rain, then snow"), "\"Rain, then snow\"");
        assert_eq!(super::csv("Say \"hi\""), "\"Say \"\"hi\"\"\"");
        assert_eq!(super::csv("Live map"), "Live map");
    }
}
