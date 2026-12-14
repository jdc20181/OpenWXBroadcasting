//! Disk cache for model files (CWXB-109, approved by the owner as FGA-04). A model run never
//! changes once it is published, so each downloaded file is kept and used again: after a
//! restart, after moving the map away and back, and at every refresh until NOAA has a newer run.
//! Only model runs go in here, never observations, radar or alerts.

use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, SystemTime};

/// Files older than this belong to runs nobody asks for any more.
const KEEP: Duration = Duration::from_secs(3 * 24 * 3600);
const MAX_BYTES: u64 = 1024 * 1024 * 1024;
const CLEAN_EVERY_S: i64 = 30 * 60;

fn dir() -> PathBuf {
    #[cfg(test)]
    return std::env::temp_dir().join(format!("cwx-model-cache-test-{}", std::process::id()));
    #[cfg(not(test))]
    crate::config::tile_cache_dir().join("..").join("models")
}

/// Whole degrees: south, west, north, east.
pub type Box4 = (i32, i32, i32, i32);

fn file_name(kind: &str, (s, w, n, e): Box4, run: i64, lead: i64) -> String {
    format!("{kind}_{s}_{w}_{n}_{e}_{run}_{lead}.grib2")
}

/// A complete GRIB2 download: it starts with a message and ends with one's end marker, so a cut
/// transfer or an error page is never kept.
fn whole(bytes: &[u8]) -> bool {
    bytes.len() > 100 && bytes.starts_with(b"GRIB") && bytes.ends_with(b"7777")
}

pub fn get(kind: &str, area: Box4, run: i64, lead: i64) -> Option<Vec<u8>> {
    std::fs::read(dir().join(file_name(kind, area, run, lead))).ok().filter(|b| whole(b))
}

pub fn put(kind: &str, area: Box4, run: i64, lead: i64, bytes: &[u8]) {
    if !whole(bytes) {
        return;
    }
    let folder = dir();
    let path = folder.join(file_name(kind, area, run, lead));
    // Written beside and renamed, so a reader in another process never sees half a file.
    let part = path.with_extension(format!("part{}", std::process::id()));
    let saved = std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(&part, bytes)).and_then(|_| std::fs::rename(&part, &path));
    if let Err(e) = saved {
        log::debug!("model cache: {e}");
        let _ = std::fs::remove_file(&part);
    }
    clean();
}

/// The newest run with at least two files saved for this area.
pub fn newest_run(kind: &str, area: Box4) -> Option<i64> {
    let (s, w, n, e) = area;
    let prefix = format!("{kind}_{s}_{w}_{n}_{e}_");
    let mut runs: Vec<i64> = std::fs::read_dir(dir())
        .ok()?
        .flatten()
        .filter_map(|f| f.file_name().to_str()?.strip_prefix(&prefix)?.strip_suffix(".grib2")?.split('_').next()?.parse().ok())
        .collect();
    runs.sort_unstable();
    runs.windows(2).rev().find(|r| r[0] == r[1]).map(|r| r[0])
}

/// Drops old files, then the oldest ones over the size limit.
fn clean() {
    static LAST: AtomicI64 = AtomicI64::new(0);
    let now = chrono::Utc::now().timestamp();
    if now - LAST.load(Ordering::Relaxed) < CLEAN_EVERY_S {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    let Ok(files) = std::fs::read_dir(dir()) else { return };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = files
        .flatten()
        .filter_map(|f| f.metadata().ok().filter(|m| m.is_file()).and_then(|m| Some((m.modified().ok()?, m.len(), f.path()))))
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let mut total = 0;
    for (modified, size, path) in files {
        total += size;
        if total > MAX_BYTES || modified.elapsed().is_ok_and(|age| age > KEEP) {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grib(fill: u8) -> Vec<u8> {
        let mut b = b"GRIB".to_vec();
        b.extend(std::iter::repeat_n(fill, 200));
        b.extend(b"7777");
        b
    }

    #[test]
    fn keeps_whole_files_per_run_lead_and_area() {
        let (home, away) = ((35, -90, 40, -85), (35, -90, 45, -85));
        put("t1", home, 1000, 6, &grib(1));
        assert_eq!(get("t1", home, 1000, 6), Some(grib(1)));
        assert_eq!(get("t1", home, 1000, 9), None);
        assert_eq!(get("t1", home, 2000, 6), None);
        assert_eq!(get("t1", away, 1000, 6), None);
        // A cut download or an error page is not kept.
        put("t1", home, 1000, 12, &grib(1)[..150]);
        put("t1", home, 1000, 15, b"<html>busy</html>");
        assert!(get("t1", home, 1000, 12).is_none() && get("t1", home, 1000, 15).is_none());
    }

    #[test]
    fn newest_run_needs_two_files() {
        let area = (30, -95, 35, -90);
        assert_eq!(newest_run("t2", area), None);
        for (run, lead) in [(1000, 1), (1000, 2), (2000, 1), (2000, 2), (3000, 1)] {
            put("t2", area, run, lead, &grib(2));
        }
        assert_eq!(newest_run("t2", area), Some(2000));
        assert_eq!(newest_run("t2", (30, -95, 35, -9)), None);
    }
}
