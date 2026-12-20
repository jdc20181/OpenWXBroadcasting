//! Built-in help (CWXB-126): short how-to pages inside the app. F1 opens the page for the tab
//! you are on; the help panel searches every page by title, words and tags. Pages are plain
//! text so the app needs no web view or internet connection to show them.

/// One help page. `workspace` is the tab it belongs to (`Workspace::label`), or "" for general
/// pages.
pub struct Page {
    pub id: &'static str,
    pub title: &'static str,
    pub workspace: &'static str,
    pub tags: &'static str,
    /// Paragraphs; a line starting with "- " is a bullet.
    pub body: &'static [&'static str],
}

pub const PAGES: &[Page] = &[
    Page {
        id: "start",
        title: "Getting started",
        workspace: "",
        tags: "first run setup home location station welcome",
        body: &[
            "Set your station first: Settings holds your station name, home location and brand colours. Every graphic, map and forecast uses that home location.",
            "The tabs across the top are your workspaces:",
            "- Weather Desk: the page the app opens on, with your tools. Severe and Winter are tabs inside it.",
            "- Map Studio: the live weather map. Map layers shows every map as a picture.",
            "- Graphics: build and edit on-air graphics.",
            "- Show: run a show scene by scene.",
            "- Live: outputs, streaming and recording.",
            "Press F1 on any tab to open its help page.",
        ],
    },
    Page {
        id: "map",
        title: "Map Studio",
        workspace: "Map Studio",
        tags: "radar satellite layers overlays basemap zoom futurecast chance warnings",
        body: &[
            "Map Studio is the live map. The toolbar along the top picks what the map shows; the context bar under it changes with the tool you picked.",
            "- Map layers (Ctrl+4, or the button at the right of the ribbon tabs) shows every map as a picture. Click one to put it on the map, star the ones you use most, or press Expand to see them all at once. The ribbon has the same choices as quick buttons.",
            "- Radar and satellite: choose a product and a loop length. Radar refreshes by itself; F5 refreshes it now.",
            "- Overlays: warnings, watches, outlooks, roads, lightning and chance maps (from NOAA forecasters or the NOAA GEFS ensemble).",
            "- Futurecast plays model forecasts on the same map.",
            "Ctrl+M sends the live map to air.",
        ],
    },
    Page {
        id: "severe",
        title: "Severe Center and Severe Mode",
        workspace: "Severe Center",
        tags: "warning tornado thunderstorm alert crawl severe mode f9 breaking",
        body: &[
            "Severe Center lists the alerts for your area, newest and most important first, with the graphics for each one ready to take.",
            "Severe Mode (F9) switches the whole app to storm coverage: the alert crawl stays on, warnings come first in the show and the map follows the most important warning.",
            "Press F9 again to leave Severe Mode.",
        ],
    },
    Page {
        id: "winter",
        title: "Winter Studio",
        workspace: "Winter Studio",
        tags: "snow ice zones totals accumulation winter storm map legend",
        body: &[
            "Winter Studio builds snow and ice maps. Draw zones on the map, give each one an amount, and the legend builds itself from the zone labels.",
            "Chance maps show the chance of 1 inch of snow or a glaze of ice; pick NOAA forecasters or the GEFS ensemble as the source.",
        ],
    },
    Page {
        id: "graphics",
        title: "Graphics Studio",
        workspace: "Graphics",
        tags: "template edit layers text image chart animation export catalog theme style colors look season",
        body: &[
            "Graphics Studio holds every on-air graphic. Pick one from the catalog to edit it, or start from a template.",
            "More themes shows every theme as a picture. Click one and all your graphics change to it; Station colors goes back to your own brand.",
            "Text in double braces, like {{temp}} or {{live.watching}}, fills in with live data. Layers can hide themselves when their data is empty.",
            "Ctrl+Enter takes the graphic you are editing to air.",
        ],
    },
    Page {
        id: "show",
        title: "Show Builder",
        workspace: "Show",
        tags: "rundown scenes next previous youtube chapters title description run show",
        body: &[
            "The Show tab is your rundown. Add scenes, set how long each one runs and press Space for the next scene (Left arrow for the previous one).",
            "The YouTube group can copy a ready-made title and description for today's show and open the YouTube upload page.",
        ],
    },
    Page {
        id: "live",
        title: "Going live",
        workspace: "Live",
        tags: "stream obs youtube rtmp record output window go live destination watching",
        body: &[
            "The Live tab holds your outputs: the output window (F10), streaming destinations, OBS, music and recording (Ctrl+R).",
            "When you stream to YouTube and your live link is set in Settings, the \"Watching Now Bug\" graphic shows how many people are watching. It hides itself when you are not live.",
        ],
    },
    Page {
        id: "desk",
        title: "Weather Desk",
        workspace: "Weather Desk",
        tags: "home start page resume tools notebook publishing viewers closings emergency workflow science lab data discovery",
        body: &[
            "The app opens on the Weather Desk (Ctrl+0). Pick up your last session at the top, or start on the live radar, the map layers, graphics or a show.",
            "The cards below open your tools: the forecast editor, forecaster notebook, science lab, event history, viewer submissions, closings, emergency operations, publishing, workflow automation and the on-air check.",
            "Severe Weather and Winter Weather are tabs at the top of the desk. The line at the bottom of the page switches between opening here and going straight back to your last session.",
        ],
    },
    Page {
        id: "media",
        title: "Media",
        workspace: "Media",
        tags: "images video music files library",
        body: &["Media holds your images, video and music. Files you add here can be used in any graphic or show."],
    },
    Page {
        id: "keys",
        title: "Keyboard shortcuts",
        workspace: "",
        tags: "keys shortcuts hotkeys keyboard f1 f5 f9 f10",
        body: &[
            "- F1: help for this tab.",
            "- Ctrl+Shift+B: report a bug. Ctrl+Shift+D: developer logs.",
            "The on-air keys (take, next scene, Severe Mode, record and more) can be changed in Settings > Shortcuts; the list there shows the keys you use now.",
        ],
    },
    Page {
        id: "bugs",
        title: "Reporting a problem",
        workspace: "",
        tags: "bug report crash problem error logs",
        body: &[
            "Press Ctrl+Shift+B to report a bug. The report saves a screenshot and the recent log with it, so describe what you did and what you expected.",
            "Dev logs (Ctrl+Shift+D, or the link in the status bar) show errors and warnings as they happen.",
        ],
    },
    Page {
        id: "updates",
        title: "Updates",
        workspace: "",
        tags: "update version install new release",
        body: &[
            "The status bar shows your version and build. When a new version is out, a notice appears there.",
            "Your library (Documents\\OpenWX) is never removed by an update.",
        ],
    },
];

/// The help page for a tab (falls back to Getting started).
pub fn for_workspace(label: &str) -> &'static Page {
    PAGES.iter().find(|p| p.workspace == label).unwrap_or(&PAGES[0])
}

pub fn by_id(id: &str) -> Option<&'static Page> {
    PAGES.iter().find(|p| p.id == id)
}

/// Pages matching every word of the query (title, tags and text), best first: title matches
/// before tag matches before text matches. An empty query lists every page.
pub fn search(query: &str) -> Vec<&'static Page> {
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.is_empty() {
        return PAGES.iter().collect();
    }
    let mut hits: Vec<(u32, usize, &'static Page)> = PAGES
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let title = p.title.to_lowercase();
            let tags = p.tags.to_lowercase();
            let text = p.body.join(" ").to_lowercase();
            let mut score = 0;
            for w in &words {
                score += if title.contains(w.as_str()) {
                    3
                } else if tags.contains(w.as_str()) {
                    2
                } else if text.contains(w.as_str()) {
                    1
                } else {
                    return None;
                };
            }
            Some((score, i, p))
        })
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    hits.into_iter().map(|h| h.2).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tab_has_a_page_and_search_ranks() {
        for ws in crate::app::Workspace::ALL {
            let label = ws.label();
            if label == "Show" || label == "Live" || label == "Graphics" || label.contains("Studio") || label.contains("Center") || label == "Weather Desk" || label == "Media" {
                assert_eq!(for_workspace(label).workspace, label, "{label} has no help page");
            }
        }
        assert_eq!(search("").len(), PAGES.len());
        assert_eq!(search("tornado")[0].id, "severe");
        assert_eq!(search("watching")[0].id, "live");
        assert!(search("zzzz nothing").is_empty());
        assert!(PAGES.iter().all(|p| by_id(p.id).is_some()));
    }
}
