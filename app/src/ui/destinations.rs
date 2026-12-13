//! Go Live destinations panel (CWXB-206 / 207): add YouTube, Facebook, Twitch, Kick, X, LinkedIn,
//! Trovo, Rumble or any custom RTMP / RTMPS server; switch each on or off; see each one's state
//! while live. Used in Settings > Integrations now and in the Live tab.
//!
//! Stream keys go to the system credential store (Windows Credential Manager; the settings file
//! where there is none) and are never shown again: the key box only says whether one is saved.

use gpui_kit::{
    component::input::{Input, InputState},
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    app::{AppState, ToastKind},
    config::StreamDestination,
    stream_dest::{self, DestState, PRESETS},
    ui::{badge, button_small, c, chip, col, label, muted, row, AMBER, BORDER, CYAN, GREEN, PANEL_2, RED, TEXT},
};

struct Editor {
    id: String,
    name: Entity<InputState>,
    server: Entity<InputState>,
    key: Entity<InputState>,
}

pub struct DestinationsPanel {
    app: Entity<AppState>,
    editing: Option<Editor>,
    _sub: Subscription,
}

impl DestinationsPanel {
    pub fn new(app: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&app, |_, _, cx| cx.notify());
        Self { app, editing: None, _sub: sub }
    }

    fn open_editor(&mut self, dest: &StreamDestination, window: &mut Window, cx: &mut Context<Self>) {
        let p = stream_dest::preset(&dest.platform);
        let has_key = stream_dest::has_key(dest);
        let (name, server) = (dest.name.clone(), dest.server.clone());
        let server_hint = if p.server.is_empty() { "rtmps://… (copy it from the platform)".to_string() } else { p.server.to_string() };
        self.editing = Some(Editor {
            id: dest.id.clone(),
            name: cx.new(|cx| InputState::new(window, cx).placeholder("Name, e.g. YouTube (main channel)").default_value(name)),
            server: cx.new(|cx| InputState::new(window, cx).placeholder(server_hint).default_value(server)),
            key: cx.new(|cx| InputState::new(window, cx).placeholder(if has_key { "Stream key saved: paste a new one to replace it" } else { "Paste the stream key" })),
        });
        cx.notify();
    }

    fn add(&mut self, platform: &str, window: &mut Window, cx: &mut Context<Self>) {
        let dest = stream_dest::new_destination(platform);
        self.app.update(cx, |s, cx| {
            s.settings.stream_destinations.push(dest.clone());
            let _ = s.settings.save();
            cx.notify();
        });
        self.open_editor(&dest, window, cx);
    }

    fn save_editor(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = self.editing.as_ref() else { return };
        let name = ed.name.read(cx).value().trim().to_string();
        let server = ed.server.read(cx).value().trim().to_string();
        let key = ed.key.read(cx).value().trim().to_string();
        let id = ed.id.clone();
        if !server.is_empty() && !(server.starts_with("rtmp://") || server.starts_with("rtmps://")) {
            self.app.update(cx, |s, cx| {
                s.toast(ToastKind::Error, "The server address must start with rtmp:// or rtmps://");
                cx.notify();
            });
            return;
        }
        self.app.update(cx, |s, cx| {
            let Some(d) = s.settings.stream_destinations.iter_mut().find(|d| d.id == id) else { return };
            if !name.is_empty() {
                d.name = name;
            }
            d.server = server;
            if !key.is_empty() {
                if stream_dest::store_key(d, &key) {
                    d.key.clear();
                } else {
                    // No credential store on this system: keep it in the settings file.
                    d.key = key;
                }
            }
            let _ = s.settings.save();
            s.toast(ToastKind::Success, "Destination saved");
            cx.notify();
        });
        self.editing = None;
        cx.notify();
    }

    fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_string();
        self.app.update(cx, |s, cx| {
            if let Some(d) = s.settings.stream_destinations.iter().find(|d| d.id == id) {
                stream_dest::forget_key(d);
            }
            s.settings.stream_destinations.retain(|d| d.id != id);
            let _ = s.settings.save();
            cx.notify();
        });
        if self.editing.as_ref().is_some_and(|e| e.id == id) {
            self.editing = None;
        }
        cx.notify();
    }

    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_string();
        self.app.update(cx, |s, cx| {
            if let Some(d) = s.settings.stream_destinations.iter_mut().find(|d| d.id == id) {
                d.enabled = !d.enabled;
            }
            let _ = s.settings.save();
            cx.notify();
        });
    }
}

impl Render for DestinationsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.app.read(cx);
        let dests = state.settings.stream_destinations.clone();
        let (out_w, out_h) = state.settings.output_dims();
        let fps = crate::program::output_fps_whole(state.settings.output_fps);
        let kbps = crate::video_encode::video_bps(out_w, out_h, fps) / 1000;
        let live: Vec<stream_dest::DestStatus> = state.golive.as_ref().map(|g| g.destinations()).unwrap_or_default();
        let streaming = state.golive.is_some();
        let editing_id = self.editing.as_ref().map(|e| e.id.clone());

        let mut list = col().gap(px(6.));
        if dests.is_empty() {
            list = list.child(muted("No destinations yet. Add one below: the stream is encoded once and sent to every destination that's switched on."));
        }
        for (i, d) in dests.iter().enumerate() {
            let p = stream_dest::preset(&d.platform);
            let status = live.iter().find(|s| s.id == d.id);
            let (text, color) = match status.map(|s| s.state) {
                Some(DestState::Live) => ("LIVE".to_string(), RED),
                Some(DestState::Connecting) => ("Connecting".to_string(), AMBER),
                Some(DestState::Reconnecting) => ("Reconnecting".to_string(), AMBER),
                Some(DestState::Failed) => ("Failed".to_string(), RED),
                Some(DestState::Stopped) | None if streaming && d.enabled => ("Not sent".to_string(), AMBER),
                _ if !d.enabled => ("Off".to_string(), 0x7A8599),
                _ if d.server.trim().is_empty() || !stream_dest::has_key(d) => ("Needs setup".to_string(), AMBER),
                _ => ("Ready".to_string(), GREEN),
            };
            let warning = stream_dest::limits_warning(d, out_h, kbps);
            let (id_toggle, id_edit, id_remove) = (d.id.clone(), d.clone(), d.id.clone());
            let mut card = col()
                .gap(px(6.))
                .p(px(10.))
                .rounded(px(6.))
                .bg(c(PANEL_2))
                .border_1()
                .border_color(c(BORDER))
                .child(
                    row()
                        .gap(px(8.))
                        .items_center()
                        .child(chip(("dest-on", i), if d.enabled { "On" } else { "Off" }, d.enabled).on_click(cx.listener(move |this, _, _, cx| this.toggle(&id_toggle, cx))))
                        .child(div().flex_1().min_w_0().child(label(d.name.clone())).child(muted(p.name)))
                        .child(badge(text, color))
                        .when(!streaming, |r| {
                            r.child(button_small(("dest-edit", i), "Edit").on_click(cx.listener(move |this, _, window, cx| this.open_editor(&id_edit, window, cx))))
                                .child(button_small(("dest-del", i), "Remove").on_click(cx.listener(move |this, _, _, cx| this.remove(&id_remove, cx))))
                        }),
                );
            if let Some(s) = status {
                if let Some(e) = &s.error {
                    card = card.child(muted(e.clone()));
                }
                if s.state == DestState::Live {
                    let mins = s.live_since.map(|t| t.elapsed().as_secs() / 60).unwrap_or(0);
                    let mut line = format!("Live {mins} min · {:.1} MB sent", s.sent_bytes as f64 / 1e6);
                    if s.dropped > 0 {
                        line.push_str(&format!(" · {} packets skipped (slow upload to this platform)", s.dropped));
                    }
                    card = card.child(muted(line));
                }
            }
            if let Some(w) = warning.filter(|_| d.enabled) {
                card = card.child(div().text_size(px(12.)).text_color(c(AMBER)).child(w));
            }
            if editing_id.as_deref() == Some(d.id.as_str()) {
                if let Some(ed) = self.editing.as_ref() {
                    card = card
                        .child(muted(p.hint))
                        .child(Input::new(&ed.name))
                        .child(Input::new(&ed.server))
                        .child(Input::new(&ed.key))
                        .child(
                            row()
                                .gap(px(6.))
                                .child(button_small("dest-save", "Save").on_click(cx.listener(|this, _, _, cx| this.save_editor(cx))))
                                .child(button_small("dest-cancel", "Cancel").on_click(cx.listener(|this, _, _, cx| {
                                    this.editing = None;
                                    cx.notify();
                                }))),
                        );
                }
            }
            list = list.child(card);
        }

        col()
            .gap(px(8.))
            .child(muted(format!(
                "Program is encoded once ({out_w}x{out_h}, {:.1} Mbps) and the same stream goes to every destination that's on, so each extra one costs upload speed, not processor or graphics card. Stream keys are kept in the system's credential store (Windows Credential Manager) and never shown again; where there is none they stay in the settings file.",
                kbps as f32 / 1000.0
            )))
            .child(list)
            .when(!streaming, |d| {
                d.child(muted("Add a destination:")).child(row().flex_wrap().gap(px(5.)).children(PRESETS.iter().enumerate().map(|(i, p)| {
                    let id = p.id;
                    chip(("dest-add", i), p.name, false).on_click(cx.listener(move |this, _, window, cx| this.add(id, window, cx)))
                })))
            })
            .when(streaming, |d| d.child(div().text_size(px(12.)).text_color(c(CYAN)).child("Stop the stream to add, edit or remove destinations; switching one on or off applies to the next stream.")))
            .text_color(c(TEXT))
    }
}
