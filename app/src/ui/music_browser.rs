//! The music catalog browser, shared by Media > Music (the full library) and the
//! show's music fly-out panel (pick a soundtrack). Search, filters (category, genre, season,
//! favorites), a drawn cover per album, listen (one track at a time, on the monitor output),
//! favorites, and the operator's own category / season for any track.

use gpui_kit::{
    component::input::{Input, InputEvent, InputState},
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    audio_catalog::{self as catalog, Track, CATEGORIES, SEASONS},
    ui::{c, ca, chip, col, icons::ri, label, muted, row, AMBER, BORDER, CYAN, GREEN, MUTED, PANEL_2, TEXT},
};

/// A track was chosen in the picker (its index in `audio_catalog::tracks()`).
pub struct MusicPicked(pub usize);

impl EventEmitter<MusicPicked> for MusicBrowser {}

pub struct MusicBrowser {
    search: Entity<InputState>,
    category: Option<&'static str>,
    genre: Option<String>,
    season: Option<&'static str>,
    favorites_only: bool,
    page: usize,
    /// Picker (fly-out): compact rows and a "Use" button. Library (Media): details and editing.
    picker: bool,
    /// Library: the track whose details are open.
    open: Option<usize>,
    /// A repaint loop runs while a track is being listened to (progress, and the button resets
    /// when it ends).
    ticking: bool,
    _subscriptions: Vec<Subscription>,
}

const PAGE: usize = 40;

/// A colour per genre for the drawn covers.
fn genre_color(genre: &str) -> u32 {
    match genre {
        "Jazz" => 0xC9822B,
        "Electronic" => 0x3F7FE0,
        "Ambient" => 0x2E9C8F,
        "Chill" => 0x7A5CD6,
        "Chiptune" => 0xD64B8A,
        "Funk" => 0xD9A12B,
        "Game music" => 0x4FA34A,
        "Spooky" => 0x8B4FD1,
        "Classical" => 0xB0894F,
        "Cinematic" => 0xC0504D,
        "World" => 0xD07A2E,
        "Folk" => 0x7E9C3B,
        "Pop" => 0xE0609A,
        "Rock" => 0xB23A3A,
        "Hip-hop" => 0x5A6ACF,
        _ => 0x6B7380,
    }
}

impl MusicBrowser {
    pub fn new(picker: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search title, artist, genre, mood…"));
        let subs = vec![cx.subscribe_in(&search, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.page = 0;
                cx.notify();
            }
        })];
        Self { search, category: None, genre: None, season: None, favorites_only: false, page: 0, picker, open: None, ticking: false, _subscriptions: subs }
    }

    pub fn search_focused(&self, window: &Window, cx: &App) -> bool {
        self.search.read(cx).focus_handle(cx).is_focused(window)
    }

    fn visible(&self, cx: &App) -> Vec<(usize, &'static Track)> {
        let query = self.search.read(cx).value().trim().to_lowercase();
        catalog::tracks()
            .iter()
            .enumerate()
            .filter(|(_, t)| t.matches(&query))
            .filter(|(_, t)| self.category.is_none_or(|c| t.category_now() == c))
            .filter(|(_, t)| self.genre.as_ref().is_none_or(|g| &t.genre == g))
            .filter(|(_, t)| self.season.is_none_or(|s| t.season_now() == s))
            .filter(|(_, t)| !self.favorites_only || t.favorite())
            .collect()
    }

    fn listen(&mut self, track: &Track, cx: &mut Context<Self>) {
        if catalog::previewing().is_some_and(|(id, _)| id == track.id()) {
            catalog::stop_preview();
        } else {
            catalog::preview(track);
            if !self.ticking {
                self.ticking = true;
                cx.spawn(async move |this, cx| loop {
                    cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                    let more = this.update(cx, |this, cx| {
                        cx.notify();
                        let playing = catalog::previewing().is_some();
                        if !playing {
                            this.ticking = false;
                        }
                        playing
                    });
                    if !matches!(more, Ok(true)) {
                        break;
                    }
                })
                .detach();
            }
        }
        cx.notify();
    }

    fn cover(track: &Track, size: f32) -> Div {
        let tone = genre_color(&track.genre);
        let letters: String = track.album.split_whitespace().filter_map(|w| w.chars().find(|c| c.is_alphanumeric())).take(2).collect::<String>().to_uppercase();
        let letters = if letters.is_empty() { track.title.chars().take(1).collect::<String>().to_uppercase() } else { letters };
        div()
            .w(px(size))
            .h(px(size))
            .flex_shrink_0()
            .rounded(px(size * 0.14))
            .bg(ca(tone, 0.85))
            .border_1()
            .border_color(ca(tone, 1.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(size * 0.36))
            .font_weight(FontWeight::BOLD)
            .text_color(c(0xFFFFFF))
            .child(letters)
    }

    fn filter_row(&mut self, cx: &mut Context<Self>) -> Div {
        let mut cats = row().flex_wrap().gap(px(4.)).child(chip("mb-cat-all", "All uses", self.category.is_none()).on_click(cx.listener(|this, _, _, cx| {
            this.category = None;
            this.page = 0;
            cx.notify();
        })));
        for (i, cat) in CATEGORIES.iter().enumerate() {
            let on = self.category == Some(*cat);
            cats = cats.child(chip(("mb-cat", i), *cat, on).on_click(cx.listener(move |this, _, _, cx| {
                this.category = if on { None } else { Some(CATEGORIES[i]) };
                this.page = 0;
                cx.notify();
            })));
        }
        let mut seasons = row().flex_wrap().gap(px(4.));
        for (i, s) in SEASONS.iter().enumerate() {
            let on = self.season == Some(*s);
            seasons = seasons.child(chip(("mb-season", i), *s, on).on_click(cx.listener(move |this, _, _, cx| {
                this.season = if on { None } else { Some(SEASONS[i]) };
                this.page = 0;
                cx.notify();
            })));
        }
        let mut genres = row().flex_wrap().gap(px(4.));
        for (i, g) in catalog::genres().into_iter().enumerate() {
            let on = self.genre.as_deref() == Some(g.as_str());
            let pick = g.clone();
            genres = genres.child(chip(("mb-genre", i), g, on).on_click(cx.listener(move |this, _, _, cx| {
                this.genre = if on { None } else { Some(pick.clone()) };
                this.page = 0;
                cx.notify();
            })));
        }
        let favs = catalog::favorite_count();
        col()
            .gap(px(5.))
            .child(row().gap(px(6.)).child(div().flex_1().child(Input::new(&self.search))).child(
                chip("mb-favs", format!("Favorites ({favs})"), self.favorites_only).on_click(cx.listener(|this, _, _, cx| {
                    this.favorites_only = !this.favorites_only;
                    this.page = 0;
                    cx.notify();
                })),
            ))
            .child(cats)
            .child(genres)
            .child(seasons)
    }

    fn track_row(&mut self, index: usize, track: &'static Track, cx: &mut Context<Self>) -> Stateful<Div> {
        let playing = catalog::previewing().filter(|(id, _)| *id == track.id());
        let fav = track.favorite();
        let open = self.open == Some(index);
        let picker = self.picker;
        let details = format!(
            "{}{} · {} · {} · {}",
            track.artist,
            if track.album.is_empty() { String::new() } else { format!(" — {}", track.album) },
            track.genre,
            track.mood,
            track.length_text()
        );
        row()
            .id(("mb-track", index))
            .w_full()
            .gap(px(10.))
            .px(px(8.))
            .py(px(5.))
            .rounded(px(6.))
            .border_1()
            .border_color(if open { ca(CYAN, 0.6) } else if playing.is_some() { ca(GREEN, 0.6) } else { ca(BORDER, 0.0) })
            .when(playing.is_some(), |d| d.bg(ca(GREEN, 0.08)))
            .hover(|s| s.bg(c(PANEL_2)))
            .child(
                div()
                    .id(("mb-play", index))
                    .flex_shrink_0()
                    .p(px(5.))
                    .rounded(px(14.))
                    .cursor_pointer()
                    .bg(if playing.is_some() { ca(GREEN, 0.25) } else { ca(CYAN, 0.14) })
                    .hover(|s| s.bg(ca(CYAN, 0.3)))
                    .child(ri(if playing.is_some() { "stop-line" } else { "play-line" }, 14., if playing.is_some() { GREEN } else { CYAN }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.listen(track, cx);
                    })),
            )
            .child(Self::cover(track, if picker { 30. } else { 38. }))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .cursor_pointer()
                    .child(div().truncate().text_size(px(13.)).text_color(c(TEXT)).child(track.title.clone()))
                    .child(div().truncate().text_size(px(11.)).text_color(c(MUTED)).child(match &playing {
                        Some((_, pos)) => format!("Playing {}:{:02} of {}", *pos as u32 / 60, *pos as u32 % 60, track.length_text()),
                        None => details,
                    })),
            )
            .when(!picker, |d| {
                d.child(div().flex_shrink_0().w(px(120.)).truncate().text_size(px(11.)).text_color(c(MUTED)).child(track.category_now()))
                    .child(div().flex_shrink_0().w(px(80.)).truncate().text_size(px(11.)).text_color(c(MUTED)).child(track.season_now()))
            })
            .child(
                div()
                    .id(("mb-fav", index))
                    .flex_shrink_0()
                    .p(px(4.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|s| s.bg(ca(AMBER, 0.15)))
                    .child(ri("star-line", 15., if fav { AMBER } else { MUTED }))
                    .when(fav, |d| d.bg(ca(AMBER, 0.18)))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        catalog::toggle_favorite(&track.id());
                        cx.notify();
                    })),
            )
            .when(picker, |d| {
                d.child(
                    div()
                        .id(("mb-use", index))
                        .flex_shrink_0()
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .text_size(px(11.))
                        .text_color(c(GREEN))
                        .bg(ca(GREEN, 0.12))
                        .border_1()
                        .border_color(ca(GREEN, 0.5))
                        .hover(|s| s.bg(ca(GREEN, 0.24)))
                        .child("Use")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(MusicPicked(index));
                        })),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.picker {
                    this.open = if this.open == Some(index) { None } else { Some(index) };
                    cx.notify();
                }
            }))
    }

    /// Library: everything known about the open track, and its category / season to change.
    fn details(&mut self, track: &'static Track, cx: &mut Context<Self>) -> Div {
        let cat_now = track.category_now();
        let season_now = track.season_now();
        let mut cats = row().flex_wrap().gap(px(4.));
        for (i, cat) in CATEGORIES.iter().enumerate() {
            cats = cats.child(chip(("mb-set-cat", i), *cat, cat_now == *cat).on_click(cx.listener(move |_, _, _, cx| {
                catalog::set_category(track, CATEGORIES[i]);
                cx.notify();
            })));
        }
        let mut seasons = row().flex_wrap().gap(px(4.));
        for (i, s) in SEASONS.iter().enumerate() {
            seasons = seasons.child(chip(("mb-set-season", i), *s, season_now == *s).on_click(cx.listener(move |_, _, _, cx| {
                catalog::set_season(track, SEASONS[i]);
                cx.notify();
            })));
        }
        let fact = |k: &str, v: String| row().gap(px(8.)).child(div().w(px(90.)).text_size(px(11.)).text_color(c(MUTED)).child(k.to_string())).child(div().flex_1().min_w_0().text_size(px(12.)).text_color(c(TEXT)).child(v));
        let source = track.source.clone();
        col()
            .gap(px(8.))
            .p(px(12.))
            .rounded(px(8.))
            .bg(c(PANEL_2))
            .border_1()
            .border_color(c(BORDER))
            .child(
                row()
                    .gap(px(12.))
                    .child(Self::cover(track, 64.))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(div().text_size(px(16.)).text_color(c(TEXT)).child(track.title.clone()))
                            .child(muted(format!("{}{}", track.artist, if track.album.is_empty() { String::new() } else { format!(" — {}", track.album) })))
                            .when(!track.note.is_empty(), |d| d.child(muted(track.note.clone()))),
                    ),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(px(18.))
                    .child(col().gap(px(3.)).min_w(px(260.))
                        .child(fact("Genre", if track.style.is_empty() || track.style == track.genre { track.genre.clone() } else { format!("{} ({})", track.genre, track.style) }))
                        .child(fact("Mood", format!("{} · energy {}/3", track.mood, track.energy)))
                        .child(fact("Tempo", format!("about {} BPM", track.bpm)))
                        .child(fact("Length", track.length_text())))
                    .child(col().gap(px(3.)).min_w(px(260.))
                        .child(fact("Composer", if track.composer.is_empty() { "—".into() } else { track.composer.clone() }))
                        .child(fact("Year", if track.year == 0 { "—".into() } else { track.year.to_string() }))
                        .child(fact("License", format!("{} (no credit required)", track.license)))
                        .child(
                            row().gap(px(8.)).child(div().w(px(90.)).text_size(px(11.)).text_color(c(MUTED)).child("Source")).child(
                                div()
                                    .id("mb-source")
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(c(CYAN))
                                    .cursor_pointer()
                                    .child(source.clone())
                                    .on_click(move |_, _, _| {
                                        let _ = open::that(&source);
                                    }),
                            ),
                        )),
            )
            .child(label("Use"))
            .child(cats)
            .child(label("Season"))
            .child(seasons)
            .child(muted("Use and season start from the catalog's automatic guess; your choice is kept on this PC."))
    }
}

impl MusicBrowser {
    /// Page controls that stand out from the list: filled buttons with arrows, the page count
    /// in a clear box. Shown above and below the tracks.
    fn pager(&self, pages: usize, at: &'static str, cx: &mut Context<Self>) -> Div {
        let first = self.page == 0;
        let last = self.page + 1 >= pages;
        let button = |id: (&'static str, usize), text: &'static str, icon: &'static str, left: bool, off: bool| {
            let tone = if off { MUTED } else { 0xFFFFFF };
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(4.))
                .h(px(30.))
                .px(px(12.))
                .rounded(px(6.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(tone))
                .bg(if off { ca(PANEL_2, 1.0) } else { ca(CYAN, 0.85) })
                .border_1()
                .border_color(if off { ca(BORDER, 1.0) } else { ca(CYAN, 1.0) })
                .when(!off, |d| d.cursor_pointer().hover(|s| s.bg(ca(CYAN, 1.0))))
                .when(left, |d| d.child(ri(icon, 16., tone)).child(text))
                .when(!left, |d| d.child(text).child(ri(icon, 16., tone)))
        };
        let side = if at == "top" { 0 } else { 1 };
        row()
            .gap(px(8.))
            .items_center()
            .child(button(("mb-prev", side), "Previous", "arrow-left-s-line", true, first).on_click(cx.listener(|this, _, _, cx| {
                this.page = this.page.saturating_sub(1);
                cx.notify();
            })))
            .child(
                div()
                    .px(px(10.))
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(c(BORDER))
                    .text_size(px(13.))
                    .text_color(c(TEXT))
                    .child(format!("Page {} of {pages}", self.page + 1)),
            )
            .child(button(("mb-next", side), "Next", "arrow-right-s-line", false, last).on_click(cx.listener(move |this, _, _, cx| {
                this.page = (this.page + 1).min(pages - 1);
                cx.notify();
            })))
    }
}

impl Render for MusicBrowser {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visible = self.visible(cx);
        let total = visible.len();
        let pages = total.div_ceil(PAGE).max(1);
        self.page = self.page.min(pages - 1);
        let page: Vec<(usize, &'static Track)> = visible.into_iter().skip(self.page * PAGE).take(PAGE).collect();
        let open = self.open.and_then(|i| catalog::tracks().get(i));
        let filters = self.filter_row(cx);
        let rows: Vec<AnyElement> = page.into_iter().map(|(i, t)| self.track_row(i, t, cx).into_any_element()).collect();
        let details = (!self.picker).then_some(open).flatten().map(|t| self.details(t, cx));
        let playing = catalog::previewing().is_some();
        col()
            .w_full()
            .gap(px(8.))
            .child(filters)
            .child(
                row()
                    .gap(px(8.))
                    .child(muted(format!("{total} track{}", if total == 1 { "" } else { "s" })))
                    .child(div().flex_1())
                    .when(playing, |d| {
                        d.child(chip("mb-stop-all", "Stop listening", true).on_click(cx.listener(|_, _, _, cx| {
                            catalog::stop_preview();
                            cx.notify();
                        })))
                    })
                    .when(pages > 1, |d| d.child(self.pager(pages, "top", cx))),
            )
            .children(details)
            .when(rows.is_empty(), |d| d.child(muted("No tracks match. Clear a filter or the search.")))
            .child(col().gap(px(1.)).children(rows))
            .when(pages > 1, |d| d.child(row().child(div().flex_1()).child(self.pager(pages, "bottom", cx))))
            .child(muted("Listening plays on the monitor (alert) output set in Settings > Audio; with none set it uses the program output. One track plays at a time."))
    }
}
