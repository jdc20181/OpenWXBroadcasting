//! Program output window: the clean 16:9 feed for screen sharing, capture or a second monitor.

use std::rc::Rc;

use gpui_kit::{prelude::FluentBuilder as _, *};

use crate::{
    app::{AppState, FrameStore},
    ui::{
        c,
        frame_view::{frame_canvas, ImageSlot},
    },
};

pub struct OutputView {
    app: Entity<AppState>,
    frames: Entity<FrameStore>,
    slot: Rc<ImageSlot>,
    focus: FocusHandle,
    show_hint: bool,
    _subscriptions: Vec<Subscription>,
}

impl OutputView {
    pub fn new(app: Entity<AppState>, frames: Entity<FrameStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // The picture area opens at exactly the output size (Settings > Output size), so window
        // capture in OBS gets every pixel. Larger than the screen: the window system caps it.
        let dims = app.read(cx).settings.output_dims();
        fit_to_output(window, dims);
        let subscriptions = vec![
            cx.observe(&frames, |_, _, cx| cx.notify()),
            // CWXB-125: the Program window reopens on the same monitor and size.
            cx.observe_window_bounds(window, |_, window, cx| crate::window_places::remember("output", window, cx)),
            // Closing the output window ends the presentation: the main window must not keep
            // showing OUTPUT ON with a show still "on air".
            cx.on_release(|this, cx| {
                this.app.update(cx, |s, cx| {
                    s.output_window = None;
                    if s.show_running || s.show_pos.is_some() {
                        s.show_running = false;
                        s.show_pos = None;
                        s.toast(crate::app::ToastKind::Info, "Presentation ended");
                    }
                    cx.notify();
                });
            }),
        ];
        Self {
            app,
            frames,
            slot: ImageSlot::new(),
            focus,
            show_hint: true,
            _subscriptions: subscriptions,
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let chord = crate::shortcuts::chord(&event.keystroke);
        match crate::shortcuts::action_for(&self.app.read(cx).settings.shortcuts, &chord) {
            Some("next") => {
                self.app.update(cx, |s, cx| {
                    s.next_scene();
                    cx.notify();
                });
                return;
            }
            Some("prev") => {
                self.app.update(cx, |s, cx| {
                    s.prev_scene();
                    cx.notify();
                });
                return;
            }
            _ => {}
        }
        match event.keystroke.key.as_str() {
            "f" | "f11" => window.toggle_fullscreen(),
            "escape" => {
                if window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
            }
            "right" | "pagedown" => self.app.update(cx, |s, cx| {
                s.next_scene();
                cx.notify();
            }),
            "pageup" => self.app.update(cx, |s, cx| {
                s.prev_scene();
                cx.notify();
            }),
            "b" => self.app.update(cx, |s, cx| {
                let b = !s.black;
                s.set_black(b);
                cx.notify();
            }),
            "h" => {
                self.show_hint = !self.show_hint;
                cx.notify();
            }
            "s" if !window.is_fullscreen() => {
                let dims = self.app.read(cx).settings.output_dims();
                fit_to_output(window, dims);
                self.app.update(cx, |s, cx| {
                    s.toast(crate::app::ToastKind::Info, format!("Program window sized to {}x{}", dims.0, dims.1));
                    cx.notify();
                });
            }
            _ => {}
        }
    }
}

impl Render for OutputView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let image = self.frames.read(cx).program.clone();
        div()
            .size_full()
            .bg(c(0x000000))
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, window, cx| {
                window.focus(&this.focus, cx);
                this.show_hint = false;
                // Touchscreen / click: hotspots on the graphic on air.
                if let Some((x, y)) = this.slot.to_frame(e.position) {
                    this.app.update(cx, |s, cx| {
                        s.output_click(x as f32, y as f32);
                        cx.notify();
                    });
                }
                cx.notify();
            }))
            .child(frame_canvas(image, self.slot.clone()).size_full())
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
                        .child("F fullscreen • S fit to output size • Space/→ next scene • ← previous • B black • H hide this"),
                )
            })
    }
}

/// Sizes the window so its picture area is exactly `dims` screen pixels (window sizes are in
/// scaled units, so divide by the display scale).
pub fn fit_to_output(window: &mut Window, dims: (u32, u32)) {
    let scale = window.scale_factor().max(0.5);
    window.resize(size(px(dims.0 as f32 / scale), px(dims.1 as f32 / scale)));
}
