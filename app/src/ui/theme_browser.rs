//! More themes: every graphics theme as a picture, in a panel beside the graphic (or filling
//! Graphics Studio when expanded). The ribbon's Style group is the quick way to a theme and this
//! is the visual way, the same pattern as Map layers (layer_browser.rs).
//!
//! The pictures are fixed samples bundled with the app (`theme_pictures.rs`). Nothing is rendered
//! to show this panel. Themes from the station's own `themes` folder have no picture, so they show
//! a small drawing in their own colours.

use gpui_kit::{prelude::FluentBuilder as _, *};

use crate::{
    app::AppState,
    config::Brand,
    gfx::theme::{self, Theme},
    ui::{c, ca, col, icons::ri, muted, row, BG, BORDER, CYAN, MUTED, PANEL, PANEL_2, TEXT},
};

/// What each built-in theme is for, by group: (id, note).
const GROUPS: [(&str, &[(&str, &str)]); 3] = [
    ("Everyday", &[
        ("modern", "Deep blue with see-through panels"),
        ("classic", "Navy with a simple flat sheet"),
        ("glass", "Violet to teal, rounded glass"),
        ("minimal", "Charcoal with thin outlines"),
        ("light", "Pale blue for bright rooms"),
        ("high_contrast", "Black and yellow, easiest to read"),
    ]),
    ("Seasons", &[
        ("winter", "Icy blue"),
        ("spring", "Fresh green with blossom pink"),
        ("summer", "Ocean blue with sunshine yellow"),
        ("fall", "Warm browns and pumpkin"),
    ]),
    ("Weather", &[
        ("severe", "Dark red for severe coverage"),
        ("tropical", "Teal and coral for hurricane season"),
    ]),
];

/// The three sample graphics drawn for each theme. (Not an alert: those look the same in every one.)
pub const SAMPLES: [&str; 3] = ["week", "now", "tonight"];

#[derive(Clone, Debug)]
pub enum ThemeEvent {
    /// A theme id, or "" for the station's own colours.
    Pick(String),
    Close,
    /// Fill Graphics Studio, or go back beside the graphic.
    Resize,
}

impl EventEmitter<ThemeEvent> for ThemeBrowser {}

pub struct ThemeBrowser {
    app: Entity<AppState>,
    open: bool,
    big: bool,
    /// The theme in use at the last look: the panel redraws when this changes, not with the app.
    current: String,
    /// Themes saved in the station's themes folder, read when the panel opens.
    saved: Vec<Theme>,
    _subscriptions: Vec<Subscription>,
}

impl ThemeBrowser {
    pub fn new(app: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![cx.observe(&app, |this, app, cx| {
            if this.open && app.read(cx).settings.graphics_theme != this.current {
                this.current = app.read(cx).settings.graphics_theme.clone();
                cx.notify();
            }
        })];
        Self { app, open: false, big: false, current: String::new(), saved: Vec::new(), _subscriptions: subscriptions }
    }

    pub fn set_open(&mut self, open: bool, big: bool, cx: &mut Context<Self>) {
        if open && !self.open {
            self.current = self.app.read(cx).settings.graphics_theme.clone();
            self.saved = theme::load_dir(&theme::themes_dir());
        }
        self.open = open;
        self.big = big;
        cx.notify();
    }

    fn tile(&self, id: &str, name: &str, note: &str, picture: AnyElement, extra: Option<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
        let on = self.current == id;
        let pick = id.to_string();
        col()
            .id(SharedString::from(format!("theme-{id}")))
            .w(px(if self.big { 330. } else { 190. }))
            .flex_shrink_0()
            .rounded(px(8.))
            .overflow_hidden()
            .cursor_pointer()
            .bg(c(PANEL_2))
            .border_1()
            .border_color(if on { ca(CYAN, 1.0) } else { ca(BORDER, 1.0) })
            .hover(|s| s.border_color(ca(CYAN, 0.75)))
            .child(
                div().relative().w_full().h(px(if self.big { 186. } else { 107. })).bg(c(BG)).child(picture).when(on, |d| {
                    d.child(div().absolute().top(px(6.)).left(px(6.)).px(px(7.)).py(px(1.)).rounded(px(4.)).bg(c(CYAN)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(c(0xFFFFFF)).child("On"))
                }),
            )
            .children(extra)
            .child(
                col()
                    .px(px(9.))
                    .pt(px(6.))
                    .pb(px(8.))
                    .gap(px(3.))
                    .child(div().text_size(px(13.)).text_color(if on { c(CYAN) } else { c(TEXT) }).truncate().child(name.to_string()))
                    .child(div().text_size(px(11.)).line_height(px(14.)).text_color(c(MUTED)).line_clamp(2).child(note.to_string())),
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ThemeEvent::Pick(pick.clone()))))
            .into_any_element()
    }

    /// A built-in theme: its sample pictures, one beside the graphic and all three when expanded.
    fn built_in(&self, id: &str, name: &str, note: &str, cx: &mut Context<Self>) -> AnyElement {
        let pic = |sample: &str| img(SharedString::from(format!("themes/{id}-{sample}.jpg"))).w_full().h_full().object_fit(ObjectFit::Cover);
        let extra = self.big.then(|| {
            row()
                .w_full()
                .gap(px(2.))
                .pt(px(2.))
                .children(SAMPLES[1..].iter().map(|s| div().flex_1().h(px(92.)).child(pic(s))).collect::<Vec<_>>())
                .into_any_element()
        });
        self.tile(id, name, note, pic(SAMPLES[0]).into_any_element(), extra, cx)
    }
}

fn paint(value: &str, brand: &Brand) -> Hsla {
    let v = crate::gfx::parse_color(value, brand).to_color_u8();
    ca(u32::from_be_bytes([0, v.red(), v.green(), v.blue()]), v.alpha() as f32 / 255.0)
}

/// A small drawing of a graphic in a theme's colours, for themes without a picture.
fn drawing(t: &Theme, brand: &Brand) -> AnyElement {
    let b = t.brand(brand, false);
    let tok = |name: &str, other: &str| paint(t.token(name).unwrap_or(other), &b);
    let bg = linear_gradient(t.background.angle, linear_color_stop(paint(&t.background.from, &b), 0.), linear_color_stop(paint(&t.background.to, &b), 1.));
    let (panel, primary, text) = (paint(&b.panel, &b), paint(&b.primary, &b), paint(&b.text, &b));
    col()
        .size_full()
        .bg(bg)
        .child(div().mt(relative(0.04)).mx(relative(0.05)).h(relative(0.14)).bg(tok("header_from", "#FFFFFF")))
        .child(
            row().flex_1().w_full().px(relative(0.05)).py(relative(0.05)).gap(px(4.)).children((0..4).map(|_| {
                col()
                    .flex_1()
                    .h_full()
                    .items_center()
                    .justify_center()
                    .gap(px(7.))
                    .rounded(px(3.))
                    .bg(panel)
                    .border_1()
                    .border_color(tok("panel_edge", "rgba(255,255,255,0.2)"))
                    .child(div().w(relative(0.5)).h(px(5.)).bg(primary))
                    .child(div().w(relative(0.4)).h(px(12.)).bg(text))
            }).collect::<Vec<_>>()),
        )
        .child(div().w_full().h(relative(0.08)).bg(tok("footer_from", "#0A1526")))
        .into_any_element()
}

impl Render for ThemeBrowser {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let brand = self.app.read(cx).settings.brand.clone();
        let heading = |title: &'static str| div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(title);
        let saved = self.saved.clone();
        let built_in = theme::builtin();

        let mut yours = vec![self.tile("", "Station colors", "No theme: your own brand colors", drawing(&Theme::default(), &brand), None, cx)];
        for t in saved.iter() {
            yours.push(self.tile(&t.id, &t.name, "From your themes folder", drawing(t, &brand), None, cx));
        }
        let mut sections = vec![col().gap(px(8.)).child(heading("Your station")).child(row().items_start().flex_wrap().gap(px(8.)).children(yours))];
        for (title, list) in GROUPS {
            let tiles = list
                .iter()
                // A file with a built-in theme's id replaces it, and shows under Your station.
                .filter(|(id, _)| !saved.iter().any(|t| t.id == *id))
                .filter_map(|(id, note)| built_in.iter().find(|t| t.id == *id).map(|t| (t.name.clone(), *id, *note)))
                .map(|(name, id, note)| self.built_in(id, &name, note, cx))
                .collect::<Vec<_>>();
            if !tiles.is_empty() {
                sections.push(col().gap(px(8.)).child(heading(title)).child(row().items_start().flex_wrap().gap(px(8.)).children(tiles)));
            }
        }

        let tool = |id: &'static str, icon: &'static str, text: &'static str, tone: u32| {
            row()
                .id(id)
                .flex_shrink_0()
                .gap(px(5.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(c(TEXT))
                .border_1()
                .border_color(c(BORDER))
                .hover(|s| s.bg(c(PANEL_2)))
                .child(ri(icon, 14., tone))
                .when(!text.is_empty(), |d| d.child(text))
        };
        let big = self.big;
        col()
            .size_full()
            .bg(c(PANEL))
            .child(
                col()
                    .flex_shrink_0()
                    .px(px(12.))
                    .py(px(10.))
                    .gap(px(6.))
                    .border_b_1()
                    .border_color(c(BORDER))
                    .child(
                        row()
                            .gap(px(6.))
                            .child(div().flex_1().min_w_0().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).truncate().child("Themes"))
                            .child(tool("themes-size", if big { "layout-left-line" } else { "layout-grid-line" }, if big { "Beside the graphic" } else { "Expand" }, CYAN).on_click(cx.listener(|_, _, _, cx| cx.emit(ThemeEvent::Resize))))
                            .child(tool("themes-close", "close-line", "", MUTED).on_click(cx.listener(|_, _, _, cx| cx.emit(ThemeEvent::Close)))),
                    )
                    .child(muted("A theme changes all your graphics at once. Alert, radar and legend colors stay the same.")),
            )
            .child(col().id("theme-tiles").flex_1().min_h_0().overflow_y_scroll().px(px(12.)).py(px(12.)).gap(px(16.)).children(sections))
    }
}

#[cfg(test)]
#[path = "theme_pictures_make.rs"]
mod make;

#[cfg(test)]
mod tests {
    // By name: the UI library's own `test` macro would come in with a wildcard.
    use super::{theme, GROUPS, SAMPLES};

    #[test]
    fn every_built_in_theme_has_one_tile_and_its_pictures() {
        let mut shown: Vec<&str> = GROUPS.iter().flat_map(|(_, list)| list.iter().map(|(id, _)| *id)).collect();
        let mut built_in: Vec<String> = theme::builtin().into_iter().map(|t| t.id).collect();
        shown.sort();
        built_in.sort();
        assert_eq!(shown, built_in);
        for id in shown {
            for s in SAMPLES {
                assert!(crate::ui::theme_pictures::get(&format!("{id}-{s}")).is_some(), "no picture {id}-{s}: run `cargo test make_theme_pictures -- --ignored`");
            }
        }
    }
}
