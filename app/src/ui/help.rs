//! Built-in help panel (CWXB-126): F1 opens the page for the tab you're on; the search box
//! finds any page. Docked on the right over the workspace; Esc or the close button hides it.

use gpui_kit::{
    component::input::{Input, InputEvent, InputState},
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    help,
    ui::{c, ca, col, heading, muted, row, BORDER, CYAN, MUTED, PANEL, TEXT},
};

pub struct HelpPanel {
    page: &'static str,
    search: Entity<InputState>,
    query: String,
    _subscriptions: Vec<Subscription>,
}

impl HelpPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search help…"));
        let subscriptions = vec![cx.subscribe_in(&search, window, |this, state, e: &InputEvent, _, cx| {
            if matches!(e, InputEvent::Change) {
                this.query = state.read(cx).value().to_string();
                cx.notify();
            }
        })];
        Self { page: "start", search, query: String::new(), _subscriptions: subscriptions }
    }

    /// Show the page for a tab (`Workspace::label`).
    pub fn open_for(&mut self, workspace_label: &str, cx: &mut Context<Self>) {
        self.page = help::for_workspace(workspace_label).id;
        cx.notify();
    }
}

pub enum HelpEvent {
    Close,
}

impl EventEmitter<HelpEvent> for HelpPanel {}

impl Render for HelpPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = help::by_id(self.page).unwrap_or(&help::PAGES[0]);
        let results = help::search(&self.query);
        let list = results.iter().enumerate().map(|(i, p)| {
            let id = p.id;
            let active = id == self.page;
            div()
                .id(("help-topic", i))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(4.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(c(if active { CYAN } else { TEXT }))
                .when(active, |d| d.bg(ca(CYAN, 0.12)))
                .hover(|s| s.bg(ca(0x2A3449, 0.8)))
                .child(p.title)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = id;
                    cx.notify();
                }))
        });
        let body = page.body.iter().map(|para| {
            if let Some(item) = para.strip_prefix("- ") {
                row().items_start().gap(px(6.)).child(div().text_color(c(MUTED)).child("•")).child(div().flex_1().child(item.to_string()))
            } else {
                row().child(div().flex_1().child(para.to_string()))
            }
        });
        let empty = results.is_empty();
        col()
            .id("help-panel")
            .absolute()
            .top(px(40.))
            .right(px(8.))
            .bottom(px(36.))
            .w(px(560.))
            .bg(c(PANEL))
            .border_1()
            .border_color(c(BORDER))
            .rounded(px(8.))
            .shadow_lg()
            .occlude()
            .child(
                row()
                    .h(px(40.))
                    .px(px(12.))
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(c(BORDER))
                    .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child("Help"))
                    .child(muted("F1 opens help for this tab"))
                    .child(
                        div()
                            .id("help-close")
                            .cursor_pointer()
                            .p(px(4.))
                            .rounded(px(4.))
                            .hover(|s| s.bg(ca(0x2A3449, 0.8)))
                            .child(crate::ui::icons::ri("close-line", 16., TEXT))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(HelpEvent::Close))),
                    ),
            )
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(
                        col()
                            .w(px(190.))
                            .h_full()
                            .p(px(8.))
                            .gap(px(4.))
                            .border_r_1()
                            .border_color(c(BORDER))
                            .child(Input::new(&self.search))
                            .child(col().id("help-topics").flex_1().overflow_y_scroll().gap(px(2.)).children(list).when(empty, |d| d.child(muted("No page matches."))))
                    )
                    .child(
                        col()
                            .id("help-page")
                            .flex_1()
                            .h_full()
                            .p(px(14.))
                            .gap(px(10.))
                            .overflow_y_scroll()
                            .text_size(px(13.))
                            .text_color(c(TEXT))
                            .child(heading(page.title))
                            .children(body),
                    ),
            )
    }
}
