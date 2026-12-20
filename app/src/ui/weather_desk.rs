//! Weather Desk: the page the app opens on (CWXB-262). It replaces the start pop-up and the old
//! Data Discovery tab's tool links: resume the last session, quick starts, the weather right now
//! and every desk tool in one place. Severe and Winter are its inner tabs (shell.rs).
//!
//! It shows no live map, so nothing has to draw map frames while it is open.

use gpui_kit::{prelude::FluentBuilder as _, *};

use crate::{
    app::{AppState, Modal, OpenRequest, Workspace},
    ui::{c, ca, col, icons::ri, muted, row, AMBER, BG, BORDER, CYAN, DISPLAY_FONT, GREEN, MUTED, PANEL, PANEL_2, RED, TEXT},
};

pub struct WeatherDesk {
    app: Entity<AppState>,
    _subscription: Subscription,
}

/// One tool on the page: (window, icon, name, what it is for).
type Tool = (Modal, &'static str, &'static str, &'static str);

const FORECAST: [Tool; 4] = [
    (Modal::ForecastEditor, "pencil-line", "Forecast editor", "Your highs, lows and 7-day"),
    (Modal::Desk, "file-add-line", "Forecaster notebook", "Notes, decisions and projects"),
    (Modal::Lab, "lightbulb-line", "Science lab", "Check forecasts, dig into data"),
    (Modal::History, "history-line", "Event history", "Past storms and case studies"),
];
const COMMUNITY: [Tool; 3] = [
    (Modal::Viewers, "image-line", "Viewer submissions", "Photos, reports, questions and polls"),
    (Modal::Community, "home-4-line", "Closings and centers", "Schools, warming and cooling centers"),
    (Modal::Eoc, "alarm-warning-line", "Emergency operations", "Shelters, closures and incidents"),
];
const OUTPUT: [Tool; 3] = [
    (Modal::Publishing, "send-plane-line", "Publishing", "Website, social posts and public feeds"),
    (Modal::Workflows, "repeat-line", "Workflow automation", "Rules that run by themselves"),
    (Modal::Readiness, "list-check", "Ready for air?", "A quick check before you go on"),
];

impl WeatherDesk {
    pub fn new(app: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&app, |_, _, cx| cx.notify());
        Self { app, _subscription: subscription }
    }

    fn open(&self, request: OpenRequest, cx: &mut Context<Self>) {
        self.app.update(cx, |s, cx| {
            s.open_request = Some(request);
            cx.notify();
        });
    }

    fn go(&self, workspace: Workspace, cx: &mut Context<Self>) {
        self.app.update(cx, |s, cx| {
            s.workspace = workspace;
            cx.notify();
        });
    }

    /// The last session, offered at the top until it is taken. After a crash it resumes by itself
    /// after a minute, so an unattended station comes back on its own.
    fn resume_band(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.app.read(cx);
        // Coming back here later still offers it, but never while something is on its way to air:
        // resuming swaps the live map.
        if state.ext.start_open.is_none() && (state.golive.is_some() || state.recording.is_some() || state.show_running) {
            return None;
        }
        let (map, show, when) = state.resume_summary()?;
        let crashed = state.ext.resume_after_crash;
        let left = state.ext.start_open.filter(|_| crashed).map(|t| 60u64.saturating_sub(t.elapsed().as_secs()));
        let tone = if crashed { AMBER } else { GREEN };
        let note = match show {
            Some(show) => format!("{map} · show \u{201C}{show}\u{201D} · saved {when}"),
            None => format!("{map} · saved {when}"),
        };
        Some(
            row()
                .id("desk-resume")
                .w_full()
                .gap(px(14.))
                .px(px(16.))
                .py(px(12.))
                .rounded(px(10.))
                .cursor_pointer()
                .border_1()
                .border_color(ca(tone, 0.6))
                .bg(ca(tone, 0.12))
                .hover(move |s| s.bg(ca(tone, 0.2)))
                .child(ri("history-line", 24., tone))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child("Resume where you left off"))
                        .child(div().text_size(px(12.)).text_color(c(MUTED)).truncate().child(note))
                        .when_some(left, |d, left| d.child(div().text_size(px(12.)).text_color(c(AMBER)).child(format!("The app closed unexpectedly last time. Resuming in {left} s unless you pick something else.")))),
                )
                .child(ri("arrow-right-line", 18., tone))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.app.update(cx, |s, cx| {
                        s.resume_session();
                        cx.notify();
                    });
                }))
                .into_any_element(),
        )
    }

    /// Conditions at home, local alerts and the data feeds, in one line of small panels.
    fn now_strip(&self, cx: &mut Context<Self>) -> Div {
        let state = self.app.read(cx);
        let alerts = state.data.local_alerts.len();
        let on_map = state.data.map_alerts.len();
        let home = state.settings.home_label.clone();
        let (temp, sky) = match state.data.overview.as_ref() {
            Some(o) => (
                o.current.temperature_f.map(|t| format!("{t:.0}°")).unwrap_or_else(|| "--".into()),
                o.current.text_description.clone().unwrap_or_else(|| "Conditions".into()),
            ),
            None => ("--".to_string(), "Loading conditions".to_string()),
        };
        let health = &state.health;
        let feeds = [&health.radar, &health.overview, &health.alerts, &health.cells, &health.spc];
        let down = feeds.iter().filter(|f| f.at.is_some() && !f.ok).count();
        let waiting = feeds.iter().filter(|f| f.at.is_none()).count();
        let (feed_text, feed_tone) = if down > 0 {
            (format!("{down} feed{} not answering", if down == 1 { "" } else { "s" }), RED)
        } else if waiting > 0 {
            ("Loading".to_string(), MUTED)
        } else {
            ("All feeds working".to_string(), GREEN)
        };
        let cell = |icon: &'static str, tone: u32, big: String, small: String| {
            row()
                .flex_1()
                .min_w(px(200.))
                .gap(px(12.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(10.))
                .bg(c(PANEL))
                .border_1()
                .border_color(c(BORDER))
                .child(ri(icon, 22., tone))
                .child(
                    col()
                        .min_w_0()
                        .child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).truncate().child(big))
                        .child(div().text_size(px(12.)).text_color(c(MUTED)).truncate().child(small)),
                )
        };
        row()
            .w_full()
            .flex_wrap()
            .gap(px(10.))
            .child(cell("temp-hot-line", CYAN, temp, if home.is_empty() { sky } else { format!("{sky} · {home}") }))
            .child(cell(
                "error-warning-line",
                if alerts > 0 { RED } else { GREEN },
                if alerts == 0 { "No local alerts".into() } else { format!("{alerts} local alert{}", if alerts == 1 { "" } else { "s" }) },
                format!("{on_map} on the map"),
            ))
            .child(cell("base-station-line", feed_tone, feed_text, "Weather data".into()))
    }

    /// Big buttons for the places most sessions start.
    fn quick_starts(&self, cx: &mut Context<Self>) -> Div {
        let card = |id: &'static str, icon: &'static str, title: &'static str, note: &'static str, tone: u32| {
            col()
                .id(id)
                .flex_1()
                .min_w(px(190.))
                .gap(px(6.))
                .px(px(16.))
                .py(px(14.))
                .rounded(px(10.))
                .cursor_pointer()
                .bg(ca(tone, 0.10))
                .border_1()
                .border_color(ca(tone, 0.35))
                .hover(move |s| s.bg(ca(tone, 0.20)).border_color(ca(tone, 0.8)))
                .child(ri(icon, 26., tone))
                .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(title))
                .child(div().text_size(px(12.)).text_color(c(MUTED)).child(note))
        };
        row()
            .w_full()
            .items_start()
            .flex_wrap()
            .gap(px(10.))
            .child(card("desk-radar", "radar-line", "Live radar", "Open the live map", GREEN).on_click(cx.listener(|this, _, _, cx| this.go(Workspace::Map, cx))))
            .child(card("desk-layers", "stack-line", "Map layers", "Pick a map by picture", CYAN).on_click(cx.listener(|this, _, _, cx| this.open(OpenRequest::MapLayers, cx))))
            .child(card("desk-graphics", "palette-line", "Graphics", "Make or edit graphics", AMBER).on_click(cx.listener(|this, _, _, cx| this.go(Workspace::Graphics, cx))))
            .child(card("desk-show", "slideshow-line", "Show", "Build or run a show", 0xB07CE8).on_click(cx.listener(|this, _, _, cx| this.go(Workspace::Show, cx))))
    }

    /// What a tool's card says right now, when it has something waiting.
    fn live_note(&self, tool: Modal, cx: &App) -> Option<String> {
        let state = self.app.read(cx);
        match tool {
            Modal::Viewers => {
                let n = state.data.viewer.iter().filter(|s| s.status == "pending").count();
                (n > 0).then(|| format!("{n} waiting"))
            }
            Modal::Publishing => {
                let n = crate::publish::pending();
                (n > 0).then(|| format!("{n} queued"))
            }
            Modal::Eoc => {
                let name = state.data.eoc.incident.name.trim().to_string();
                (!name.is_empty()).then_some(name)
            }
            _ => None,
        }
    }

    fn tools(&self, title: &'static str, tone: u32, list: &'static [Tool], cx: &mut Context<Self>) -> Div {
        let cards = list
            .iter()
            .enumerate()
            .map(|(i, (modal, icon, name, about))| {
                let modal = *modal;
                let note = self.live_note(modal, cx);
                row()
                    .id((title, i))
                    .flex_1()
                    .min_w(px(230.))
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(12.))
                    .rounded(px(10.))
                    .cursor_pointer()
                    .bg(c(PANEL_2))
                    .border_1()
                    .border_color(c(BORDER))
                    .hover(move |s| s.border_color(ca(tone, 0.8)).bg(ca(tone, 0.10)))
                    .child(div().flex_shrink_0().p(px(8.)).rounded(px(8.)).bg(ca(tone, 0.16)).child(ri(icon, 18., tone)))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(1.))
                            .child(div().text_size(px(14.)).text_color(c(TEXT)).truncate().child(*name))
                            .child(div().text_size(px(12.)).text_color(c(MUTED)).truncate().child(*about)),
                    )
                    .when_some(note, |d, note| d.child(div().flex_shrink_0().max_w(px(110.)).px(px(8.)).py(px(2.)).rounded(px(8.)).text_size(px(11.)).truncate().bg(ca(AMBER, 0.18)).text_color(c(AMBER)).child(note)))
                    .on_click(cx.listener(move |this, _, _, cx| this.open(OpenRequest::Modal(modal), cx)))
            })
            .collect::<Vec<_>>();
        col()
            .w_full()
            .gap(px(8.))
            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(c(tone)).child(title))
            .child(row().w_full().items_start().flex_wrap().gap(px(10.)).children(cards))
    }
}

impl Render for WeatherDesk {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.app.read(cx);
        let station = state.settings.station_name.trim().to_string();
        let opening = state.ext.start_open.is_some();
        let opens_here = state.settings.start_screen;
        let title = match (station.is_empty(), opening) {
            (true, true) => "Welcome back".to_string(),
            (true, false) => "Weather Desk".to_string(),
            (false, true) => format!("Welcome back, {station}"),
            (false, false) => station,
        };
        let date = chrono::Local::now().format("%A, %B %-d").to_string();
        let resume = self.resume_band(cx);
        let now = self.now_strip(cx);
        let starts = self.quick_starts(cx);
        let forecast = self.tools("Forecast", CYAN, &FORECAST, cx);
        let community = self.tools("Community", GREEN, &COMMUNITY, cx);
        let output = self.tools("Output", AMBER, &OUTPUT, cx);
        div()
            .id("weather-desk")
            .size_full()
            .overflow_y_scroll()
            .bg(c(BG))
            .child(
                col()
                    .w_full()
                    .max_w(px(1240.))
                    .mx_auto()
                    .px(px(28.))
                    .py(px(24.))
                    .gap(px(20.))
                    .child(
                        col()
                            .gap(px(2.))
                            .child(div().font_family(DISPLAY_FONT).text_size(px(28.)).text_color(c(TEXT)).child(title))
                            .child(muted(date)),
                    )
                    .children(resume)
                    .child(starts)
                    .child(now)
                    .child(forecast)
                    .child(community)
                    .child(output)
                    .child(
                        row()
                            .id("desk-at-launch")
                            .gap(px(8.))
                            .cursor_pointer()
                            .text_size(px(12.))
                            .text_color(c(MUTED))
                            .hover(|s| s.text_color(c(TEXT)))
                            .child(ri("settings-3-line", 14., MUTED))
                            .child(if opens_here {
                                "The app opens on this page. Click to go straight back to your last session instead."
                            } else {
                                "The app opens on your last session. Click to open on this page instead."
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.app.update(cx, |s, cx| {
                                    s.settings.start_screen = !s.settings.start_screen;
                                    let _ = s.settings.save();
                                    cx.notify();
                                });
                            })),
                    ),
            )
    }
}
