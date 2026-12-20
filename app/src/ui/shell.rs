//! Main window: title bar, workspaces, status bar, dialogs and notifications.

use gpui_kit::{component::TitleBar, prelude::FluentBuilder as _, *};

use crate::{
    app::{AppState, FrameStore, Modal, ToastKind, Workspace},
    config::APP_VERSION,
    updater::UpdateState,
    ui::{
        about::AboutView, badge, button_icon, button_small, Btn, c, ca, col,
        graphics_studio::GraphicsStudio, map_studio::MapStudio, media::MediaView,
        output::OutputView, row, settings::SettingsView, show_builder::ShowBuilder, AMBER, BG,
        BORDER, CYAN, DISPLAY_FONT, GREEN, MUTED, PANEL, RED, TEXT, UI_FONT,
    },
};

/// The main window's close button (CWXB-246). Returns whether the window may close now.
fn close_requested(app: &WeakEntity<AppState>, handle: AnyWindowHandle, cx: &mut App) -> bool {
    let Some(app) = app.upgrade() else { return true };
    if app.read(cx).quit_when_videos_done {
        // Already finishing silently; closes by itself when the video is done.
        return false;
    }
    let Some(what) = app.read(cx).videos_in_progress() else {
        app.update(cx, |s, _| s.shutdown_everything());
        return true;
    };
    let name = crate::config::APP_NAME;
    let ask = cx.background_executor().spawn(async move {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title(format!("Close {name}?"))
            .set_description(format!("{} is still working: {what}.\n\nFinish it, then close: the window goes away, everything stays silent, and the app closes by itself when it's done.\nCancel it and close: it stops now. A recording keeps what was made so far.", capitalise(&what)))
            .set_buttons(rfd::MessageButtons::YesNoCancelCustom("Finish it, then close".into(), "Cancel it and close".into(), "Keep working".into()))
            .show()
    });
    let weak = app.downgrade();
    cx.spawn(async move |cx| {
        let answer = ask.await;
        let choice = match &answer {
            rfd::MessageDialogResult::Custom(label) if label.starts_with("Finish") => 1,
            rfd::MessageDialogResult::Custom(label) if label.starts_with("Cancel it") => 2,
            rfd::MessageDialogResult::Yes => 1,
            rfd::MessageDialogResult::No => 2,
            _ => 0,
        };
        match choice {
            1 => {
                let _ = weak.update(cx, |s, _| {
                    log::info!("closing after the video finishes (silent)");
                    s.quit_when_videos_done = true;
                    crate::audio::silence_all();
                });
                let _ = handle.update(cx, |_, window, _| window.minimize_window());
            }
            2 => {
                let _ = weak.update(cx, |s, _| {
                    log::info!("closing: video cancelled");
                    s.cancel_videos();
                    s.shutdown_everything();
                });
                crate::ops::mark_clean_exit();
                crate::isolation::guard::clean_close();
                let _ = cx.update(|cx| cx.quit());
            }
            _ => {}
        }
    })
    .detach();
    false
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
}

/// The waiting update, if any, for the top-row icon and the status bar: (short text, tooltip, colour).
/// Green while an update waits or is downloaded, cyan while it downloads; a version the user
/// skipped shows nothing.
fn update_notice(state: &AppState) -> Option<(String, String, u32)> {
    match &state.update {
        UpdateState::Available(m) if state.settings.skipped_version.as_deref() != Some(m.label().as_str()) => Some((
            format!("Update available: v{}", m.version),
            format!("Version {} is available. Click for what's new.", m.label()),
            GREEN,
        )),
        UpdateState::Downloading { .. } => Some((state.update.summary(), state.update.summary(), CYAN)),
        UpdateState::Ready { version, .. } => Some((
            format!("v{version} ready to install"),
            format!("Version {version} is downloaded. Click to install it."),
            GREEN,
        )),
        _ => None,
    }
}

/// gpui-component's title bar: left padding before our content, and the min/max/close buttons.
const TITLE_BAR_PADDING: f32 = 12.0;
const WINDOW_CONTROLS_W: f32 = 3.0 * 34.0 + 2.0;

pub struct MainView {
    app: Entity<AppState>,
    frames: Entity<FrameStore>,
    map: Entity<MapStudio>,
    severe: Entity<crate::ui::severe_center::SevereCenter>,
    winter: Entity<crate::ui::winter_studio::WinterStudio>,
    /// The page the app opens on (CWXB-262). It shares one header tab with Severe Center and
    /// Winter Studio, which are its inner tabs (CWXB-229).
    weather_desk: Entity<crate::ui::weather_desk::WeatherDesk>,
    /// The inner tab the Weather Desk header tab opens (the last used).
    weather_last: Workspace,
    graphics: Entity<GraphicsStudio>,
    show: Entity<ShowBuilder>,
    live: Entity<crate::ui::live_tab::LiveView>,
    media: Entity<MediaView>,
    settings: Entity<SettingsView>,
    community: Entity<crate::ui::community_board::CommunityBoard>,
    forecast_editor: Entity<crate::ui::forecast_editor::ForecastEditor>,
    desk: Entity<crate::ui::desk::DeskView>,
    history: Entity<crate::ui::history::HistoryView>,
    viewers: Entity<crate::ui::viewers::ViewersView>,
    publishing: Entity<crate::ui::publishing::PublishingView>,
    eoc: Entity<crate::ui::eoc::EocView>,
    workflows: Entity<crate::ui::workflows::WorkflowsView>,
    lab: Entity<crate::ui::lab::LabView>,
    themes: Entity<crate::ui::themes::ThemesView>,
    about: Entity<AboutView>,
    bug_report: Entity<crate::ui::bug_report::BugReportView>,
    setup_wizard: Entity<crate::ui::setup_wizard::SetupWizardView>,
    dev_logs: Entity<crate::ui::dev_logs::DevLogs>,
    dev_open: bool,
    help: Entity<crate::ui::help::HelpPanel>,
    help_open: bool,
    last_modal: Modal,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl MainView {
    pub fn new(app: Entity<AppState>, frames: Entity<FrameStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let map = crate::perf::timed("map view", || cx.new(|cx| MapStudio::new(app.clone(), frames.clone(), window, cx)));
        let severe = crate::perf::timed("severe view", || cx.new(|cx| crate::ui::severe_center::SevereCenter::new(app.clone(), frames.clone(), cx)));
        let winter = crate::perf::timed("winter view", || cx.new(|cx| crate::ui::winter_studio::WinterStudio::new(app.clone(), window, cx)));
        let graphics = crate::perf::timed("graphics view", || cx.new(|cx| GraphicsStudio::new(app.clone(), window, cx)));
        let show = crate::perf::timed("show view", || cx.new(|cx| ShowBuilder::new(app.clone(), frames.clone(), window, cx)));
        let live = cx.new(|cx| crate::ui::live_tab::LiveView::new(app.clone(), cx));
        let weather_desk = cx.new(|cx| crate::ui::weather_desk::WeatherDesk::new(app.clone(), cx));
        let media = crate::perf::timed("media view", || cx.new(|cx| MediaView::new(app.clone(), window, cx)));
        let settings = crate::perf::timed("settings view", || cx.new(|cx| SettingsView::new(app.clone(), window, cx)));
        let community = crate::perf::timed("community view", || cx.new(|cx| crate::ui::community_board::CommunityBoard::new(app.clone(), window, cx)));
        let forecast_editor = crate::perf::timed("forecast_editor view", || cx.new(|cx| crate::ui::forecast_editor::ForecastEditor::new(app.clone(), window, cx)));
        let desk = crate::perf::timed("desk view", || cx.new(|cx| crate::ui::desk::DeskView::new(app.clone(), window, cx)));
        let history = crate::perf::timed("history view", || cx.new(|cx| crate::ui::history::HistoryView::new(app.clone(), window, cx)));
        let viewers = crate::perf::timed("viewers view", || cx.new(|cx| crate::ui::viewers::ViewersView::new(app.clone(), window, cx)));
        let publishing = crate::perf::timed("publishing view", || cx.new(|cx| crate::ui::publishing::PublishingView::new(app.clone(), window, cx)));
        let eoc = crate::perf::timed("eoc view", || cx.new(|cx| crate::ui::eoc::EocView::new(app.clone(), window, cx)));
        let workflows = crate::perf::timed("workflows view", || cx.new(|cx| crate::ui::workflows::WorkflowsView::new(app.clone(), window, cx)));
        let lab = crate::perf::timed("lab view", || cx.new(|cx| crate::ui::lab::LabView::new(app.clone(), window, cx)));
        let themes = crate::perf::timed("themes view", || cx.new(|cx| crate::ui::themes::ThemesView::new(app.clone(), window, cx)));
        let about = crate::perf::timed("about view", || cx.new(|cx| AboutView::new(app.clone(), cx)));
        let bug_report = crate::perf::timed("bug_report view", || cx.new(|cx| crate::ui::bug_report::BugReportView::new(app.clone(), window, cx)));
        let dev_logs = crate::perf::timed("dev_logs view", || cx.new(|cx| crate::ui::dev_logs::DevLogs::new(window, cx)));
        let setup_wizard = crate::perf::timed("setup_wizard view", || cx.new(|cx| crate::ui::setup_wizard::SetupWizardView::new(app.clone(), window, cx)));
        // First run: the setup wizard opens over the studio.
        if !app.read(cx).settings.setup_complete {
            app.update(cx, |s, _| s.modal = Modal::Setup);
        }
        let help = cx.new(|cx| crate::ui::help::HelpPanel::new(window, cx));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);

        let subscriptions = vec![
            cx.subscribe(&help, |this, _, _e: &crate::ui::help::HelpEvent, cx| {
                this.help_open = false;
                cx.notify();
            }),
            // CWXB-125: remember where the studio window is, for the next start.
            cx.observe_window_bounds(window, |_, window, cx| crate::window_places::remember("studio", window, cx)),
            cx.observe_in(&app, window, |this, app, window, cx| {
                // Find anything (Map Studio) asks for a window or a Settings page.
                if let Some(req) = app.update(cx, |s, _| s.open_request.take()) {
                    match req {
                        crate::app::OpenRequest::Modal(m) => this.open_modal(m, window, cx),
                        crate::app::OpenRequest::MapLayers => this.open_map_layers(cx),
                        crate::app::OpenRequest::Settings(page) => {
                            this.open_modal(Modal::Settings, window, cx);
                            this.settings.update(cx, |v, cx| v.show_page(page, cx));
                        }
                    }
                }
                // However it was opened (tab, shortcut, Find), the header tab returns to it.
                let ws = app.read(cx).workspace;
                if matches!(ws, Workspace::Desk | Workspace::Severe | Workspace::Winter) {
                    this.weather_last = ws;
                }
                // "Present" in the Show workspace asks for the output window.
                let want = app.update(cx, |s, _| std::mem::take(&mut s.want_output));
                if want && !app.read(cx).output_open() {
                    this.toggle_output(cx);
                }
                let close = app.update(cx, |s, _| std::mem::take(&mut s.want_close_output));
                if close && app.read(cx).output_open() {
                    this.toggle_output(cx);
                }
                // Report a bug: screenshot the app, then open the form.
                if let Some(new) = app.update(cx, |s, _| s.bug_capture.take()) {
                    this.capture_for_bug_report(new, cx);
                }
                cx.notify();
            }),
            // Closing the main window ends the app (and the output window with it).
            cx.on_release(|this: &mut Self, cx| {
                // CWXB-246: closing ends everything the app started.
                this.app.update(cx, |s, _| s.shutdown_everything());
                crate::ops::mark_clean_exit();
                crate::isolation::guard::clean_close();
                cx.quit()
            }),
        ];
        // CWXB-246: closing while a video is still being made asks first, instead of leaving it
        // (and its sound) running with no window. Otherwise everything the app started ends.
        {
            let weak = app.downgrade();
            let handle = window.window_handle();
            window.on_window_should_close(cx, move |_window, cx| close_requested(&weak, handle, cx));
        }
        Self {
            app,
            frames,
            map,
            severe,
            winter,
            weather_desk,
            weather_last: Workspace::Desk,
            graphics,
            show,
            live,
            media,
            settings,
            community,
            forecast_editor,
            desk,
            history,
            viewers,
            publishing,
            eoc,
            workflows,
            lab,
            themes,
            about,
            bug_report,
            setup_wizard,
            dev_logs,
            dev_open: false,
            help,
            help_open: false,
            last_modal: Modal::None,
            focus,
            _subscriptions: subscriptions,
        }
    }

    fn open_modal(&mut self, modal: Modal, window: &mut Window, cx: &mut Context<Self>) {
        if modal == Modal::Settings {
            self.settings.update(cx, |v, cx| v.load(window, cx));
        }
        if modal == Modal::Community {
            self.community.update(cx, |v, cx| v.load(cx));
        }
        if modal == Modal::Setup {
            // Start from the settings as they are now.
            let app = self.app.clone();
            self.setup_wizard = cx.new(|cx| crate::ui::setup_wizard::SetupWizardView::new(app, window, cx));
        }
        self.app.update(cx, |s, cx| {
            s.modal = modal;
            cx.notify();
        });
    }

    /// Screenshot the app window for a bug report once menus and the form have closed, then
    /// open the form (`new` starts a fresh report; otherwise the shot is added to the open one).
    fn capture_for_bug_report(&mut self, new: bool, cx: &mut Context<Self>) {
        cx.notify();
        cx.spawn(async move |this, cx| {
            // Let the frame without the menu / form reach the screen first.
            cx.background_executor().timer(std::time::Duration::from_millis(if new { 300 } else { 500 })).await;
            let shot = cx
                .background_executor()
                .spawn(async move {
                    // A new report starts clean: drop screenshots from an unsaved one first.
                    if new {
                        crate::bugreport::clear_pending();
                    }
                    crate::bugreport::capture_pending().map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.bug_report.update(cx, |view, cx| if new { view.begin(shot, cx) } else { view.add(shot, cx) });
                this.app.update(cx, |s, cx| {
                    s.modal = Modal::BugReport;
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn toggle_output(&mut self, cx: &mut Context<Self>) {
        // CWXB-219 stage 2: the Program window belongs to the on-air process, so it keeps
        // playing if the studio stalls. Falls back to a studio window if that process can't start.
        if self.app.read(cx).remote_output {
            crate::isolation::client::close_output();
            self.app.update(cx, |s, cx| {
                s.remote_output = false;
                cx.notify();
            });
            return;
        }
        let (isolate, on_top) = { let s = self.app.read(cx); (s.settings.process_isolation, s.settings.output_always_on_top) };
        if isolate && self.app.read(cx).output_window.is_none() {
            match crate::isolation::client::open_output(on_top) {
                Ok(()) => {
                    self.app.update(cx, |s, cx| {
                        s.remote_output = true;
                        s.toast(ToastKind::Info, "Program output window open - press F there for fullscreen");
                        cx.notify();
                    });
                    return;
                }
                Err(e) => {
                    log::warn!("Program window in the on-air process unavailable ({e:#}); opening it in the studio");
                }
            }
        }
        let existing = self.app.read(cx).output_window;
        if let Some(handle) = existing {
            let closed = handle.update(cx, |_, window, _| window.remove_window()).is_ok();
            self.app.update(cx, |s, cx| {
                s.output_window = None;
                cx.notify();
            });
            if closed {
                return;
            }
        }
        let app = self.app.clone();
        let frames = self.frames.clone();
        let on_top = self.app.read(cx).settings.output_always_on_top;
        let (bounds, display) = crate::window_places::open_bounds("output", WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(720.)), cx)), cx);
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("OpenWX • Program Output".into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            window_bounds: Some(bounds),
            display_id: display,
            kind: if on_top { WindowKind::Floating } else { WindowKind::Normal },
            app_id: Some("openwx-broadcaster-output".into()),
            ..Default::default()
        };
        match gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| OutputView::new(app, frames, window, cx))) {
            Ok((handle, _)) => self.app.update(cx, |s, cx| {
                s.output_window = Some(handle);
                s.toast(ToastKind::Info, "Program output window open - press F there for fullscreen");
                cx.notify();
            }),
            Err(e) => self.app.update(cx, |s, cx| {
                s.toast(ToastKind::Error, format!("Could not open output window: {e}"));
                cx.notify();
            }),
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let ctrl = ks.modifiers.control;
        if ctrl && ks.modifiers.shift && ks.key.eq_ignore_ascii_case("d") {
            self.dev_open = !self.dev_open;
            cx.notify();
            return;
        }
        // CWXB-126: F1 opens help for the tab on screen (again closes it); Esc closes it.
        if ks.key == "f1" || (self.help_open && ks.key == "escape") {
            if ks.key == "f1" && !self.help_open {
                let label = self.app.read(cx).workspace.label();
                self.help.update(cx, |h, cx| h.open_for(label, cx));
                self.help_open = true;
            } else {
                self.help_open = false;
            }
            cx.notify();
            return;
        }
        if ctrl && ks.modifiers.shift && ks.key.eq_ignore_ascii_case("b") {
            self.app.update(cx, |s, cx| {
                s.report_bug();
                cx.notify();
            });
            return;
        }
        // Settings > Shortcuts: this key press becomes the new shortcut.
        if let Some(action) = self.app.read(cx).shortcut_capture {
            if crate::shortcuts::is_modifier_only(ks) {
                return;
            }
            let chord = crate::shortcuts::chord(ks);
            self.app.update(cx, |s, cx| {
                s.shortcut_capture = None;
                if chord == "escape" {
                    cx.notify();
                    return;
                }
                let mut settings = s.settings.clone();
                match crate::shortcuts::assign(&mut settings.shortcuts, action, &chord) {
                    Ok(freed) => {
                        let msg = match freed.and_then(|f| crate::shortcuts::ACTIONS.iter().find(|a| a.0 == f)) {
                            Some(other) => format!("{} is now {}. \"{}\" no longer has a key.", crate::shortcuts::label(&chord), crate::shortcuts::ACTIONS.iter().find(|a| a.0 == action).map(|a| a.1).unwrap_or(action), other.1),
                            None => format!("Shortcut set: {}", crate::shortcuts::label(&chord)),
                        };
                        s.apply_settings(settings);
                        s.toast(ToastKind::Success, msg);
                    }
                    Err(e) => s.toast(ToastKind::Error, e),
                }
                cx.notify();
            });
            return;
        }
        let chord = crate::shortcuts::chord(ks);
        match crate::shortcuts::action_for(&self.app.read(cx).settings.shortcuts, &chord) {
            Some("take") => {
                self.app.update(cx, |s, cx| {
                    s.send_tab_to_air();
                    cx.notify();
                });
                return;
            }
            Some("black") => {
                self.app.update(cx, |s, cx| {
                    let b = !s.black;
                    s.set_black(b);
                    cx.notify();
                });
                return;
            }
            Some("severe") => {
                self.app.update(cx, |s, cx| {
                    let m = if s.severe_mode == crate::app::SevereMode::Off { crate::app::SevereMode::Severe } else { crate::app::SevereMode::Off };
                    s.set_severe_mode(m, cx);
                    cx.notify();
                });
                return;
            }
            Some("bars") => {
                self.app.update(cx, |s, cx| {
                    s.toggle_test_pattern();
                    cx.notify();
                });
                return;
            }
            Some("record") => {
                self.app.update(cx, |s, cx| {
                    s.toggle_recording();
                    cx.notify();
                });
                return;
            }
            Some("refresh") => {
                self.app.update(cx, |s, cx| {
                    s.refresh_radar(cx);
                    cx.notify();
                });
                return;
            }
            Some("output") => {
                self.toggle_output(cx);
                return;
            }
            Some("map") => {
                self.app.update(cx, |s, cx| {
                    s.take_live_map(crate::show::Transition::Fade);
                    cx.notify();
                });
                return;
            }
            Some(q) if q.starts_with("quick") && q != "quickbar" => {
                let i = q["quick".len()..].parse::<usize>().unwrap_or(1).saturating_sub(1);
                self.app.update(cx, |s, cx| {
                    s.take_recent(i);
                    cx.notify();
                });
                return;
            }
            Some("quickbar") => {
                self.app.update(cx, |s, cx| {
                    s.settings.quick_bar = !s.settings.quick_bar;
                    let _ = s.settings.save();
                    cx.notify();
                });
                return;
            }
            // Next / previous belong to the Show Builder and output window.
            _ => {}
        }
        match (ctrl, ks.key.as_str()) {
            (true, "0") => self.set_workspace(Workspace::Desk, cx),
            (true, "1") => self.set_workspace(Workspace::Map, cx),
            (true, "2") => self.set_workspace(Workspace::Graphics, cx),
            (true, "3") => self.set_workspace(Workspace::Show, cx),
            (true, "4") => self.open_map_layers(cx),
            (true, "5") => self.set_workspace(Workspace::Media, cx),
            (true, "6") => self.set_workspace(Workspace::Severe, cx),
            (true, "7") => self.set_workspace(Workspace::Winter, cx),
            (true, "8") => self.set_workspace(Workspace::Live, cx),
            (true, ",") => self.open_modal(Modal::Settings, window, cx),
            (false, "escape") => self.app.update(cx, |s, cx| {
                s.modal = Modal::None;
                cx.notify();
            }),
            _ => {}
        }
    }

    fn set_workspace(&mut self, workspace: Workspace, cx: &mut Context<Self>) {
        if matches!(workspace, Workspace::Desk | Workspace::Severe | Workspace::Winter) {
            self.weather_last = workspace;
        }
        self.app.update(cx, |s, cx| {
            s.workspace = workspace;
            cx.notify();
        });
    }

    /// Map Studio with the Map layers panel open (Ctrl+4, and the Weather Desk card).
    fn open_map_layers(&mut self, cx: &mut Context<Self>) {
        self.set_workspace(Workspace::Map, cx);
        self.map.update(cx, |m, cx| m.open_layer_browser(cx));
    }

    fn title_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.app.read(cx);
        let workspace = state.workspace;
        let recording = state.recording.as_ref().map(|r| r.started.elapsed().as_secs());
        // A graphic is on Program: offer the map back from every tab.
        // (The quick-take bar has its own MAP TO AIR; this one is for when the bar is hidden.)
        let graphic_on_air = !matches!(state.on_air, crate::app::OnAir::LiveMap) && !state.settings.quick_bar;
        // Go Live: (seconds, publishing yet).
        let streaming = state.golive.as_ref().map(|g| (g.started.elapsed().as_secs(), g.status().live));
        let black = state.black;
        let bars = state.test_pattern_on();
        let radio = state.radio;
        let output_open = state.output_open();
        let update_badge = update_notice(state).map(|(_, tip, color)| (tip, color));

        // The window controls (min/max/close, 3 x 34 px) sit to the right of this content and the
        // title bar does not shrink its content, so size it to exactly what is left; anything
        // that does not fit is dropped or clipped instead of pushing the close button off-screen.
        let viewport_w = f32::from(window.viewport_size().width);
        let content_w = (viewport_w - TITLE_BAR_PADDING - WINDOW_CONTROLS_W).max(200.0);
        let wide = content_w >= 1500.0;
        let medium = content_w >= 1150.0;
        let clock_format = match (state.settings.clock_24h, wide) {
            (true, true) => "%H:%M:%S",
            (true, false) => "%H:%M",
            (false, true) => "%-I:%M:%S %p",
            (false, false) => "%-I:%M %p",
        };
        let clock = chrono::Local::now().format(clock_format).to_string();

        // Weather Desk, Severe Center and Winter Studio are one header tab with inner tabs
        // (CWXB-229, CWXB-262). In severe mode it goes straight to the warnings.
        let severe_on = state.severe_mode != crate::app::SevereMode::Off;
        let weather_last = if severe_on && self.weather_last == Workspace::Desk { Workspace::Severe } else { self.weather_last };
        let tabs = Workspace::ALL
            .iter()
            .enumerate()
            .filter(|(_, w)| !matches!(**w, Workspace::Severe | Workspace::Winter))
            .map(|(i, w)| {
                let weather = *w == Workspace::Desk;
                let (label, short) = (w.label(), w.short_label());
                let w = if weather { weather_last } else { *w };
                let active = if weather { matches!(workspace, Workspace::Desk | Workspace::Severe | Workspace::Winter) } else { workspace == w };
                div()
                    .id(("ws", i))
                    .h_full()
                    .px(px(if wide { 14. } else { 9. }))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .cursor_pointer()
                    .text_size(px(13.))
                    .border_b_2()
                    .border_color(if active { ca(CYAN, 1.0) } else { ca(CYAN, 0.0) })
                    .text_color(if active { c(0xFFFFFF) } else { c(MUTED) })
                    .hover(|s| s.text_color(c(TEXT)))
                    .child(if wide { label } else { short })
                    // Buttons sit inside the title bar's window-drag area; occluding keeps Windows
                    // from treating a click on them as a click on the caption.
                    .occlude()
                    .on_click(cx.listener(move |this, _, _, cx| this.set_workspace(w, cx)))
            })
            .collect::<Vec<_>>();

        TitleBar::new()
            .bg(c(0x070A10))
            .border_b_1()
            .border_color(c(BORDER))
            .child(
                row()
                    .h_full()
                    .w(px(content_w))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .gap(px(if medium { 12. } else { 8. }))
                    .pl(px(6.))
                    .pr(px(8.))
                    .child(
                        row()
                            .flex_shrink_0()
                            .gap(px(8.))
                            // The owner's logo artwork (orange WX); narrow windows get the
                            // OPEN|WX letters alone in the same colours.
                            .when(wide, |d| d.child(crate::ui::logo(26.)))
                            .when(!wide, |d| {
                                d.child(
                                    row()
                                        .font_family(DISPLAY_FONT)
                                        .font_weight(FontWeight::BLACK)
                                        .text_size(px(17.))
                                        .child(div().text_color(c(0xFEFEFE)).child("OPEN"))
                                        .child(div().text_color(c(crate::ui::BRAND)).child("WX")),
                                )
                            }),
                    )
                    .child(row().h_full().flex_1().min_w_0().overflow_hidden().children(tabs))
                    .child(
                        row()
                            .flex_shrink_0()
                            .gap(px(6.))
                            .child(
                                button_small("rec", match recording {
                                    Some(secs) => format!("● REC {}:{:02}", secs / 60, secs % 60),
                                    None => "● REC".to_string(),
                                })
                                .when(recording.is_some(), |b| b.bg(c(RED)).border_color(c(RED)).text_color(c(0xFFFFFF)))
                                .occlude()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.app.update(cx, |s, cx| {
                                        s.toggle_recording();
                                        cx.notify();
                                    });
                                })),
                            )
                            .when(graphic_on_air, |r| r.child(
                                button_small("map-to-air", "MAP TO AIR")
                                    .border_color(c(GREEN))
                                    .text_color(c(GREEN))
                                    .occlude()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.app.update(cx, |s, cx| {
                                            s.take_live_map(crate::show::Transition::Fade);
                                            cx.notify();
                                        });
                                    })),
                            ))
                            .child(
                                button_small("golive", match streaming {
                                    Some((secs, true)) => format!("● LIVE {}:{:02}", secs / 60, secs % 60),
                                    Some((_, false)) => "● CONNECTING…".to_string(),
                                    None => "GO LIVE".to_string(),
                                })
                                .when(streaming.is_some_and(|s| s.1), |b| b.bg(c(RED)).border_color(c(RED)).text_color(c(0xFFFFFF)))
                                .when(streaming.is_some_and(|s| !s.1), |b| b.border_color(c(AMBER)).text_color(c(AMBER)))
                                .occlude()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.app.update(cx, |s, cx| {
                                        s.toggle_golive();
                                        cx.notify();
                                    });
                                })),
                            )
                            .child(
                                button_icon("exports", "download-2-line", if medium { "EXPORTS" } else { "" }, Btn::Small)
                                    .when(workspace == Workspace::Media, |b| b.border_color(c(CYAN)).text_color(c(CYAN)))
                                    .tooltip(|_, cx| cx.new(|_| crate::ui::graphics_studio::TooltipText("Exports and recordings: everything you exported or recorded, newest first.".into())).into())
                                    .occlude()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_workspace(Workspace::Media, cx);
                                        this.media.update(cx, |m, cx| m.show_exports(cx));
                                    })),
                            )
                            .child(
                                button_small("output", if output_open { "▣ OUTPUT ON" } else { "▣ OUTPUT" })
                                    .when(output_open, |b| b.border_color(c(GREEN)).text_color(c(GREEN)))
                                    .occlude()
                                    .on_click(cx.listener(|this, _, _, cx| this.toggle_output(cx))),
                            )
                            .child(
                                button_small("bars", if bars { "BARS ON" } else { "BARS" })
                                    .when(bars, |b| b.bg(c(0x3A2A05)).border_color(c(AMBER)).text_color(c(AMBER)))
                                    .tooltip(|_, cx| cx.new(|_| crate::ui::graphics_studio::TooltipText("Line-up test: colour bars and a 1 kHz tone at -20 dBFS on Program. Press again to go back to the map.".into())).into())
                                    .occlude()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.app.update(cx, |s, cx| {
                                            s.toggle_test_pattern();
                                            cx.notify();
                                        });
                                    })),
                            )
                            .child(
                                button_small("nwr", match radio { Some(true) => "NWR ON AIR", Some(false) => "NWR ON", None => "NWR" })
                                    .when(radio == Some(false), |b| b.border_color(c(GREEN)).text_color(c(GREEN)))
                                    .when(radio == Some(true), |b| b.bg(c(0x3A2A05)).border_color(c(AMBER)).text_color(c(AMBER)))
                                    .tooltip(|_, cx| cx.new(|_| crate::ui::graphics_studio::TooltipText("NOAA Weather Radio: listen to your local transmitter's stream on the alert output (not on air). Set the stream link in Settings > Audio. Press again to stop.".into())).into())
                                    .occlude()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.app.update(cx, |s, cx| {
                                            s.toggle_radio();
                                            cx.notify();
                                        });
                                    })),
                            )
                            .child(
                                button_small("black", if black { "■ BLACK ON" } else { "BLACK" })
                                    .when(black, |b| b.bg(c(0x3A2A05)).border_color(c(AMBER)).text_color(c(AMBER)))
                                    .occlude()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.app.update(cx, |s, cx| {
                                            let b = !s.black;
                                            s.set_black(b);
                                            cx.notify();
                                        });
                                    })),
                            )
                            .when(medium, |d| {
                                d.child(
                                    div()
                                        .font_family(DISPLAY_FONT)
                                        .text_size(px(15.))
                                        .text_color(c(TEXT))
                                        .px(px(6.))
                                        .child(clock),
                                )
                            })
                            .child(
                                button_small("branding", if medium { "Branding & sponsors" } else { "Brand" })
                                    .occlude()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.settings.update(cx, |v, cx| v.show_branding(cx));
                                        this.open_modal(Modal::Settings, window, cx);
                                    })),
                            )
                            .child(
                                // Report a bug (same as Ctrl+Shift+B): screenshots the app, then opens the form.
                                button_small("report-bug", if medium { "Report a bug" } else { "Bug" })
                                    .border_color(c(AMBER))
                                    .text_color(c(AMBER))
                                    .occlude()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.app.update(cx, |s, cx| {
                                            s.report_bug();
                                            cx.notify();
                                        });
                                    })),
                            )
                            .child(
                                button_small("settings", if medium { "⚙ Settings" } else { "⚙" })
                                    .occlude()
                                    .on_click(cx.listener(|this, _, window, cx| this.open_modal(Modal::Settings, window, cx))),
                            )
                            .when(wide, |d| {
                                d.child(
                                    button_small("whatsnew", "What's new")
                                        .occlude()
                                        .on_click(cx.listener(|this, _, window, cx| this.open_modal(Modal::Changelog, window, cx))),
                                )
                            })
                            .child(
                                button_small("about", if medium { "About" } else { "?" })
                                    .occlude()
                                    .on_click(cx.listener(|this, _, window, cx| this.open_modal(Modal::About, window, cx))),
                            )
                            // Like Discord: a download icon at the end of the top row while an
                            // update is waiting (green) or downloading (cyan); click for details.
                            .when_some(update_badge, |d, (tip, color)| {
                                d.child(
                                    div()
                                        .id("update-badge")
                                        .size(px(26.))
                                        .flex()
                                        .flex_shrink_0()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .bg(ca(color, 0.14))
                                        .hover(move |s| s.bg(ca(color, 0.3)))
                                        .child(crate::ui::icons::ri("download-2-line", 17., color))
                                        .tooltip(move |_, cx| cx.new(|_| crate::ui::graphics_studio::TooltipText(tip.clone().into())).into())
                                        .occlude()
                                        .on_click(cx.listener(|this, _, window, cx| this.open_modal(Modal::Updates, window, cx))),
                                )
                            }),
                    ),
            )
    }

    fn status_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.app.read(cx);
        let updated = state
            .data
            .updated_at
            .map(|t| format!("Data {}", t.format("%-I:%M %p")))
            .unwrap_or_else(|| "Loading data…".into());
        let radar_age = state
            .data
            .radar
            .as_ref()
            .and_then(|r| r.latest_past())
            .map(|f| {
                let minutes = (chrono::Utc::now().timestamp() - f.time) / 60;
                format!("Radar {minutes} min old")
            })
            .unwrap_or_else(|| "Radar —".into());
        let engine = state.engine.status();
        let alerts = state.data.local_alerts.len();
        let map_alerts = state.data.map_alerts.len();
        let show = format!(
            "{} • {} scenes{}",
            state.show.name,
            state.show.scenes.len(),
            state.show_pos.map(|p| format!(" • on scene {}", p + 1)).unwrap_or_default()
        );
        let refreshing = state.refreshing;

        row()
            .h(px(26.))
            .flex_shrink_0()
            .overflow_hidden()
            .w_full()
            .px(px(12.))
            .gap(px(16.))
            .bg(c(0x070A10))
            .border_t_1()
            .border_color(c(BORDER))
            .text_size(px(11.))
            .text_color(c(MUTED))
            .child(
                row()
                    .gap(px(6.))
                    .child(div().w(px(7.)).h(px(7.)).rounded(px(4.)).bg(if state.health.radar.ok { c(GREEN) } else { c(AMBER) }))
                    .child(if refreshing { "Refreshing…".to_string() } else { updated }),
            )
            .child(div().child(radar_age))
            .child(div().child(if engine.ready { format!("MapLibre {:.0} fps", engine.fps) } else { "MapLibre starting".into() }))
            .child(div().text_color(if alerts > 0 { c(RED) } else { c(MUTED) }).child(format!("{alerts} local alerts • {map_alerts} on map")))
            .child(div().child(show))
            .child(div().flex_1())
            .child(
                div()
                    .id("readiness-open")
                    .px(px(8.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|s| s.text_color(c(TEXT)))
                    .child("Ready for air?")
                    .on_click(cx.listener(|this, _, window, cx| this.open_modal(Modal::Readiness, window, cx))),
            )
            .child({
                let (errors, warnings) = crate::devlog::counts();
                let color = if errors > 0 { RED } else if warnings > 0 { AMBER } else { MUTED };
                div()
                    .id("devlog-open")
                    .px(px(8.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_color(c(color))
                    .when(self.dev_open, |d| d.bg(ca(CYAN, 0.18)).text_color(c(CYAN)))
                    .hover(|s| s.bg(ca(0x2A3449, 0.8)))
                    .child(if errors + warnings > 0 {
                        format!("⚠ {errors} error{} • {warnings} warning{} • Dev logs", if errors == 1 { "" } else { "s" }, if warnings == 1 { "" } else { "s" })
                    } else {
                        "Dev logs".to_string()
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.dev_open = !this.dev_open;
                        cx.notify();
                    }))
            })
            .child(
                div()
                    .id("help-open")
                    .px(px(8.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_color(c(MUTED))
                    .when(self.help_open, |d| d.bg(ca(CYAN, 0.18)).text_color(c(CYAN)))
                    .hover(|s| s.bg(ca(0x2A3449, 0.8)))
                    .child("Help (F1)")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.help_open {
                            let label = this.app.read(cx).workspace.label();
                            this.help.update(cx, |h, cx| h.open_for(label, cx));
                        }
                        this.help_open = !this.help_open;
                        cx.notify();
                    })),
            )
            .child(div().child(state.settings.api_base.clone()))
            .child(div().text_color(c(MUTED)).child(format!("v{APP_VERSION} • build {}", crate::config::APP_BUILD)))
            .when_some(update_notice(state).map(|(short, _, color)| (short, color)), |d, (short, color)| {
                d.child(
                    div()
                        .id("status-update")
                        .px(px(8.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .text_color(c(color))
                        .font_weight(FontWeight::SEMIBOLD)
                        .hover(move |s| s.bg(ca(color, 0.18)))
                        .child(short)
                        .on_click(cx.listener(|this, _, window, cx| this.open_modal(Modal::Updates, window, cx))),
                )
            })
    }

    fn modal_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let modal = self.app.read(cx).modal;
        if modal == Modal::Sponsors && self.last_modal != modal {
            self.settings.update(cx, |view, cx| view.load(window, cx));
        }
        self.last_modal = modal;
        if modal == Modal::None {
            return None;
        }
        // The six tools share one size and spot (they opened at random-looking sizes).
        const TOOL_W: f32 = 1180.;
        let is_tool = matches!(modal, Modal::Desk | Modal::Viewers | Modal::Publishing | Modal::Eoc | Modal::Workflows | Modal::Lab);
        let (title, width) = match modal {
            Modal::Settings => ("Settings", 1080.),
            Modal::Sponsors => ("Sponsor settings", 760.),
            Modal::About => ("About OpenWX Broadcasting", 760.),
            Modal::Setup => ("Set up OpenWX Broadcasting", 860.),
            Modal::Changelog => ("What's new", 760.),
            Modal::Updates => ("Software updates", 760.),
            Modal::Readiness => ("Ready for air?", 720.),
            Modal::Community => ("Community board", 760.),
            Modal::ForecastEditor => ("Forecast editor", 980.),
            Modal::DataSources => ("Data sources", 980.),
            Modal::Desk => ("Forecaster notebook", TOOL_W),
            Modal::History => ("Event history", 1080.),
            Modal::Viewers => ("Viewer submissions", TOOL_W),
            Modal::Publishing => ("Publishing", TOOL_W),
            Modal::Eoc => ("Emergency operations", TOOL_W),
            Modal::Workflows => ("Workflow automation", TOOL_W),
            Modal::Lab => ("Science lab", TOOL_W),
            Modal::Themes => ("Map themes", 1180.),
            Modal::BugReport => ("Report a bug", 760.),
            Modal::None => ("", 600.),
        };
        let body: AnyElement = match modal {
            Modal::Settings | Modal::Sponsors => self.settings.clone().into_any_element(),
            Modal::Community => self.community.clone().into_any_element(),
            Modal::ForecastEditor => self.forecast_editor.clone().into_any_element(),
            Modal::Desk => self.desk.clone().into_any_element(),
            Modal::History => self.history.clone().into_any_element(),
            Modal::Viewers => self.viewers.clone().into_any_element(),
            Modal::Publishing => self.publishing.clone().into_any_element(),
            Modal::Eoc => self.eoc.clone().into_any_element(),
            Modal::Workflows => self.workflows.clone().into_any_element(),
            Modal::Lab => self.lab.clone().into_any_element(),
            Modal::Themes => self.themes.clone().into_any_element(),
            Modal::BugReport => self.bug_report.clone().into_any_element(),
            Modal::Setup => self.setup_wizard.clone().into_any_element(),
            _ => self.about.clone().into_any_element(),
        };
        Some(
            div()
                .id("modal-scrim")
                .absolute()
                .inset_0()
                .bg(rgba(0x02040AC0))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .occlude()
                .child(
                    col()
                        .id("modal")
                        .w(px(width))
                        .max_w(relative(0.96))
                        .max_h(relative(0.88))
                        // Settings and the six tools open at one fixed size, so they don't land in different spots (CWXB-70).
                        .when(modal == Modal::Settings || is_tool, |d| d.h(relative(0.88)))
                        .bg(c(PANEL))
                        .border_1()
                        .border_color(c(BORDER))
                        .rounded(px(10.))
                        .shadow_lg()
                        .child(
                            row()
                                .px(px(18.))
                                .py(px(12.))
                                .border_b_1()
                                .border_color(c(BORDER))
                                .child(div().font_family(DISPLAY_FONT).text_size(px(20.)).text_color(c(TEXT)).child(title))
                                .child(div().flex_1())
                                .when(!matches!(modal, Modal::Settings | Modal::Sponsors | Modal::Readiness | Modal::Community | Modal::ForecastEditor | Modal::DataSources | Modal::Desk | Modal::History | Modal::Viewers | Modal::Publishing | Modal::Eoc | Modal::Workflows | Modal::Lab | Modal::Themes | Modal::BugReport), |d| {
                                    d.child(button_small("to-updates", "Updates").on_click(cx.listener(|this, _, window, cx| this.open_modal(Modal::Updates, window, cx))))
                                        .child(button_small("to-changelog", "What's new").on_click(cx.listener(|this, _, window, cx| this.open_modal(Modal::Changelog, window, cx))))
                                })
                                .child(button_small("close-modal", "✕").on_click(cx.listener(|this, _, _, cx| {
                                    this.app.update(cx, |s, cx| {
                                        s.modal = Modal::None;
                                        cx.notify();
                                    });
                                }))),
                        )
                        .child(div().id("modal-body").w_full().min_w_0().p(px(18.))
                            .when(modal == Modal::Settings, |d| d.flex().flex_col().flex_1().min_h_0())
                            .when(modal != Modal::Settings, |d| d.overflow_y_scroll())
                            .when(is_tool, |d| d.flex_1().min_h_0())
                            .child(body)),
                ),
        )
    }

    fn toasts(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let toasts = self.app.read(cx).toasts.clone();
        col()
            .absolute()
            .bottom(px(40.))
            .right(px(16.))
            .gap(px(8.))
            .w(px(380.))
            .children(toasts.into_iter().map(|t| {
                let color = match t.kind {
                    ToastKind::Info => CYAN,
                    ToastKind::Success => GREEN,
                    ToastKind::Error => RED,
                };
                let id = t.id;
                row()
                    .id(("toast", id as usize))
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(8.))
                    .bg(c(0x111724))
                    .border_1()
                    .border_color(ca(color, 0.6))
                    .border_l_4()
                    .shadow_lg()
                    .cursor_pointer()
                    // min_w_0 lets the text box narrower than its longest word so it wraps
                    // inside the card instead of running off it.
                    .items_start()
                    .overflow_hidden()
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_normal().text_size(px(13.)).line_height(px(18.)).text_color(c(TEXT)).child({
                        // Very long messages (paths, errors) are shortened on screen; the
                        // log keeps the full text.
                        let mut text: String = t.text.chars().take(240).collect();
                        if t.text.chars().count() > 240 {
                            text.push('…');
                        }
                        text
                    }))
                    .child(div().flex_shrink_0().text_size(px(12.)).text_color(c(MUTED)).child("✕"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.app.update(cx, |s, cx| {
                            s.dismiss_toast(id);
                            cx.notify();
                        });
                    }))
            }))
    }
}

impl MainView {
    /// Quick-take strip under the title bar, on every tab: what is on Program, the live map and
    /// the last graphics aired, each one click (or Ctrl+M / Alt+1..5) from air. F8 hides it.
    fn quick_bar(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.app.read(cx);
        if !state.settings.quick_bar {
            return None;
        }
        let map_on_air = matches!(state.on_air, crate::app::OnAir::LiveMap);
        let on_air = match &state.on_air {
            crate::app::OnAir::LiveMap => "Live map".to_string(),
            crate::app::OnAir::Graphic(name) => name.clone(),
        };
        let keys = &state.settings.shortcuts;
        let key = |id: &str| {
            let k = crate::shortcuts::chord_for(keys, id);
            if k.is_empty() { String::new() } else { format!("  {}", crate::shortcuts::label(k)) }
        };
        let map_key = key("map");
        let recent: Vec<(usize, String, bool, String)> = state
            .recent_aired
            .iter()
            .enumerate()
            .map(|(i, g)| (i, g.name.clone(), matches!(&state.on_air, crate::app::OnAir::Graphic(n) if *n == g.name), key(&format!("quick{}", i + 1))))
            .collect();
        Some(
            row()
                .h(px(30.))
                .flex_shrink_0()
                .w_full()
                .overflow_hidden()
                .gap(px(6.))
                .px(px(8.))
                .bg(c(0x0A0E16))
                .border_b_1()
                .border_color(c(BORDER))
                .text_size(px(12.))
                .child(div().flex_shrink_0().text_color(c(MUTED)).child("ON AIR"))
                .child(div().flex_shrink_0().max_w(px(260.)).overflow_hidden().text_color(c(0xFFFFFF)).child(on_air))
                .child(div().flex_shrink_0().w(px(1.)).h(px(16.)).bg(c(BORDER)))
                .child(
                    button_small("qt-map", format!("MAP TO AIR{map_key}"))
                        .flex_shrink_0()
                        .when(!map_on_air, |b| b.border_color(c(GREEN)).text_color(c(GREEN)))
                        .when(map_on_air, |b| b.opacity(0.5))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.app.update(cx, |s, cx| {
                                s.take_live_map(crate::show::Transition::Fade);
                                cx.notify();
                            });
                        })),
                )
                .when(recent.is_empty(), |r| r.child(div().text_color(c(MUTED)).child("Graphics you take to air appear here for one-click retakes.")))
                .when(!recent.is_empty(), |r| r.child(div().flex_shrink_0().text_color(c(MUTED)).child("RECENT")))
                .children(recent.into_iter().map(|(i, name, live, k)| {
                    let short: String = if name.chars().count() > 28 { format!("{}…", name.chars().take(27).collect::<String>()) } else { name };
                    button_small(("qt-recent", i), format!("{short}{k}"))
                        .flex_shrink_0()
                        .when(live, |b| b.border_color(c(RED)).text_color(c(0xFFFFFF)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.app.update(cx, |s, cx| {
                                s.take_recent(i);
                                cx.notify();
                            });
                        }))
                }))
                .child(div().flex_1())
                .child(
                    button_small("qt-hide", format!("Hide{}", key("quickbar")))
                        .flex_shrink_0()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.app.update(cx, |s, cx| {
                                s.settings.quick_bar = false;
                                let _ = s.settings.save();
                                s.toast(ToastKind::Info, "Quick-take bar hidden: F8 brings it back");
                                cx.notify();
                            });
                        })),
                ),
        )
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = self.app.read(cx).workspace;
        crate::perf::doing(match workspace {
            Workspace::Map => "drawing Map Studio",
            Workspace::Severe => "drawing Severe Center",
            Workspace::Winter => "drawing Winter Studio",
            Workspace::Graphics => "drawing Graphics Studio",
            Workspace::Show => "drawing Show Studio",
            Workspace::Live => "drawing Live",
            Workspace::Desk => "drawing Weather Desk",
            Workspace::Media => "drawing Media",
        });
        let title_bar = self.title_bar(window, cx);
        let quick = self.quick_bar(cx);
        let status = self.status_bar(cx);
        let modal = self.modal_layer(window, cx);
        let toasts = self.toasts(cx);
        // Every Program frame (30 a second while Output, a recording or a map studio needs frames)
        // redraws the window. Studios with no live video are cached: they redraw only when they
        // are notified (their own changes, or the app state they observe), not on every frame.
        // Uncached, the Graphics Studio was rebuilt 30 times a second and held the UI thread at
        // 100%, which made the whole app lag and freeze.
        let fill = || StyleRefinement::default().size_full();
        let body: AnyElement = match workspace {
            Workspace::Map => self.map.clone().into_any_element(),
            // One header tab, three inner tabs (CWXB-262): Desk | Severe Weather | Winter Weather.
            Workspace::Desk | Workspace::Severe | Workspace::Winter => {
                let inner = |id: &'static str, text: &'static str, target: Workspace| {
                    let on = workspace == target;
                    div()
                        .id(id)
                        .h_full()
                        .px(px(14.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(px(13.))
                        .border_b_2()
                        .border_color(if on { ca(CYAN, 1.0) } else { ca(CYAN, 0.0) })
                        .text_color(if on { c(0xFFFFFF) } else { c(MUTED) })
                        .hover(|s| s.text_color(c(TEXT)))
                        .child(text)
                        .on_click(cx.listener(move |this, _, _, cx| this.set_workspace(target, cx)))
                };
                let content = match workspace {
                    Workspace::Desk => self.weather_desk.clone().cached(fill()).into_any_element(),
                    Workspace::Severe => self.severe.clone().into_any_element(),
                    _ => self.winter.clone().cached(fill()).into_any_element(),
                };
                col()
                    .size_full()
                    .child(
                        row()
                            .h(px(34.))
                            .flex_shrink_0()
                            .px(px(8.))
                            .bg(c(0x0B0F17))
                            .border_b_1()
                            .border_color(c(BORDER))
                            .child(inner("ws-inner-desk", "Desk", Workspace::Desk))
                            .child(inner("ws-inner-severe", "Severe Weather", Workspace::Severe))
                            .child(inner("ws-inner-winter", "Winter Weather", Workspace::Winter)),
                    )
                    .child(div().flex_1().w_full().min_h_0().child(content))
                    .into_any_element()
            }
            Workspace::Graphics => self.graphics.clone().cached(fill()).into_any_element(),
            Workspace::Show => self.show.clone().into_any_element(),
            Workspace::Live => self.live.clone().into_any_element(),
            Workspace::Media => self.media.clone().cached(fill()).into_any_element(),
        };

        col()
            .size_full()
            .relative()
            .bg(c(BG))
            .font_family(UI_FONT)
            .text_color(c(TEXT))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .child(title_bar)
            .children(quick)
            .child(div().flex_1().min_h_0().w_full().child(body))
            .when(self.dev_open, |d| d.child(self.dev_logs.clone()))
            .when(self.help_open, |d| d.child(self.help.clone()))
            .child(status)
            .child(toasts)
            .children(modal)
    }
}
