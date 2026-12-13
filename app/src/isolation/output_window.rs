//! Stage 2 (CWXB-219): the Program output window, owned by the on-air process. It shows the
//! frames the on-air compositor makes, so it keeps playing when the studio freezes or restarts.
//! Its keys and clicks go back to the studio, which runs the show: F fullscreen, S fit to output
//! size and H hint stay here.

use std::{
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};

use gpui_kit::{prelude::FluentBuilder as _, *};

use super::ipc::ToMain;
use crate::ui::{
    c,
    frame_view::{frame_canvas, ImageSlot},
};

static OPEN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug)]
pub struct WindowCmd {
    pub open: bool,
    pub on_top: bool,
}

fn sender() -> &'static Mutex<Option<Sender<WindowCmd>>> {
    static S: OnceLock<Mutex<Option<Sender<WindowCmd>>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

/// The studio asked to open or close the window (ignored without a window system, as in tests).
pub fn request(open: bool, on_top: bool) {
    if let Some(tx) = sender().lock().ok().and_then(|s| s.clone()) {
        let _ = tx.send(WindowCmd { open, on_top });
    }
}

/// Runs the window system on the main thread for the life of the on-air process.
pub fn run_app() {
    let (tx, rx) = mpsc::channel::<WindowCmd>();
    if let Ok(mut s) = sender().lock() {
        *s = Some(tx);
    }
    let rx = Rc::new(rx);
    gpui_kit::application().with_assets(crate::ui::icons::AppAssets).run(move |cx: &mut App| {
        gpui_kit::init(cx);
        crate::ui::apply_component_theme(cx);
        let rx = rx.clone();
        cx.spawn(async move |cx| {
            let mut handle: Option<AnyWindowHandle> = None;
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                while let Ok(cmd) = rx.try_recv() {
                    let _ = cx.update(|cx| apply(cmd, &mut handle, cx));
                }
                if handle.is_some() && !OPEN.load(Ordering::Relaxed) {
                    handle = None;
                }
            }
        })
        .detach();
    });
}

fn apply(cmd: WindowCmd, handle: &mut Option<AnyWindowHandle>, cx: &mut App) {
    if !cmd.open {
        if let Some(h) = handle.take() {
            let _ = h.update(cx, |_, window, _| window.remove_window());
        }
        OPEN.store(false, Ordering::Relaxed);
        return;
    }
    if handle.is_some() {
        return;
    }
    let (bounds, display) = crate::window_places::open_bounds("output", WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(720.)), cx)), cx);
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions { title: Some("OpenWX • Program Output".into()), appears_transparent: false, traffic_light_position: None }),
        window_bounds: Some(bounds),
        display_id: display,
        kind: if cmd.on_top { WindowKind::Floating } else { WindowKind::Normal },
        app_id: Some("openwx-broadcaster-output".into()),
        ..Default::default()
    };
    match gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| RemoteOutputView::new(window, cx))) {
        Ok((h, _)) => {
            *handle = Some(h.into());
            OPEN.store(true, Ordering::Relaxed);
        }
        Err(e) => log::warn!("on-air process: could not open the Program window: {e:?}"),
    }
}

struct RemoteOutputView {
    slot: Rc<ImageSlot>,
    focus: FocusHandle,
    image: Option<Arc<RenderImage>>,
    serial: u64,
    show_hint: bool,
    _subscriptions: Vec<Subscription>,
}

impl RemoteOutputView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let subscriptions = vec![
            cx.observe_window_bounds(window, |_, window, cx| crate::window_places::remember("output", window, cx)),
            cx.on_release(|_, _| {
                OPEN.store(false, Ordering::Relaxed);
                super::child::tell_studio(&ToMain::OutputClosed);
            }),
        ];
        // Frame pump at the output rate.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(16)).await;
            let Some(compositor) = super::program_run::compositor() else { continue };
            let Some(frame) = compositor.program_frame() else { continue };
            let alive = this.update(cx, |v, cx| {
                if frame.serial != v.serial {
                    v.serial = frame.serial;
                    v.image = crate::app::to_image(&frame);
                    cx.notify();
                }
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();
        Self { slot: ImageSlot::new(), focus, image: None, serial: 0, show_hint: true, _subscriptions: subscriptions }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let action = |a: &str| super::child::tell_studio(&ToMain::OutputKey { action: a.into() });
        match event.keystroke.key.as_str() {
            "f" | "f11" => window.toggle_fullscreen(),
            "escape" if window.is_fullscreen() => window.toggle_fullscreen(),
            "right" | "pagedown" | "space" => action("next"),
            "left" | "pageup" => action("prev"),
            "b" => action("black"),
            "h" => {
                self.show_hint = !self.show_hint;
                cx.notify();
            }
            "s" if !window.is_fullscreen() => {
                let dims = super::program_run::output_dims();
                crate::ui::output::fit_to_output(window, dims);
            }
            _ => {}
        }
    }
}

impl Render for RemoteOutputView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(c(0x000000))
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.show_hint = false;
                if let Some((x, y)) = this.slot.to_frame(e.position) {
                    super::child::tell_studio(&ToMain::OutputClick { x: x as f32, y: y as f32 });
                }
                cx.notify();
            }))
            .child(frame_canvas(self.image.clone(), self.slot.clone()).size_full())
            .when(self.show_hint, |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom(px(12.))
                        .left(px(12.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .bg(rgba(0x000000B0))
                        .text_size(px(12.))
                        .text_color(c(0xC8CED8))
                        .child("F fullscreen • S fit to output size • Space/→ next scene • ← previous • B black • H hide this • keeps playing if the studio stalls"),
                )
            })
    }
}
