//! Shows: an ordered rundown of map scenes and graphics, played to Program.

use serde::{Deserialize, Serialize};

use crate::{gfx::model::{new_id, GraphicDoc}, map::scene::MapScene};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Transition {
    Cut,
    Fade,
    Wipe,
    /// Map → map: animate the camera from the current view (MapLibre-style flyTo).
    Fly,
}

impl Transition {
    pub const ALL: [Transition; 4] = [Transition::Cut, Transition::Fade, Transition::Wipe, Transition::Fly];

    pub fn label(self) -> &'static str {
        match self {
            Transition::Cut => "Cut",
            Transition::Fade => "Fade",
            Transition::Wipe => "Wipe",
            Transition::Fly => "Fly",
        }
    }

    pub fn seconds(self) -> f32 {
        match self {
            Transition::Cut => 0.0,
            Transition::Fade => 0.6,
            Transition::Wipe => 0.5,
            Transition::Fly => 2.2,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type")]
pub enum SceneKind {
    Map { map: MapScene },
    /// A graphic; `doc` is a snapshot, refreshed from the library when the show plays.
    Graphic { graphic_id: String, doc: GraphicDoc },
    Clip { media: String },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Scene {
    pub id: String,
    pub title: String,
    pub kind: SceneKind,
    /// Seconds before auto-advancing (0 = hold until Next).
    pub duration: f32,
    pub transition: Transition,
    #[serde(default)]
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soundtrack: Option<String>,    /// Map scenes: hold the latest radar frame instead of playing the loop on air.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub map_still: bool,
}

impl Scene {
    pub fn map(title: &str, map: MapScene) -> Self {
        Self {
            id: new_id(),
            title: title.into(),
            kind: SceneKind::Map { map },
            duration: 12.0,
            transition: Transition::Fly,
            notes: String::new(),
            soundtrack: None,
            map_still: false,
        }
    }

    pub fn graphic(doc: &GraphicDoc) -> Self {
        Self {
            id: new_id(),
            title: doc.name.clone(),
            kind: SceneKind::Graphic {
                graphic_id: doc.id.clone(),
                doc: doc.clone(),
            },
            duration: if doc.duration > 0.0 { doc.duration } else { 8.0 },
            transition: Transition::Fade,
            notes: String::new(),
            soundtrack: None,
            map_still: false,
        }
    }

    pub fn clip(media: String) -> Self {
        Self {
            id: new_id(), title: media.clone(), kind: SceneKind::Clip { media },
            duration: 0.0, transition: Transition::Fade, notes: String::new(),
            soundtrack: None,
            map_still: false,
        }
    }

    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            SceneKind::Map { ref map } if map.data.play_on_take || map.radar_replay.is_some() || map.site_replay.as_ref().is_some_and(|replay| replay.scans.len() > 1) => "LOOP",
            SceneKind::Map { .. } => "MAP",
            SceneKind::Graphic { .. } => "GFX",
            SceneKind::Clip { .. } => "CLIP",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Show {
    pub id: String,
    pub name: String,
    pub scenes: Vec<Scene>,
    #[serde(default)]
    pub loop_show: bool,
    #[serde(default)]
    pub updated: i64,
    /// Show soundtrack: a Media file that loops under every scene while the show runs.
    /// Older saved shows have none.
    #[serde(default)]
    pub soundtrack: Option<String>,
    #[serde(default = "default_bed_volume")]
    pub soundtrack_volume: f32,
}

fn default_bed_volume() -> f32 {
    0.6
}

impl Show {
    pub fn new(name: &str) -> Self {
        Self {
            id: new_id(),
            name: name.into(),
            scenes: Vec::new(),
            loop_show: false,
            updated: chrono::Utc::now().timestamp(),
            soundtrack: None,
            soundtrack_volume: default_bed_volume(),
        }
    }

    pub fn total_seconds(&self) -> f32 {
        self.scenes.iter().map(|s| s.duration.max(0.0)).sum()
    }

    /// Scale the timed scenes so the show runs `target` seconds (CWXB-186, for Shorts and Reels).
    /// Scenes that wait for Next keep their place and aren't counted; each timed scene keeps at
    /// least 2 seconds; times round to half seconds and the longest scene takes the remainder.
    /// False when there is nothing to scale or the scenes can't fit.
    pub fn fit_to(&mut self, target: f32) -> bool {
        const MIN: f32 = 2.0;
        let timed: Vec<usize> = self.scenes.iter().enumerate().filter(|(_, s)| s.duration > 0.0).map(|(i, _)| i).collect();
        let now: f32 = timed.iter().map(|&i| self.scenes[i].duration).sum();
        if timed.is_empty() || now <= 0.0 || target < MIN * timed.len() as f32 {
            return false;
        }
        let k = target / now;
        for &i in &timed {
            self.scenes[i].duration = ((self.scenes[i].duration * k * 2.0).round() / 2.0).max(MIN);
        }
        let got: f32 = timed.iter().map(|&i| self.scenes[i].duration).sum();
        if let Some(&longest) = timed.iter().max_by(|a, b| self.scenes[**a].duration.total_cmp(&self.scenes[**b].duration)) {
            self.scenes[longest].duration = (self.scenes[longest].duration + target - got).max(MIN);
        }
        true
    }

    /// Save for YouTube (CWXB-197): a video title from the show's name, the station and the date
    /// ("Morning Weather · OpenWX · Tue Dec 15, 2026"), within YouTube's 100 characters.
    pub fn youtube_title(&self, station: &str, date: chrono::NaiveDate) -> String {
        let name = if self.name.trim().is_empty() { "Weather Update" } else { self.name.trim() };
        let mut parts = vec![name.to_string()];
        if !station.trim().is_empty() && !name.contains(station.trim()) {
            parts.push(station.trim().to_string());
        }
        parts.push(date.format("%a %b %-d, %Y").to_string());
        let title: String = parts.join(" · ").replace(['<', '>'], "");
        title.chars().take(100).collect()
    }

    /// Save for YouTube (CWXB-197): a description with a line about the show, what is in it,
    /// the chapters (when there are enough for YouTube) and the place and station.
    pub fn youtube_description(&self, station: &str, place: &str, date: chrono::NaiveDate) -> String {
        let mut out = Vec::new();
        let who = if station.trim().is_empty() { "Your local weather".to_string() } else { station.trim().to_string() };
        let at = if place.trim().is_empty() { String::new() } else { format!(" for {}", place.trim()) };
        out.push(format!("{who} weather update{at}, {}.", date.format("%A, %B %-d, %Y")));
        let (chapters, _) = self.youtube_chapters(10.0);
        if chapters.len() >= 3 {
            out.push(String::new());
            out.push("Chapters:".into());
            out.extend(chapters);
        } else {
            let topics: Vec<&str> = self.scenes.iter().map(|s| s.title.trim()).filter(|t| !t.is_empty()).collect();
            if !topics.is_empty() {
                out.push(String::new());
                out.push(format!("In this update: {}.", topics.join(", ")));
            }
        }
        out.push(String::new());
        out.push("Forecast data: NOAA / National Weather Service.".into());
        // YouTube's limit is 5,000 characters and no angle brackets.
        out.join("\n").replace(['<', '>'], "").chars().take(5000).collect()
    }

    /// YouTube chapters from the rundown (CWXB-199): "0:00 Radar", "1:12 7-Day Forecast"...
    /// Times add up each scene's planned length. YouTube wants the first chapter at 0:00, at least
    /// three chapters and each one 10 seconds or longer, so a shorter scene (an open, a bumper)
    /// folds into the next chapter, which then starts where it did; a short last scene folds into
    /// the one before. Untitled scenes and repeats of the same title join the chapter before.
    /// Scenes that hold until Next (or a clip's own length) count as `hold_secs`, and the second
    /// value says how many there were, since times after them are estimates.
    pub fn youtube_chapters(&self, hold_secs: f32) -> (Vec<String>, usize) {
        // (start, title, length)
        let mut chapters: Vec<(f32, String, f32)> = Vec::new();
        let mut t = 0.0f32;
        let mut holds = 0;
        for s in &self.scenes {
            let title = s.title.trim();
            let len = if s.duration > 0.0 { s.duration } else { holds += 1; hold_secs };
            match chapters.last_mut() {
                Some(last) if title.is_empty() || last.1 == title => last.2 += len,
                _ => chapters.push((t, if title.is_empty() { "Show".to_string() } else { title.to_string() }, len)),
            }
            t += len;
        }
        let mut i = 0;
        while i < chapters.len() {
            if chapters[i].2 < 10.0 && chapters.len() > 1 {
                let cur = chapters.remove(i);
                if i < chapters.len() {
                    chapters[i].0 = cur.0;
                    chapters[i].2 += cur.2;
                } else {
                    chapters[i - 1].2 += cur.2;
                }
                continue;
            }
            i += 1;
        }
        let stamp = |secs: f32| {
            let s = secs.round() as u64;
            if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
        };
        (chapters.into_iter().map(|(at, title, _)| format!("{} {title}", stamp(at))).collect(), holds)
    }
}

#[cfg(test)]
mod chapter_tests {
    use super::*;

    fn scene(title: &str, duration: f32) -> Scene {
        Scene { id: new_id(), title: title.into(), kind: SceneKind::Clip { media: String::new() }, duration, transition: Transition::Fade, notes: String::new(), soundtrack: None, map_still: false }
    }

    #[test]
    fn chapters_start_at_zero_and_fold_short_scenes() {
        let mut show = Show::new("Test");
        show.scenes = vec![scene("Open", 5.0), scene("Radar", 30.0), scene("Bumper", 4.0), scene("7-Day Forecast", 72.0), scene("Sign-Off", 12.0)];
        let (ch, holds) = show.youtube_chapters(10.0);
        assert_eq!(holds, 0);
        // "Open" (5 s) folds forward into Radar, which takes 0:00; the bumper folds into the 7-day.
        assert_eq!(ch, ["0:00 Radar", "0:35 7-Day Forecast", "1:51 Sign-Off"]);
        show.scenes[2].duration = 0.0;
        assert_eq!(show.youtube_chapters(10.0).1, 1);
    }

    #[test]
    fn youtube_title_and_description() {
        let mut show = Show::new("Morning Weather");
        show.scenes = vec![scene("Radar", 30.0), scene("7-Day Forecast", 72.0), scene("Sign-Off", 12.0)];
        let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        assert_eq!(show.youtube_title("Station 9", date), "Morning Weather · Station 9 · Tue Dec 15, 2026");
        let d = show.youtube_description("Station 9", "Jasper, IN", date);
        assert!(d.starts_with("Station 9 weather update for Jasper, IN, Tuesday, December 15, 2026."));
        assert!(d.contains("Chapters:\n0:00 Radar\n0:30 7-Day Forecast"));
        show.scenes.truncate(1);
        assert!(show.youtube_description("", "", date).contains("In this update: Radar."));
    }

    #[test]
    fn fit_to_scales_timed_scenes_to_the_target() {
        let mut show = Show::new("Test");
        show.scenes = vec![scene("Open", 5.0), scene("Radar", 30.0), scene("Hold", 0.0), scene("7-Day", 72.0), scene("Sign-Off", 13.0)];
        assert!(show.fit_to(60.0));
        assert!((show.total_seconds() - 60.0).abs() < 0.01, "{}", show.total_seconds());
        assert_eq!(show.scenes[2].duration, 0.0, "hold scenes stay holds");
        assert!(show.scenes.iter().filter(|s| s.duration > 0.0).all(|s| s.duration >= 2.0));
        assert!(!show.fit_to(4.0), "four timed scenes can't fit in 4 seconds");
    }

    /// Older .cwxshow files (saved before map_still existed) still import as .openwxshow shows.
    #[test]
    fn legacy_cwxshow_json_still_parses() {
        let mut show = Show::new("Old show");
        show.scenes = vec![scene("Radar", 30.0)];
        let mut json: serde_json::Value = serde_json::to_value(&show).unwrap();
        json["scenes"][0].as_object_mut().unwrap().remove("map_still");
        let back: Show = serde_json::from_value(json).unwrap();
        assert_eq!(back.scenes.len(), 1);
        assert!(!back.scenes[0].map_still, "old scenes keep playing the radar loop");
    }
}
