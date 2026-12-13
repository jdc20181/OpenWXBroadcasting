//! Live (header tab): everything about going live in one place, instead of tucked into Settings.
//! Go Live / Record with their state, the destinations (multi-stream), output size and encoder,
//! stream music, the presenter webcam, 24/7 mode, OBS, the app's LIVE card and the on-air
//! process. Changes here are saved at once. The title-bar GO LIVE button stays as the quick start.

use gpui_kit::{prelude::FluentBuilder as _, *};

use crate::{
    app::AppState,
    ui::{badge, button_primary, button_small, c, chip, col, heading, muted, row, toggle, AMBER, BG, BORDER, GREEN, MUTED, PANEL, RED, TEXT},
};

pub struct LiveView {
    app: Entity<AppState>,
    destinations: Entity<crate::ui::destinations::DestinationsPanel>,
    cameras: Vec<crate::camera::CameraInfo>,
    _subs: Vec<Subscription>,
}

fn card(title: &str) -> Div {
    col().gap(px(8.)).p(px(14.)).rounded(px(8.)).bg(c(PANEL)).border_1().border_color(c(BORDER)).child(heading(title.to_string()))
}

impl LiveView {
    pub fn new(app: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let destinations = {
            let app = app.clone();
            cx.new(|cx| crate::ui::destinations::DestinationsPanel::new(app, cx))
        };
        let subs = vec![cx.observe(&app, |_, _, cx| cx.notify())];
        Self { app, destinations, cameras: Vec::new(), _subs: subs }
    }

    /// Changes a setting and saves it straight away.
    fn set(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut crate::config::Settings)) {
        self.app.update(cx, |s, cx| {
            f(&mut s.settings);
            crate::stream_music::apply_settings(&s.settings);
            if let Err(e) = s.settings.save() {
                log::warn!("save settings: {e}");
            }
            cx.notify();
        });
    }

    fn header(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.app.read(cx);
        let live = s.golive.as_ref().map(|g| (g.started.elapsed().as_secs(), g.status(), g.encoder.clone(), g.info, g.is_remote()));
        let recording = s.recording.as_ref().map(|r| r.started.elapsed().as_secs());
        let channel = s.channel.as_ref().map(|r| r.restarts);
        let dests_on = s.settings.stream_destinations.iter().filter(|d| d.enabled).count();
        let mut status = col().gap(px(2.)).flex_1().min_w_0();
        match &live {
            Some((secs, st, enc, info, remote)) => {
                status = status
                    .child(row().gap(px(8.)).items_center().child(badge(if st.live { "LIVE" } else { "CONNECTING" }, if st.live { RED } else { AMBER })).child(div().text_size(px(20.)).text_color(c(TEXT)).child(format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60))))
                    .child(muted(format!("{}x{} · {} fps · {:.1} Mbps · {} · {}", info.width, info.height, info.fps, info.video_kbps as f32 / 1000.0, enc, if *remote { "on-air process" } else { "in the studio" })));
                if let Some(e) = &st.error {
                    status = status.child(div().text_size(px(12.)).text_color(c(AMBER)).child(e.clone()));
                }
            }
            None => {
                status = status.child(div().text_size(px(20.)).text_color(c(TEXT)).child("Off air")).child(muted(if dests_on == 0 { "Add a destination below, then Go Live.".to_string() } else { format!("{dests_on} destination(s) on: GO LIVE sends Program to all of them at once.") }));
            }
        }
        row()
            .gap(px(10.))
            .items_center()
            .p(px(14.))
            .rounded(px(8.))
            .bg(c(PANEL))
            .border_1()
            .border_color(c(if live.as_ref().is_some_and(|l| l.1.live) { RED } else { BORDER }))
            .child(status)
            .child(
                if live.is_some() { button_small("live-go", "End stream") } else { button_primary("live-go", "GO LIVE") }.on_click(cx.listener(|this, _, _, cx| {
                    this.app.update(cx, |s, cx| {
                        s.toggle_golive();
                        cx.notify();
                    });
                })),
            )
            .child(
                button_small("live-rec", match recording {
                    Some(secs) => format!("Stop recording {}:{:02}", secs / 60, secs % 60),
                    None => "Record".to_string(),
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.app.update(cx, |s, cx| {
                        s.toggle_recording();
                        cx.notify();
                    });
                })),
            )
            .child(
                chip("live-247", match channel {
                    Some(0) => "24/7 on".to_string(),
                    Some(n) => format!("24/7 on · {n} restarts"),
                    None => "24/7 mode".to_string(),
                }, channel.is_some())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.app.update(cx, |s, cx| {
                        s.toggle_channel();
                        cx.notify();
                    });
                })),
            )
    }

    fn output_card(&mut self, cx: &mut Context<Self>) -> Div {
        let d = self.app.read(cx).settings.clone();
        let (w, h) = d.output_dims();
        let (linked, restarts, err) = crate::isolation::client::health();
        card("Output")
            .child(muted("Size (Program window, stream and recordings)"))
            .child(row().flex_wrap().gap(px(5.)).children([("720p", "720p"), ("1080p", "1080p"), ("1440p", "1440p"), ("2160p", "4K"), ("custom", "Custom")].into_iter().enumerate().map(|(i, (key, text))| {
                chip(("live-size", i), text, d.output_size == key).on_click(cx.listener(move |this, _, _, cx| this.set(cx, |s| s.output_size = key.to_string())))
            }).collect::<Vec<_>>()))
            .child(muted(format!("Now {w}x{h}. Custom sizes are in Settings > On-air & output.")))
            .child(muted("Video encoder"))
            .child(row().flex_wrap().gap(px(5.)).children([("auto", "Auto"), ("hardware", "Graphics card"), ("software", "CPU")].into_iter().enumerate().map(|(i, (key, text))| {
                chip(("live-enc", i), text, d.video_encoder == key).on_click(cx.listener(move |this, _, _, cx| this.set(cx, |s| s.video_encoder = key.to_string())))
            }).collect::<Vec<_>>()))
            .child(toggle("live-iso", "Separate on-air process (the stream survives a studio freeze or restart)", d.process_isolation).on_click(cx.listener(|this, _, _, cx| this.set(cx, |s| s.process_isolation = !s.process_isolation))))
            .child(muted(match (linked, restarts, err) {
                (true, 0, _) => "On-air process: connected.".to_string(),
                (true, n, _) => format!("On-air process: connected ({n} restarts this session)."),
                (false, _, Some(e)) => format!("On-air process: not running ({e})."),
                (false, _, None) => "On-air process: starts with the first stream or recording.".to_string(),
            }))
    }

    fn music_card(&mut self, cx: &mut Context<Self>) -> Div {
        let m = crate::stream_music::control();
        let now = if !m.on { "Off: the stream carries silence".to_string() } else if m.now_playing.is_empty() { format!("Music from {}", m.folder.display()) } else { format!("Now playing: {}", m.now_playing) };
        card("Stream music")
            .child(toggle("live-music", "Music on the stream (never the speakers)", m.on).on_click(cx.listener(|this, _, _, cx| this.set(cx, |s| s.golive_music = !s.golive_music))))
            .child(row().gap(px(6.))
                .child(button_small("live-music-play", if m.playing { "Pause" } else { "Play" }).on_click(cx.listener(|_, _, _, cx| {
                    crate::stream_music::update(|c| c.playing = !c.playing);
                    cx.notify();
                })))
                .child(button_small("live-music-next", "Next track").on_click(cx.listener(|_, _, _, cx| {
                    crate::stream_music::update(|c| c.skip += 1);
                    cx.notify();
                })))
                .child(toggle("live-music-shuffle", "Shuffle", m.shuffle).on_click(cx.listener(|this, _, _, cx| this.set(cx, |s| s.golive_music_shuffle = !s.golive_music_shuffle)))))
            .child(row().flex_wrap().gap(px(5.)).child(muted("Volume")).children([0.25f32, 0.5, 0.75, 1.0].into_iter().enumerate().map(|(i, v)| {
                chip(("live-music-vol", i), format!("{:.0}%", v * 100.0), (m.volume - v).abs() < 0.01).on_click(cx.listener(move |this, _, _, cx| {
                    crate::stream_music::update(|c| c.volume = v);
                    this.set(cx, |s| s.golive_music_volume = v);
                }))
            }).collect::<Vec<_>>()))
            .child(muted(now))
    }

    fn webcam_card(&mut self, cx: &mut Context<Self>) -> Div {
        let d = self.app.read(cx).settings.clone();
        let cams = self.cameras.clone();
        card("Presenter webcam")
            .child(toggle("live-cam", "Show the webcam on Program (off by default)", d.webcam_on).on_click(cx.listener(|this, _, _, cx| {
                if this.cameras.is_empty() {
                    this.cameras = crate::camera::list();
                }
                this.set(cx, |s| s.webcam_on = !s.webcam_on);
            })))
            .when(d.webcam_on, |g| {
                g.child(row().flex_wrap().gap(px(5.)).children(cams.into_iter().enumerate().map(|(i, cam)| {
                    let on = d.webcam_device == cam.id || (d.webcam_device.is_empty() && i == 0);
                    let id = cam.id.clone();
                    chip(("live-cam-dev", i), cam.name.clone(), on).on_click(cx.listener(move |this, _, _, cx| {
                        let id = id.clone();
                        this.set(cx, move |s| s.webcam_device = id);
                    }))
                }).collect::<Vec<_>>()).child(button_small("live-cam-find", "Find cameras").on_click(cx.listener(|this, _, _, cx| {
                    this.cameras = crate::camera::list();
                    cx.notify();
                }))))
                .child(row().flex_wrap().gap(px(5.)).children([("top-left", "Top left"), ("top-right", "Top right"), ("bottom-left", "Bottom left"), ("bottom-right", "Bottom right")].into_iter().enumerate().map(|(i, (key, text))| {
                    chip(("live-cam-corner", i), text, d.webcam_corner == key).on_click(cx.listener(move |this, _, _, cx| this.set(cx, |s| s.webcam_corner = key.to_string())))
                }).collect::<Vec<_>>()))
                .child(row().flex_wrap().gap(px(5.)).children([("rounded", "Rounded"), ("square", "Square"), ("circle", "Circle")].into_iter().enumerate().map(|(i, (key, text))| {
                    chip(("live-cam-shape", i), text, d.webcam_shape == key).on_click(cx.listener(move |this, _, _, cx| this.set(cx, |s| s.webcam_shape = key.to_string())))
                }).collect::<Vec<_>>()))
                .when_some(crate::camera::error(), |g, e| g.child(muted(format!("Camera problem: {e}"))))
            })
    }

    fn links_card(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.app.read(cx);
        let obs = s.ops2.obs.clone();
        let obs_on = s.settings.obs_enabled;
        let triggers = [
            (!s.settings.golive_schedule_at.trim().is_empty()).then(|| format!("Scheduled start: {}", s.settings.golive_schedule_at.trim())),
            s.settings.golive_auto_severe.then(|| "Goes live with the radar when severe weather starts".to_string()),
            s.settings.alert_cutin.then(|| format!("Warnings cut in for {} s while live", s.settings.alert_cutin_seconds)),
        ];
        let mut c2 = card("OBS and triggers")
            .child(row().gap(px(8.)).items_center().child(badge(if !obs_on { "OBS OFF" } else if obs.as_ref().is_some_and(|h| h.streaming) { "OBS LIVE" } else { "OBS READY" }, if obs.as_ref().is_some_and(|h| h.streaming) { RED } else { MUTED }))
                .child(muted(match obs.as_ref() {
                    Some(h) if !h.stream_target.is_empty() => format!("OBS streams to {}", h.stream_target),
                    _ if obs_on => "OBS connected; no stream target read yet".to_string(),
                    _ => "OBS control is off (Settings > Integrations)".to_string(),
                })));
        for t in triggers.into_iter().flatten() {
            c2 = c2.child(muted(t));
        }
        c2.child(button_small("live-settings", "Go Live triggers and schedule…").on_click(cx.listener(|this, _, _, cx| {
            this.app.update(cx, |s, cx| {
                s.modal = crate::app::Modal::Settings;
                cx.notify();
            });
        })))
    }
}

impl Render for LiveView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.header(cx);
        let output = self.output_card(cx);
        let music = self.music_card(cx);
        let webcam = self.webcam_card(cx);
        let links = self.links_card(cx);
        div().id("live-tab").size_full().bg(c(BG)).overflow_y_scroll().child(
            col()
                .gap(px(12.))
                .p(px(16.))
                .child(header)
                .child(
                    row()
                        .gap(px(12.))
                        .items_start()
                        .child(col().flex_1().min_w_0().gap(px(12.)).child(card("Destinations").child(self.destinations.clone())))
                        .child(col().w(px(420.)).flex_none().gap(px(12.)).child(output).child(music).child(webcam).child(links)),
                ),
        )
    }
}
