//! Media: import images (logos, photos, backgrounds) and browse exports/recordings.

use gpui_kit::{
    component::input::{Input, InputState},
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    app::{AppState, ToastKind},
    config::LibraryPaths,
    library::{self, human_size, MediaKind, IMAGE_EXTS},
    ui::{badge, button_primary, button_small, c, ca, chip, col, heading, label, muted, row, BG, BORDER, CYAN, MUTED, PANEL, PANEL_2, TEXT},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Library,
    /// The music catalog (bundled CC0 tracks) and imported music.
    Music,
    BrandKit,
    Exports,
}

pub struct MediaView {
    app: Entity<AppState>,
    tab: Tab,
    music: Entity<crate::ui::music_browser::MusicBrowser>,
    /// Media file whose license notes are open.
    selected: Option<String>,
    /// Source, license, credit, license end date.
    meta_inputs: Vec<Entity<InputState>>,
    _subscriptions: Vec<Subscription>,
}

impl MediaView {
    /// CWXB-252: the top bar's Exports button lands here with the list fresh.
    pub fn show_exports(&mut self, cx: &mut Context<Self>) {
        self.tab = Tab::Exports;
        self.app.update(cx, |s, _| s.exports = crate::library::list_exports());
        cx.notify();
    }

    pub fn new(app: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![cx.observe(&app, |_, _, cx| cx.notify())];
        let meta_inputs = ["Source (where it came from)", "License (e.g. Licensed, CC BY 4.0, Station-owned)", "Credit line to show", "License ends (YYYY-MM-DD, blank = never)"]
            .into_iter()
            .map(|p| cx.new(|cx| InputState::new(window, cx).placeholder(p)))
            .collect();
        let music = cx.new(|cx| crate::ui::music_browser::MusicBrowser::new(false, window, cx));
        Self {
            app,
            tab: Tab::Library,
            music,
            selected: None,
            meta_inputs,
            _subscriptions: subscriptions,
        }
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let pick = cx.background_executor().spawn(async move {
            rfd::FileDialog::new()
                .set_title("Import images into OpenWX Broadcasting")
                .add_filter("Images", library::IMPORT_EXTS)
                .pick_files()
        });
        cx.spawn(async move |this, cx| {
            let files = pick.await;
            let Some(files) = files else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.app.update(cx, |s, cx| {
                    match library::import_media(&files) {
                        Ok(names) => s.toast(ToastKind::Success, format!("Imported {} file(s)", names.len())),
                        Err(e) => s.toast(ToastKind::Error, format!("Import failed: {e}")),
                    }
                    s.media = library::list_media();
                    cx.notify();
                });
            });
        })
        .detach();
    }
}

/// Brand kit roles a kit image can take.
#[derive(Clone, Copy, PartialEq, Eq)]
enum KitRole {
    Horizontal,
    Stacked,
    Emblem,
}

impl KitRole {
    fn label(self) -> &'static str {
        match self {
            Self::Horizontal => "Horizontal logo",
            Self::Stacked => "Stacked logo",
            Self::Emblem => "Emblem",
        }
    }
    fn slot(self, brand: &mut crate::config::Brand) -> &mut Option<String> {
        match self {
            Self::Horizontal => &mut brand.logo_media,
            Self::Stacked => &mut brand.logo_stacked_media,
            Self::Emblem => &mut brand.emblem_media,
        }
    }
}

impl MediaView {
    /// Import a brand kit (.zip, or a folder) into Media > Brand kit, replacing the previous kit.
    fn import_kit(&mut self, folder: bool, cx: &mut Context<Self>) {
        let pick = cx.background_executor().spawn(async move {
            let dialog = rfd::FileDialog::new().set_title("Import a brand kit");
            if folder { dialog.pick_folder() } else { dialog.add_filter("Brand kit (.zip)", &["zip"]).pick_file() }
        });
        cx.spawn(async move |this, cx| {
            let Some(path) = pick.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.app.update(cx, |s, cx| {
                    let mut settings = s.settings.clone();
                    let prefer = settings.station_name.clone();
                    match crate::brandkit::import(&path, &mut settings.brand, &prefer) {
                        Ok(kit) => {
                            settings.logo_on_graphics = true;
                            s.apply_settings(settings);
                            let mut found = Vec::new();
                            if kit.horizontal.is_some() { found.push("horizontal logo"); }
                            if kit.stacked.is_some() { found.push("stacked logo"); }
                            if kit.emblem.is_some() { found.push("emblem"); }
                            let colors = if kit.colors.is_empty() { String::new() } else { format!(", {} colours", kit.colors.len()) };
                            s.toast(ToastKind::Success, format!("Brand kit imported: {} image(s); {}{colors}", kit.files, if found.is_empty() { "pick its logos below".to_string() } else { found.join(", ") }));
                        }
                        Err(e) => s.toast(ToastKind::Error, format!("Brand kit import failed: {e}")),
                    }
                    cx.notify();
                });
                this.tab = Tab::BrandKit;
                cx.notify();
            });
        })
        .detach();
    }

    /// Media > Brand kit: the kit's images with their roles, and its colours. Kit files can't be
    /// deleted here; importing a new kit replaces the whole kit.
    fn brand_kit_panel(&mut self, kit: &[crate::brandkit::KitImage], brand: &crate::config::Brand, cx: &mut Context<Self>) -> impl IntoElement {
        let roles = [KitRole::Horizontal, KitRole::Stacked, KitRole::Emblem];
        let cards = kit
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let mut b = brand.clone();
                let current: Vec<KitRole> = roles.iter().copied().filter(|r| r.slot(&mut b).as_deref() == Some(item.name.as_str())).collect();
                let file = item.name.trim_start_matches(crate::brandkit::KIT_DIR).trim_start_matches('/').to_string();
                col()
                    .id(("kit", i))
                    .w(px(240.))
                    .rounded(px(8.))
                    .overflow_hidden()
                    .bg(c(PANEL_2))
                    .border_1()
                    .border_color(if current.is_empty() { c(BORDER) } else { c(CYAN) })
                    .child(
                        div().w_full().h(px(130.)).flex_shrink_0().overflow_hidden().bg(c(0x0A0D14)).flex().items_center().justify_center()
                            .child(img(item.path.as_path()).size_full().object_fit(ObjectFit::Contain)),
                    )
                    .child(
                        col().p(px(8.)).gap(px(6.))
                            .child(div().text_size(px(12.)).text_color(c(TEXT)).truncate().child(file))
                            .child(row().flex_wrap().gap(px(6.)).child(muted(human_size(item.bytes))).children(current.iter().map(|r| badge(r.label().to_uppercase(), CYAN))))
                            .child(row().flex_wrap().gap(px(6.)).children(roles.iter().copied().enumerate().map(|(j, role)| {
                                let on = current.contains(&role);
                                let name = item.name.clone();
                                button_small(("kit-role", i * 3 + j), if on { format!("Clear {}", role.label().to_lowercase()) } else { format!("Use as {}", role.label().to_lowercase()) })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let name = name.clone();
                                        this.app.update(cx, |s, cx| {
                                            let mut settings = s.settings.clone();
                                            *role.slot(&mut settings.brand) = if on { None } else { Some(name) };
                                            s.apply_settings(settings);
                                            cx.notify();
                                        });
                                    }))
                            }))),
                    )
            })
            .collect::<Vec<_>>();
        let swatches = brand.kit_colors.iter().map(|(name, hex)| {
            row().gap(px(8.)).items_center().px(px(10.)).py(px(6.)).rounded(px(6.)).bg(c(PANEL_2)).border_1().border_color(c(BORDER))
                .child(div().w(px(22.)).h(px(22.)).rounded(px(4.)).border_1().border_color(c(BORDER)).bg(crate::ui::hex_color(hex)))
                .child(col().child(div().text_size(px(12.)).text_color(c(TEXT)).child(name.clone())).child(muted(format!("{hex}  •  $kit.{name}"))))
        }).collect::<Vec<_>>();
        let kit_dir = crate::brandkit::kit_dir();
        col()
            .p(px(20.))
            .gap(px(12.))
            .child(
                row().gap(px(8.)).items_center()
                    .child(heading("Brand kit: your logos and colours for graphics"))
                    .child(div().flex_1())
                    .child(button_small("kit-folder-open", "Open folder").on_click(move |_, _, _| {
                        let _ = open::that(&kit_dir);
                    }))
                    .child(button_small("kit-import-folder", "Import kit folder…").on_click(cx.listener(|this, _, _, cx| this.import_kit(true, cx))))
                    .child(button_primary("kit-import-zip", "Import brand kit (.zip)…").on_click(cx.listener(|this, _, _, cx| this.import_kit(false, cx)))),
            )
            .child(muted("Graphics show the station logo in place of the station name (wide boxes take the horizontal logo, others the stacked one), and blocks behind it take the kit's dark colour. The app's own look never changes. Importing again replaces the whole kit."))
            .when(!swatches.is_empty(), |d| d.child(label("Colours (use in any graphic layer as $kit.<name>)")).child(row().flex_wrap().gap(px(8.)).children(swatches)))
            .when(kit.is_empty(), |d| {
                d.child(col().py(px(40.)).items_center().gap(px(6.)).child(label("No brand kit yet")).child(muted("Import your brand kit .zip (or its folder). Logos named horizontal, stacked and emblem, and a colors.json, are picked up automatically.")))
            })
            .child(row().flex_wrap().gap(px(14.)).children(cards))
    }
}

impl Render for MediaView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.app.read(cx);
        let media = state.media.clone();
        let exports = state.exports.clone();
        let logo = state.settings.brand.logo_media.clone();
        let sponsor = state.settings.sponsor_logo_media.clone();
        let presenter = state.settings.presenter_photo_media.clone();
        let paths = LibraryPaths::get();
        let all_meta = crate::collections::load_meta();
        let graphics = state.graphics.clone();
        let selected = self.selected.clone();
        let kit = crate::brandkit::list();
        let brand = state.settings.brand.clone();
        let imported_music: Vec<(String, std::path::PathBuf)> = media.iter().filter(|m| library::is_audio(&m.path)).map(|m| (m.name.clone(), m.path.clone())).collect();

        let media_cards = media
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let name = item.name.clone();
                let is_logo = logo.as_deref() == Some(name.as_str());
                let logo_name = name.clone();
                let is_sponsor = sponsor.as_deref() == Some(name.as_str());
                let sponsor_name = name.clone();
                let is_presenter = presenter.as_deref() == Some(name.as_str());
                let presenter_name = name.clone();
                let delete_name = name.clone();
                let select_name = name.clone();
                let used = crate::collections::used_by(&name, &graphics).len();
                let meta = all_meta.get(&name).cloned();
                let expired = meta.as_ref().map(crate::collections::expired).unwrap_or(false);
                col()
                    .id(("media", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let meta = crate::collections::load_meta().get(&select_name).cloned().unwrap_or_default();
                        let values = [meta.source, meta.license, meta.credit, meta.expires];
                        for (input, v) in this.meta_inputs.clone().iter().zip(values) {
                            input.update(cx, |s, cx| s.set_value(v, window, cx));
                        }
                        this.selected = Some(select_name.clone());
                        cx.notify();
                    }))
                    .w(px(220.))
                    .rounded(px(8.))
                    .overflow_hidden()
                    .bg(c(PANEL_2))
                    .border_1()
                    .border_color(if is_logo { c(CYAN) } else { c(BORDER) })
                    .child(
                        div()
                            .w_full()
                            .h(px(124.))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .bg(c(0x0A0D14))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(item.kind == MediaKind::Image, |d| {
                                d.child(img(item.path.as_path()).size_full().object_fit(ObjectFit::Contain))
                            })
                            .when(item.kind != MediaKind::Image, |d| d.child(muted(item.name.clone()))),
                    )
                    .child(
                        col()
                            .p(px(8.))
                            .gap(px(6.))
                            .child(div().text_size(px(12.)).text_color(c(TEXT)).truncate().child(item.name.clone()))
                            .child(
                                row()
                                    .flex_wrap()
                                    .gap(px(6.))
                                    .child(muted(human_size(item.bytes)))
                                    .child(muted(if used == 0 { "unused".to_string() } else { format!("in {used} graphic(s)") }))
                                    .when(expired, |d| d.child(badge("LICENSE ENDED", 0xE5383B)))
                                    .when(meta.as_ref().map(|m| !m.license.is_empty()).unwrap_or(false) && !expired, |d| d.child(badge("LICENSED", 0x3DD68C)))
                                    .when(is_logo, |d| d.child(badge("STATION LOGO", CYAN))),
                            )
                            .child(
                                // Wraps: "Use as sponsor logo" ran past the card edge.
                                row()
                                    .flex_wrap()
                                    .gap(px(6.))
                                    .when(item.kind == MediaKind::Image, |d| {
                                        d.child(button_small(("logo", i), if is_logo { "Clear logo" } else { "Use as logo" }).on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                let name = logo_name.clone();
                                                this.app.update(cx, |s, cx| {
                                                    let mut settings = s.settings.clone();
                                                    settings.brand.logo_media = if is_logo { None } else { Some(name) };
                                                    s.apply_settings(settings);
                                                    cx.notify();
                                                });
                                            },
                                        )))
                                    })
                                    .when(item.kind == MediaKind::Image, |d| {
                                        let name = sponsor_name.clone();
                                        d.child(button_small(("sponsor", i), if is_sponsor { "Clear sponsor logo" } else { "Use as sponsor logo" }).on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                let name = name.clone();
                                                this.app.update(cx, |s, cx| {
                                                    let mut settings = s.settings.clone();
                                                    settings.sponsor_logo_media = if is_sponsor { None } else { Some(name) };
                                                    s.apply_settings(settings);
                                                    cx.notify();
                                                });
                                            },
                                        )))
                                    })
                                    .when(item.kind == MediaKind::Image, |d| {
                                        let name = presenter_name.clone();
                                        d.child(button_small(("presenter", i), if is_presenter { "Clear presenter photo" } else { "Use as presenter photo" }).on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                let name = name.clone();
                                                this.app.update(cx, |s, cx| {
                                                    let mut settings = s.settings.clone();
                                                    settings.presenter_photo_media = if is_presenter { None } else { Some(name) };
                                                    s.apply_settings(settings);
                                                    cx.notify();
                                                });
                                            },
                                        )))
                                    })
                                    .child(button_small(("del", i), "Delete").on_click(cx.listener(move |this, _, _, cx| {
                                        let name = delete_name.clone();
                                        this.app.update(cx, |s, cx| {
                                            if let Err(e) = library::delete_media(&name) {
                                                s.toast(ToastKind::Error, format!("Could not delete: {e}"));
                                            }
                                            s.media = library::list_media();
                                            cx.notify();
                                        });
                                    }))),
                            ),
                    )
            })
            .collect::<Vec<_>>();

        let export_rows = exports
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let path = item.path.clone();
                let reveal = item.path.clone();
                let name = item.name.clone();
                let ext = item
                    .path
                    .extension()
                    .map(|e| e.to_string_lossy().to_uppercase())
                    .unwrap_or_default();
                row()
                    .id(("export", i))
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(c(PANEL_2))
                    .child(badge(ext, if item.kind == MediaKind::Video { 0xE5383B } else { CYAN }))
                    .child(div().flex_1().text_size(px(13.)).text_color(c(TEXT)).truncate().child(item.name.clone()))
                    .child(muted(human_size(item.bytes)))
                    .child(button_small(("open", i), "Open").on_click(move |_, _, _| {
                        let _ = open::that(&path);
                    }))
                    .child(button_small(("reveal", i), "Show in folder").on_click(move |_, _, _| {
                        library::reveal(&reveal);
                    }))
                    .child(button_small(("trash", i), "Delete").on_click(cx.listener(move |this, _, _, cx| {
                        let name = name.clone();
                        this.app.update(cx, |s, cx| {
                            if let Err(e) = library::delete_export(&name) {
                                s.toast(ToastKind::Error, format!("Could not delete: {e}"));
                            }
                            s.exports = library::list_exports();
                            cx.notify();
                        });
                    })))
            })
            .collect::<Vec<_>>();

        let media_dir = paths.media.clone();
        let exports_dir = paths.exports.clone();

        col()
            .id("media-root")
            .size_full()
            .bg(c(BG))
            .overflow_y_scroll()
            .child(
                row()
                    .px(px(20.))
                    .py(px(14.))
                    .gap(px(10.))
                    .bg(c(PANEL))
                    .border_b_1()
                    .border_color(c(BORDER))
                    .child(chip("tab-lib", format!("Library ({})", media.len()), self.tab == Tab::Library).on_click(cx.listener(|this, _, _, cx| {
                        this.tab = Tab::Library;
                        cx.notify();
                    })))
                    .child(chip("tab-music", format!("Music ({})", crate::audio_catalog::tracks().len() + imported_music.len()), self.tab == Tab::Music).on_click(cx.listener(|this, _, _, cx| {
                        this.tab = Tab::Music;
                        cx.notify();
                    })))
                    .child(chip("tab-kit", format!("Brand kit ({})", kit.len()), self.tab == Tab::BrandKit).on_click(cx.listener(|this, _, _, cx| {
                        this.tab = Tab::BrandKit;
                        cx.notify();
                    })))
                    .child(chip("tab-exp", format!("Exports & recordings ({})", exports.len()), self.tab == Tab::Exports).on_click(cx.listener(|this, _, _, cx| {
                        this.tab = Tab::Exports;
                        cx.notify();
                    })))
                    .child(div().flex_1())
                    .child(button_small("refresh-media", "Refresh").on_click(cx.listener(|this, _, _, cx| {
                        this.app.update(cx, |s, cx| {
                            s.reload_library();
                            cx.notify();
                        });
                    })))
                    .child(button_small("open-folder", "Open folder").on_click(move |_, _, _| {
                        let _ = open::that(&media_dir);
                    }))
                    .child(button_primary("import", "Import images…").on_click(cx.listener(|this, _, _, cx| this.import(cx)))),
            )
            .when(self.tab == Tab::Library, |d| {
                d.child(
                    col()
                        .p(px(20.))
                        .gap(px(12.))
                        .child(heading("Images for graphics, logos and backgrounds"))
                        .when_some(selected.clone(), |d, name| {
                            let users = crate::collections::used_by(&name, &graphics);
                            d.child(
                                col()
                                    .gap(px(6.))
                                    .p(px(12.))
                                    .rounded(px(8.))
                                    .bg(c(PANEL_2))
                                    .border_1()
                                    .border_color(c(BORDER))
                                    .child(label(format!("License notes: {name}")))
                                    .child(muted(if users.is_empty() { "Not used by any graphic".to_string() } else { format!("Used by: {}", users.join(", ")) }))
                                    .children(self.meta_inputs.iter().map(|i| Input::new(i)).collect::<Vec<_>>())
                                    .child(
                                        row()
                                            .gap(px(6.))
                                            .child(button_small("meta-save", "Save license notes").on_click(cx.listener(move |this, _, _, cx| {
                                                let v: Vec<String> = this.meta_inputs.iter().map(|i| i.read(cx).value().trim().to_string()).collect();
                                                let meta = crate::collections::AssetMeta { source: v[0].clone(), license: v[1].clone(), credit: v[2].clone(), expires: v[3].clone() };
                                                let result = crate::collections::save_meta(&name, meta);
                                                this.app.update(cx, |s, cx| {
                                                    match result {
                                                        Ok(()) => s.toast(ToastKind::Success, "License notes saved"),
                                                        Err(e) => s.toast(ToastKind::Error, format!("Could not save: {e}")),
                                                    }
                                                    cx.notify();
                                                });
                                            })))
                                            .child(button_small("meta-close", "Close").on_click(cx.listener(|this, _, _, cx| {
                                                this.selected = None;
                                                cx.notify();
                                            }))),
                                    ),
                            )
                        })
                        .when(media.is_empty(), |d| {
                            d.child(
                                col()
                                    .py(px(40.))
                                    .items_center()
                                    .gap(px(6.))
                                    .child(label("No media yet"))
                                    .child(muted("Import PNG, JPG or WebP files. Use one as the station logo bug, or place them in graphics with an Image layer.")),
                            )
                        })
                        .child(row().flex_wrap().gap(px(14.)).children(media_cards)),
                )
            })
            .when(self.tab == Tab::Music, |d| {
                let playing = crate::audio_catalog::previewing().map(|(id, _)| id);
                d.child(
                    col()
                        .p(px(20.))
                        .gap(px(12.))
                        .child(heading("Music"))
                        .child(muted("The bundled CC0 music catalog: listen, star favorites, and set each track's use and season. Shows and scenes pick from the same catalog."))
                        .child(self.music.clone())
                        .child(label(format!("Your imported music ({})", imported_music.len())))
                        .when(imported_music.is_empty(), |d| d.child(muted("Music you import in Show > Music > Import tracks… appears here.")))
                        .children(imported_music.iter().enumerate().map(|(i, (name, path))| {
                            let key = format!("media:{name}");
                            let on = playing.as_deref() == Some(key.as_str());
                            let path = path.clone();
                            row()
                                .id(("imported-music", i))
                                .gap(px(10.))
                                .px(px(8.))
                                .py(px(4.))
                                .rounded(px(6.))
                                .hover(|s| s.bg(c(PANEL_2)))
                                .child(
                                    div()
                                        .id(("imported-play", i))
                                        .p(px(5.))
                                        .rounded(px(14.))
                                        .cursor_pointer()
                                        .bg(ca(CYAN, 0.14))
                                        .child(crate::ui::icons::ri(if on { "stop-line" } else { "play-line" }, 14., CYAN))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            if on {
                                                crate::audio_catalog::stop_preview();
                                            } else {
                                                crate::audio_catalog::preview_path(&key, path.clone());
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).text_color(c(TEXT)).child(name.replace('_', " ")))
                        })),
                )
            })
            .when(self.tab == Tab::BrandKit, |d| d.child(self.brand_kit_panel(&kit, &brand, cx)))
            .when(self.tab == Tab::Exports, |d| {
                d.child(
                    col()
                        .p(px(20.))
                        .gap(px(8.))
                        .child(
                            row()
                                .child(heading("PNG stills, MP4 and GIF recordings"))
                                .child(div().flex_1())
                                .child(button_small("open-exports", "Open folder").on_click(move |_, _, _| {
                                    let _ = open::that(&exports_dir);
                                })),
                        )
                        .when(exports.is_empty(), |d| d.child(muted("Nothing exported yet. Export a graphic as PNG or press REC to record Program output.")))
                        .children(export_rows),
                )
            })
            .child(div().text_color(c(MUTED)))
    }
}
