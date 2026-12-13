//! 24/7 weather channel mode (CWXB-147): the show loops unattended for days. Data keeps
//! refreshing as always; warnings break in and clear; if the show stops (or Go Live drops) it is
//! started again; and the crawl rotates the forecast and conditions when there are no alerts.
//!
//! It never starts by itself: a manual switch (Show tab, Live tab), off whenever the app opens.

use std::time::{Duration, Instant};

use crate::app::{AppState, ToastKind};

/// How long the show may sit stopped (not paused by hand) before 24/7 mode restarts it.
const SHOW_RESTART_AFTER: Duration = Duration::from_secs(10);
/// Wait before restarting a Go Live stream that dropped.
const STREAM_RETRY_AFTER: Duration = Duration::from_secs(30);
/// How often the idle crawl text is rebuilt (building bindings isn't free).
const IDLE_TEXT_EVERY: Duration = Duration::from_secs(60);

pub struct ChannelRun {
    pub started: Instant,
    /// Show or stream restarts so far (shown in the Show / Live tab).
    pub restarts: u32,
    checked: Instant,
    stopped_since: Option<Instant>,
    /// Go Live was on when 24/7 mode started: keep it up.
    keep_stream: bool,
    stream_down_since: Option<Instant>,
    /// A warning cut-in paused the show; resume it when the cut-in ends.
    pub cutin_paused_show: bool,
}

pub struct IdleCrawlCache {
    epoch: Instant,
    built: Option<Instant>,
    forecast: String,
    conditions: String,
}

impl Default for IdleCrawlCache {
    fn default() -> Self {
        Self { epoch: Instant::now(), built: None, forecast: String::new(), conditions: String::new() }
    }
}

impl AppState {
    /// The Standby slide on Program: the library graphic chosen in Settings, or the built-in
    /// Starting Soon card (created in the library the first time). It holds until the next take.
    pub fn take_standby(&mut self) {
        let chosen = self.settings.standby_graphic.trim().to_string();
        let doc = self.graphics.iter().find(|g| !chosen.is_empty() && (g.name == chosen || g.id == chosen)).cloned().or_else(|| {
            self.graphics.iter().find(|g| g.name == "Starting Soon").cloned().or_else(|| crate::gfx::templates::build("starting_soon").and_then(|d| self.save_graphic(d)))
        });
        match doc {
            Some(doc) => {
                self.take_graphic(doc, crate::show::Transition::Fade);
                self.log(0, "Standby slide on Program".to_string());
            }
            None => self.toast(ToastKind::Error, "No Standby slide found"),
        }
    }

    pub fn channel_on(&self) -> bool {
        self.channel.is_some()
    }

    /// Turn 24/7 mode on or off (only ever by hand).
    pub fn toggle_channel(&mut self) {
        if self.channel.take().is_some() {
            crate::crawl_idle::set(None);
            self.log(1, "24/7 mode off".to_string());
            self.toast(ToastKind::Info, "24/7 mode off: the show keeps running until you stop it");
            return;
        }
        if self.show.scenes.is_empty() {
            self.toast(ToastKind::Error, "24/7 mode loops your show: add scenes in the Show tab first");
            return;
        }
        self.channel = Some(ChannelRun {
            started: Instant::now(),
            restarts: 0,
            checked: Instant::now(),
            stopped_since: None,
            keep_stream: self.golive.is_some(),
            stream_down_since: None,
            cutin_paused_show: false,
        });
        if !self.show_running {
            self.resume_show();
        }
        self.idle_crawl.built = None;
        self.log(1, "24/7 mode on: the show loops, warnings break in, and it restarts itself".to_string());
        self.toast(ToastKind::Success, "24/7 mode on: the show loops until you turn it off");
    }

    /// Called from the app tick.
    pub fn channel_tick(&mut self) {
        self.idle_crawl_tick();
        let Some(run) = self.channel.as_mut() else { return };
        if run.checked.elapsed() < Duration::from_secs(2) {
            return;
        }
        run.checked = Instant::now();
        // The show: a stop that isn't a pause by hand (or a warning cut-in) gets a restart.
        let stopped = !self.show_running && self.scene_paused.is_none() && self.cutin.is_none() && !self.exporting_show;
        let mut restart_show = false;
        if stopped && !self.show.scenes.is_empty() {
            let since = *run.stopped_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= SHOW_RESTART_AFTER {
                run.stopped_since = None;
                run.restarts += 1;
                restart_show = true;
            }
        } else {
            run.stopped_since = None;
        }
        // The stream: only if Go Live was on when 24/7 mode started.
        let mut restart_stream = false;
        if run.keep_stream && self.golive.is_none() {
            let since = *run.stream_down_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= STREAM_RETRY_AFTER {
                run.stream_down_since = None;
                run.restarts += 1;
                restart_stream = true;
            }
        } else {
            run.stream_down_since = None;
        }
        if restart_show {
            log::warn!("24/7 mode: the show had stopped; starting it again");
            self.log(2, "24/7 mode: the show had stopped; started it again".to_string());
            self.show_pos = None;
            self.resume_show();
        }
        if restart_stream {
            log::warn!("24/7 mode: Go Live had dropped; starting it again");
            if self.start_golive("24/7 mode: stream restarted") {
                self.log(2, "24/7 mode: Go Live had dropped; started it again".to_string());
            }
        }
    }

    /// The no-alert crawl: on in 24/7 mode (or always, if the setting says so) while there are no
    /// local alerts.
    fn idle_crawl_tick(&mut self) {
        let wanted = (self.channel.is_some() || self.settings.crawl_idle_always) && self.data.local_alerts.is_empty();
        if !wanted {
            crate::crawl_idle::set(None);
            self.idle_crawl.built = None;
            return;
        }
        if self.idle_crawl.built.is_none_or(|t| t.elapsed() >= IDLE_TEXT_EVERY) {
            let b = crate::gfx::bind::Bindings::build(&self.data, &self.settings, None, "");
            self.idle_crawl.forecast = crate::crawl_idle::forecast_line(&b);
            self.idle_crawl.conditions = crate::crawl_idle::conditions_line(&b);
            self.idle_crawl.built = Some(Instant::now());
        }
        let secs = self.channel.as_ref().map_or_else(|| self.idle_crawl.epoch.elapsed().as_secs(), |r| r.started.elapsed().as_secs());
        let text = if crate::crawl_idle::forecast_turn(secs, self.settings.crawl_idle_minutes) { &self.idle_crawl.forecast } else { &self.idle_crawl.conditions };
        let label = if self.settings.crawl_idle_label.trim().is_empty() { self.settings.station_short.trim().to_string() } else { self.settings.crawl_idle_label.trim().to_string() };
        let logo = if self.settings.crawl_idle_use_logo { self.settings.brand.logo_media.clone().filter(|l| !l.trim().is_empty()) } else { None };
        crate::crawl_idle::set(Some(crate::crawl_idle::Idle { text: text.clone(), label, logo }));
    }
}
