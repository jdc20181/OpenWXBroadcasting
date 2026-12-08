//! Brand kit: a station's logos and brand colours, imported from a kit (.zip or folder) into the
//! media library's own "Brand kit" folder (Media > Brand kit). The kit feeds graphics only (the
//! station logo in place of the station name, `$kit.<name>` colours, the station block colour);
//! the app's own interface colours never change.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};

use crate::config::{Brand, LibraryPaths};

/// Folder inside the media library that holds the kit. Media names are relative to the media
/// folder, so a kit logo is stored in settings as "Brand kit/<file>".
pub const KIT_DIR: &str = "Brand kit";

const IMAGE_EXTS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// What an import found and set.
#[derive(Debug, Default)]
pub struct Imported {
    pub files: usize,
    pub horizontal: Option<String>,
    pub stacked: Option<String>,
    pub emblem: Option<String>,
    pub colors: Vec<(String, String)>,
}

/// One image in the kit folder.
#[derive(Clone, Debug)]
pub struct KitImage {
    /// Media name ("Brand kit/<file>").
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
}

pub fn kit_dir() -> PathBuf {
    LibraryPaths::get().media.join(KIT_DIR)
}

/// The kit's images, sorted by name.
pub fn list() -> Vec<KitImage> {
    let Ok(entries) = std::fs::read_dir(kit_dir()) else { return Vec::new() };
    let mut out: Vec<KitImage> = entries
        .flatten()
        .filter(|e| e.path().is_file() && is_image(&e.path()))
        .map(|e| KitImage {
            name: format!("{KIT_DIR}/{}", e.file_name().to_string_lossy()),
            path: e.path(),
            bytes: e.metadata().map(|m| m.len()).unwrap_or(0),
        })
        .collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

fn is_image(p: &Path) -> bool {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).is_some_and(|e| IMAGE_EXTS.contains(&e.as_str()))
}

/// A safe file name for the flattened kit folder: "<parent folder> - <file>", ASCII only.
fn flat_name(parent: &str, file: &str) -> String {
    let clean = |s: &str| -> String { s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' }).collect() };
    let file = clean(file).trim_start_matches('.').to_string();
    let parent = clean(parent).replace('.', "_");
    if parent.is_empty() { file } else { format!("{parent} - {file}") }
}

/// Import a kit from a .zip or a folder, replacing the previous kit, and point `brand` at its
/// logos and colours. `prefer` is the station name: when a kit holds several brands (e.g.
/// "StationA" and "OtherBrand"), logos whose names match it win.
pub fn import(source: &Path, brand: &mut Brand, prefer: &str) -> Result<Imported> {
    // Collect (stored file name, bytes) for every image, plus colours.
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut colors_json: Option<Vec<u8>> = None;
    let mut take = |rel: &Path, bytes: Vec<u8>| {
        let file = rel.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        if file.eq_ignore_ascii_case("colors.json") {
            colors_json = Some(bytes);
        } else if is_image(rel) {
            let parent = rel.parent().and_then(|p| p.file_name()).map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
            files.push((flat_name(&parent, &file), bytes));
        }
    };
    if source.is_dir() {
        let mut stack = vec![source.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))?.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if let Ok(rel) = p.strip_prefix(source) {
                    if is_image(&p) || rel.file_name().is_some_and(|f| f.eq_ignore_ascii_case("colors.json")) {
                        take(rel, std::fs::read(&p)?);
                    }
                }
            }
        }
    } else {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(source)?).context("not a readable .zip")?;
        for i in 0..zip.len() {
            let mut f = zip.by_index(i)?;
            if f.is_dir() {
                continue;
            }
            // Only the entry's own name and parent folder are used: nothing is written outside
            // the kit folder whatever the archive's paths say.
            let rel = PathBuf::from(f.name()?.replace('\\', "/"));
            if !(is_image(&rel) || rel.file_name().is_some_and(|n| n.eq_ignore_ascii_case("colors.json"))) || f.size() > 40 * 1024 * 1024 {
                continue;
            }
            let mut bytes = Vec::with_capacity(f.size() as usize);
            std::io::copy(&mut f, &mut bytes)?;
            take(&rel, bytes);
        }
    }
    if files.is_empty() {
        return Err(anyhow!("no PNG, JPG or WebP images found in the kit"));
    }

    // Replace the previous kit.
    let dir = kit_dir();
    if dir.exists() {
        std::fs::remove_dir_all(&dir).with_context(|| format!("clearing {}", dir.display()))?;
    }
    std::fs::create_dir_all(&dir)?;
    let mut names: Vec<String> = Vec::new();
    for (name, bytes) in &files {
        let mut stored = name.clone();
        let mut n = 2;
        while names.contains(&stored) {
            stored = format!("{n} {name}");
            n += 1;
        }
        std::fs::write(dir.join(&stored), bytes)?;
        names.push(stored);
    }

    let colors = colors_json.as_deref().map(parse_colors).unwrap_or_default();
    if let Some(c) = &colors_json {
        let _ = std::fs::write(dir.join("colors.json"), c);
    }
    let pick = |role: &str| best(&names, role, prefer).map(|n| format!("{KIT_DIR}/{n}"));
    let out = Imported { files: names.len(), horizontal: pick("horizontal"), stacked: pick("stacked"), emblem: pick("emblem"), colors };
    apply(brand, &out);
    Ok(out)
}

/// Point the brand at the imported kit.
fn apply(brand: &mut Brand, kit: &Imported) {
    if let Some(h) = kit.horizontal.clone().or_else(|| kit.stacked.clone()) {
        brand.logo_media = Some(h);
    }
    brand.logo_stacked_media = kit.stacked.clone();
    brand.emblem_media = kit.emblem.clone();
    if !kit.colors.is_empty() {
        brand.kit_colors = kit.colors.clone();
        brand.station_block = station_block_color(&kit.colors).unwrap_or_default();
    }
}

/// `{"navy": "#132f42", ...}` → [("navy", "#132f42"), ...] (valid hex colours only, file order).
pub fn parse_colors(raw: &[u8]) -> Vec<(String, String)> {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_slice::<serde_json::Value>(raw) else { return Vec::new() };
    map.into_iter()
        .filter_map(|(k, v)| {
            let hex = v.as_str()?.trim().to_string();
            crate::gfx::parse_hex(&hex)?;
            let key: String = k.trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
            (!key.is_empty()).then_some((key, hex))
        })
        .take(12)
        .collect()
}

/// The colour for blocks behind the station logo: a colour named navy / primary / dark /
/// background, else the darkest one.
fn station_block_color(colors: &[(String, String)]) -> Option<String> {
    for want in ["navy", "primary", "dark", "background", "bg"] {
        if let Some((_, hex)) = colors.iter().find(|(k, _)| k == want) {
            return Some(hex.clone());
        }
    }
    colors
        .iter()
        .filter_map(|(_, hex)| crate::gfx::parse_hex(hex).map(|c| (0.2126 * c.red() + 0.7152 * c.green() + 0.0722 * c.blue(), hex)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, hex)| hex.clone())
}

/// Best file for a role ("horizontal", "stacked", "emblem"): the name must mention the role;
/// transparent PNGs beat flat JPGs, and names matching the station beat other brands in the kit.
fn best(names: &[String], role: &str, prefer: &str) -> Option<String> {
    let squash = |s: &str| s.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>();
    let prefer = squash(prefer);
    names
        .iter()
        .filter(|n| n.to_lowercase().contains(role))
        .max_by_key(|n| {
            let l = n.to_lowercase();
            let mut score = 0;
            if l.contains("transparent") {
                score += 4;
            }
            if l.ends_with(".png") || l.ends_with(".webp") {
                score += 2;
            }
            if !prefer.is_empty() && squash(n).contains(&prefer) {
                score += 3;
            }
            if l.contains("profile") || l.contains("social") {
                score -= 3;
            }
            score
        })
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_transparent_station_logos_and_navy_block() {
        let names: Vec<String> = [
            "Originals - StationA_Horizontal.png",
            "Originals - OtherBrand_Horizontal.jpg",
            "Transparent_Drafts - StationA_Horizontal.png",
            "Transparent_Drafts - OtherBrand_Horizontal.png",
            "Transparent_Drafts - StationA_Stacked.png",
            "Transparent - Original_Four_Season_Emblem.png",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(best(&names, "horizontal", "StationA").as_deref(), Some("Transparent_Drafts - StationA_Horizontal.png"));
        assert_eq!(best(&names, "stacked", "StationA").as_deref(), Some("Transparent_Drafts - StationA_Stacked.png"));
        assert_eq!(best(&names, "emblem", "StationA").as_deref(), Some("Transparent - Original_Four_Season_Emblem.png"));
        let colors = parse_colors(br##"{"navy": "#132f42", "white": "#ffffff", "blue": "#4795bf", "bad": "nope"}"##);
        assert_eq!(colors.len(), 3);
        assert_eq!(station_block_color(&colors).as_deref(), Some("#132f42"));
        let flat = flat_name("../../evil", "x.png");
        assert!(!flat.contains('/') && !flat.contains('\\') && !flat.starts_with('.'), "{flat}");
    }
}
