//! Winter Weather Studio: make snow-total, ice and winter-storm-potential maps for any state.
//! Pick a model and window (the map fills from the model), edit the legend bands, paint
//! counties by hand, then send the graphic to Graphics Studio or straight to air.

use std::{collections::HashMap, rc::Rc, sync::Arc};

use gpui_kit::{
    component::input::{Input, InputEvent, InputState},
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    app::AppState,
    grid::GridModel,
    show::Transition,
    ui::{
        button_primary, button_small, c, chip, col, frame_view::{frame_canvas, ImageSlot}, label, muted, row, section, swatch, toggle, BG,
        BORDER, CYAN, MUTED, PANEL, PANEL_2, TEXT,
    },
    winter::{self, Band, WinterGrid, WinterKind, WinterMap},
};

/// Colours offered for legend bands: the winter ramp plus ice pinks and a few accents.
/// Winter Studio ribbon tabs (Word / Map Studio style, owner v1 review).
#[derive(Clone, Copy, PartialEq, Eq)]
enum WsTab {
    Maps,
    Area,
    Model,
    Legend,
    Paint,
    Draw,
    Display,
    Output,
}

impl WsTab {
    const ALL: [WsTab; 8] = [WsTab::Maps, WsTab::Area, WsTab::Model, WsTab::Legend, WsTab::Paint, WsTab::Draw, WsTab::Display, WsTab::Output];
    fn label(self) -> &'static str {
        match self {
            WsTab::Maps => "Maps",
            WsTab::Area => "Area & text",
            WsTab::Model => "Model",
            WsTab::Legend => "Legend",
            WsTab::Paint => "Paint",
            WsTab::Draw => "Draw",
            WsTab::Display => "On the map",
            WsTab::Output => "Output",
        }
    }
}

const PALETTE: [&str; 14] = [
    "#D6ECFF", "#A9D3FF", "#5C9EF2", "#2E62CF", "#1E3FA6", "#4B3AA6", "#B05CC8", "#F6CCF6", "#F6B8D0", "#E5679A", "#C2185B", "#FFF4A3",
    "#F2D21E", "#8C97A8",
];

const HOURS: [u32; 6] = [12, 24, 48, 72, 120, 168];

/// Models offered side by side in "Compare models" (CWXB-83 item 3).
/// The models Winter Studio reads from NOAA itself (NAM, NBM and ECMWF came from Open-Meteo,
/// which is no longer used; they would only repeat GFS).
const COMPARE: [GridModel; 5] = [GridModel::Gfs, GridModel::Nam, GridModel::Hrrr, GridModel::Nbm, GridModel::Ecmwf];

/// Ready-made zone names (the owner's reference: "Flakes possible", "Accumulation possible").
const ZONE_LABELS: [&str; 5] = ["Flakes possible", "Accumulation possible", "Heavy snow possible", "Icing possible", "Mixed precipitation"];
/// Zone colours: snow blues, ice pink, a mix purple, a highlight yellow.
const ZONE_COLORS: [&str; 5] = ["#9FD8FF", "#3F8FFF", "#E5679A", "#B05CC8", "#F2D21E"];
/// Zone shapes (CWXB-228): (winter::Zone::shape, chip text, how to draw it).
const ZONE_SHAPES: [(&str, &str, &str); 4] = [
    ("", "Area", "Outline an area by clicking around it on the map, then Finish."),
    ("box", "Box", "Click two opposite corners on the map."),
    ("circle", "Circle", "Click the centre, then the edge."),
    ("arrow", "Arrow", "Click where the arrow starts, then where it points."),
];

/// Graphics in Graphics Studio that go with a winter storm (Codex's graphic sets): the
/// alerts map, reported totals, cold maps and multi-panel timelines (CWXB-83 items 2, 6, 7, 10).
pub(crate) const RELATED: [(&str, &str); 8] = [
    ("Winter alerts map", "set_winter_alerts__state"),
    ("Snow totals reported (48 h)", "set_snow_observed__48h_state"),
    ("Snow leaderboard (48 h)", "set_snow_leaderboard__48h_state"),
    ("4-panel timeline (12 h steps)", "set_four_panel_timeline__12h_state"),
    ("Wind chill tomorrow", "set_wind_chill__tomorrow_state"),
    ("Morning lows tomorrow", "set_morning_lows__tomorrow_state"),
    ("Advisory vs warning criteria", "set_winter_criteria_compare"),
    ("Cold advisory vs warning", "set_cold_alert_compare"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Brush {
    Off,
    Band(usize),
    NoSnow,
    /// Clicks set the county to the typed amount (CWXB-230).
    Amount,
    Erase,
    /// Clicks add corners to the zone being drawn.
    Zone,
}

/// The model loop shown beside the map (CWXB-231).
struct ModelSide {
    /// Index into winter_map::MODEL_PANELS.
    pick: usize,
    /// Frame index into the model's hours for the product.
    step: usize,
    playing: bool,
    image: Option<Arc<RenderImage>>,
    slot: Rc<ImageSlot>,
    /// "Sat 7 PM · frame 3 of 12", or why there is nothing to show.
    caption: String,
    /// Bumped on every render request; a finished render for an older one is dropped.
    gen: u64,
}

/// One model in the side-by-side comparison.
struct CompareCell {
    model: GridModel,
    grid: Option<WinterGrid>,
    status: String,
    image: Option<Arc<RenderImage>>,
    slot: Rc<ImageSlot>,
}

/// Cache key: model, start, hours, kind, region (states + home area).
type GridKey = (GridModel, u32, u32, WinterKind, String);

fn grid_key(m: &WinterMap, model: GridModel) -> GridKey {
    (model, m.start, m.hours, m.kind, format!("{}|{:?}", m.state, m.focus))
}

pub struct WinterStudio {
    app: Entity<AppState>,
    map: WinterMap,
    slot: Rc<ImageSlot>,
    preview: Option<Arc<RenderImage>>,
    render_gen: u64,
    /// Split screen: a model loop beside the map (CWXB-231). None = off.
    side: Option<ModelSide>,
    dirty: bool,
    title: Entity<InputState>,
    subtitle: Entity<InputState>,
    period: Entity<InputState>,
    state_input: Entity<InputState>,
    bands: Vec<(Entity<InputState>, Entity<InputState>)>,
    band_subs: Vec<Subscription>,
    /// Inputs need refilling from `map` (done in render, which has the window).
    reload_inputs: bool,
    filling: bool,
    brush: Brush,
    loading: bool,
    status: String,
    cache: HashMap<GridKey, WinterGrid>,
    /// Side-by-side model maps while comparing (None: the normal preview).
    compare: Option<Vec<CompareCell>>,
    zone_label: Entity<InputState>,
    /// Exact amount for the Amount brush ("4.5").
    amount_input: Entity<InputState>,
    /// The last county set with the Amount brush: (name, amount), shown under the brush.
    last_amount: Option<(String, f32)>,
    zone_color: usize,
    /// Index into ZONE_SHAPES for the next zone.
    zone_shape: usize,
    /// Ribbon tab, whether its options strip is open, and the two-click map delete.
    ws_tab: WsTab,
    ws_options: bool,
    ws_confirm_delete: bool,
    /// What the last Clear took off (map id, drawn shapes, painted counties), for "Put back".
    cleared: Option<(String, Vec<winter::Zone>, std::collections::BTreeMap<String, f32>)>,
    /// The forecaster has checked the drawn zones (needed before they go into a graphic).
    zones_reviewed: bool,
    _subscriptions: Vec<Subscription>,
}

impl WinterStudio {
    pub fn new(app: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let saved = winter::all();
        let map = match saved.first().cloned() {
            Some(mut m) => {
                // Older versions started everyone on Indiana: move that map to the home state.
                if saved.len() == 1 && !m.auto_area && m.is_old_starter() {
                    m.auto_area = true;
                    let home = home_state(&app, cx).unwrap_or_default();
                    if home != m.state {
                        m.state = home;
                        m.grid = None;
                    }
                    winter::save(&m);
                }
                m
            }
            None => {
                // Empty until the county outlines are there; render then fills in the home state.
                let mut m = WinterMap::new(WinterKind::Snow, &home_state(&app, cx).unwrap_or_default());
                m.auto_area = true;
                winter::save(&m);
                m
            }
        };
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Title (e.g. Final Call Snow Totals)"));
        let subtitle = cx.new(|cx| InputState::new(window, cx).placeholder("Subtitle (optional)"));
        let period = cx.new(|cx| InputState::new(window, cx).placeholder("Legend heading (e.g. Through Friday 11/13)"));
        let state_input = cx.new(|cx| InputState::new(window, cx).placeholder("States, e.g. KS or KS, OK, MO"));
        let zone_label = cx.new(|cx| InputState::new(window, cx).placeholder("Zone label"));
        zone_label.update(cx, |s, cx| s.set_value(ZONE_LABELS[0].to_string(), window, cx));
        let amount_input = cx.new(|cx| InputState::new(window, cx).placeholder("Amount, e.g. 4.5"));
        let mut subs = vec![cx.observe(&app, |_, _, cx| cx.notify())];
        for (input, field) in [(&title, 0u8), (&subtitle, 1), (&period, 2), (&state_input, 3)] {
            subs.push(cx.subscribe_in(input, window, move |this, state, e: &InputEvent, _, cx| {
                if !matches!(e, InputEvent::Change) || this.filling {
                    return;
                }
                let v = state.read(cx).value().to_string();
                match field {
                    0 => this.map.title = v,
                    1 => this.map.subtitle = v,
                    2 => this.map.period = v,
                    _ => {
                        // One state or several ("IN, KY, IL"); ignored until it parses.
                        let Some(states) = winter::parse_states(&v) else { return };
                        if states == this.map.state {
                            return;
                        }
                        this.map.auto_area = false;
                        this.set_region(states, this.map.focus, cx);
                        return;
                    }
                }
                this.changed(cx);
            }));
        }
        let mut s = Self {
            app,
            map,
            slot: ImageSlot::new(),
            preview: None,
            render_gen: 0,
            side: None,
            dirty: true,
            title,
            subtitle,
            period,
            state_input,
            bands: Vec::new(),
            band_subs: Vec::new(),
            reload_inputs: true,
            filling: false,
            brush: Brush::Off,
            loading: false,
            status: String::new(),
            cache: HashMap::new(),
            compare: None,
            zone_label,
            amount_input,
            last_amount: None,
            zone_color: 0,
            zone_shape: 0,
            ws_tab: WsTab::Paint,
            ws_options: false,
            ws_confirm_delete: false,
            cleared: None,
            zones_reviewed: false,
            _subscriptions: subs,
        };
        if s.map.grid.is_none() {
            s.load_model(cx);
        }
        s
    }

    /// Save the map and redraw the preview.
    fn changed(&mut self, cx: &mut Context<Self>) {
        winter::save(&self.map);
        self.dirty = true;
        // The model beside the map follows a new area (states / home area) at once.
        if self.side.as_ref().is_some_and(|s| !s.playing) {
            self.render_side(cx);
        }
        cx.notify();
    }

    fn open(&mut self, map: WinterMap, cx: &mut Context<Self>) {
        self.finish_zone();
        self.ws_confirm_delete = false;
        self.map = map;
        self.brush = Brush::Off;
        self.compare = None;
        self.reload_inputs = true;
        self.status.clear();
        if self.map.grid.is_none() {
            self.load_model(cx);
        }
        self.changed(cx);
    }

    fn new_map(&mut self, kind: WinterKind, cx: &mut Context<Self>) {
        let mut m = WinterMap::new(kind, &self.map.state);
        m.model = self.map.model;
        m.focus = self.map.focus;
        m.auto_area = self.map.auto_area;
        // Keep the legend set up last time for this kind (CWXB-83 item 12).
        if let Some(bands) = winter::last_bands(kind) {
            m.bands = bands;
        }
        self.open(m, cx);
        self.load_model(cx);
    }

    /// Show other states or only the home area; painting and zones belong to the old area.
    fn set_region(&mut self, state: String, focus: Option<winter::Focus>, cx: &mut Context<Self>) {
        self.finish_zone();
        self.map.state = state;
        self.map.focus = focus;
        self.map.overrides.clear();
        self.map.grid = None;
        self.compare = None;
        self.reload_inputs = true;
        self.load_model(cx);
        self.changed(cx);
    }

    /// Keep a map whose area the app picked on the home state: once the county outlines arrive, and
    /// when the home location changes. A map with painting or drawn zones is left alone.
    fn follow_home(&mut self, cx: &mut Context<Self>) {
        if !self.map.auto_area || !self.map.overrides.is_empty() || !self.map.zones.is_empty() {
            return;
        }
        let Some(state) = home_state(&self.app, cx).filter(|s| *s != self.map.state) else { return };
        let home = self.app.read(cx).settings.home;
        let focus = self.map.focus.map(|f| winter::Focus { lon: home.lon, lat: home.lat, km: f.km });
        self.set_region(state, focus, cx);
    }

    /// The home state plus every state with a county within 150 km of home.
    fn nearby_states(&self, cx: &App) -> Option<String> {
        let home = self.app.read(cx).settings.home;
        let all = crate::map::boundaries::counties_named()?;
        let mut states: Vec<String> = home_state(&self.app, cx).into_iter().collect();
        for c in all.iter() {
            if !states.contains(&c.state) && winter::km_between(winter::county_centre(&c.rings), (home.lon, home.lat)) <= 150.0 {
                states.push(c.state.clone());
            }
        }
        (!states.is_empty()).then(|| states.join(","))
    }

    // --- Hand-drawn zones (CWXB-83 item 8) ---------------------------------------------------

    fn start_zone(&mut self, cx: &mut Context<Self>) {
        self.finish_zone();
        // New zones need a fresh check before they go on air.
        self.zones_reviewed = false;
        let label = self.zone_label.read(cx).value().trim().to_string();
        self.map.zones.push(winter::Zone { label, color: ZONE_COLORS[self.zone_color].to_string(), points: Vec::new(), open: true, shape: ZONE_SHAPES[self.zone_shape].0.to_string() });
        self.brush = Brush::Zone;
        self.changed(cx);
    }

    /// Close the zone being drawn (an area with fewer than 3 corners, or a box / circle / arrow
    /// with fewer than 2 points, is dropped).
    fn finish_zone(&mut self) {
        if let Some(z) = self.map.zones.last_mut().filter(|z| z.open) {
            z.open = false;
            if z.points.len() < z.points_needed() {
                self.map.zones.pop();
            }
            winter::save(&self.map);
            self.dirty = true;
        }
        if self.brush == Brush::Zone {
            self.brush = Brush::Off;
        }
    }

    /// Take the drawn shapes off the map, and with `painting` the painted counties too. The map's
    /// title, legend and model stay.
    fn clear_drawn(&mut self, painting: bool, cx: &mut Context<Self>) {
        self.finish_zone();
        self.brush = Brush::Off;
        let had_painting = painting && !self.map.overrides.is_empty();
        if self.map.zones.is_empty() && !had_painting {
            self.app.update(cx, |s, cx| {
                s.toast(crate::app::ToastKind::Info, "Nothing drawn on this map".to_string());
                cx.notify();
            });
            cx.notify();
            return;
        }
        self.cleared = Some((self.map.id.clone(), self.map.zones.clone(), self.map.overrides.clone()));
        self.map.zones.clear();
        if painting {
            self.map.overrides.clear();
        }
        self.zones_reviewed = false;
        self.changed(cx);
    }

    /// Undo the last Clear on this map.
    fn put_back(&mut self, cx: &mut Context<Self>) {
        let Some((_, zones, overrides)) = self.cleared.take().filter(|c| c.0 == self.map.id) else { return };
        self.finish_zone();
        // Anything drawn since stays on top.
        let newer = std::mem::replace(&mut self.map.zones, zones);
        self.map.zones.extend(newer);
        for (fips, v) in overrides {
            self.map.overrides.entry(fips).or_insert(v);
        }
        self.zones_reviewed = false;
        self.changed(cx);
    }

    // --- Model beside the map (CWXB-231) ------------------------------------------------------

    /// Turn the split-screen model on (playing) or off.
    fn toggle_side(&mut self, cx: &mut Context<Self>) {
        if self.side.take().is_some() {
            cx.notify();
            return;
        }
        // Snow maps start on NBM snowfall, ice maps on NBM ice.
        let pick = if self.map.kind == WinterKind::Ice { 1 } else { 0 };
        self.side = Some(ModelSide { pick, step: 0, playing: true, image: None, slot: ImageSlot::new(), caption: String::new(), gen: 0 });
        self.render_side(cx);
        // The loop: one frame every 0.7 s while playing; ends when the panel is closed.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
            let open = this
                .update(cx, |this, cx| {
                    let Some(side) = this.side.as_mut() else { return false };
                    if side.playing {
                        side.step += 1;
                        this.render_side(cx);
                    }
                    true
                })
                .unwrap_or(false);
            if !open {
                break;
            }
        })
        .detach();
        cx.notify();
    }

    /// Draw the current model frame for the side panel in the background.
    fn render_side(&mut self, cx: &mut Context<Self>) {
        let Some(side) = self.side.as_mut() else { return };
        side.gen += 1;
        let gen = side.gen;
        let (label, source, product) = crate::gfx::winter_map::MODEL_PANELS[side.pick.min(crate::gfx::winter_map::MODEL_PANELS.len() - 1)];
        let Some(model) = self.app.read(cx).data.models[source.index()].clone() else {
            // CWXB-247: load it here (it used to wait for Map Studio to open it first).
            side.caption = format!("{label}: loading from NOAA…");
            side.image = None;
            self.app.update(cx, |s, cx| s.ensure_model_loop(source, cx));
            cx.notify();
            return;
        };
        let hours = crate::gfx::winter_map::model_panel_hours(&model, product);
        if hours.is_empty() {
            side.caption = format!("{label}: this model run has no frames for it.");
            side.image = None;
            cx.notify();
            return;
        }
        let index = side.step % hours.len();
        let hour = hours[index];
        let count = hours.len();
        let map = self.map.clone();
        let h24 = self.app.read(cx).settings.clock_24h;
        let task = cx.background_executor().spawn(async move {
            crate::isolation::guard::draw("the Winter Studio model panel", || {
                let mut pm = tiny_skia::Pixmap::new(960, 640)?;
                let time = crate::gfx::winter_map::draw_model_panel(&mut pm, &map, &model, product, hour)?;
                let (w, h) = (pm.width(), pm.height());
                let mut px = pm.take();
                for p in px.chunks_exact_mut(4) {
                    p.swap(0, 2);
                    p[3] = 255;
                }
                let image = image::RgbaImage::from_raw(w, h, px).map(|b| Arc::new(RenderImage::new(vec![image::Frame::new(b)])))?;
                Some((image, time))
            })
            .flatten()
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                let Some(side) = this.side.as_mut().filter(|s| s.gen == gen) else { return };
                match result {
                    Some((image, time)) => {
                        let at = chrono::DateTime::from_timestamp(time, 0).map(|t| t.with_timezone(&chrono::Local));
                        let when = at.map(|t| if h24 { t.format("%a %H:%M").to_string() } else { t.format("%a %-I %p").to_string() }).unwrap_or_default();
                        side.caption = format!("{label} · {when} · frame {} of {count}", index + 1);
                        side.image = Some(image);
                    }
                    None => {
                        side.caption = format!("{label}: no data over this map's area.");
                        side.image = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // --- Model comparison (CWXB-83 item 3) ---------------------------------------------------

    /// Load the same map from each model and show them side by side.
    fn start_compare(&mut self, cx: &mut Context<Self>) {
        self.finish_zone();
        self.brush = Brush::Off;
        let now = chrono::Utc::now().timestamp();
        let mut cells = Vec::new();
        for model in COMPARE {
            let cached = self.cache.get(&grid_key(&self.map, model)).filter(|g| now - g.fetched_at < 1800).cloned();
            let status = if cached.is_some() { String::new() } else { "Loading…".into() };
            cells.push(CompareCell { model, grid: cached, status, image: None, slot: ImageSlot::new() });
        }
        for cell in cells.iter().filter(|c| c.grid.is_none()) {
            let key = grid_key(&self.map, cell.model);
            let (state, focus, kind, start, hours, model) = (self.map.state.clone(), self.map.focus, self.map.kind, self.map.start, self.map.hours, cell.model);
            cx.spawn(async move |this, cx| {
                let result = crate::net::spawn(winter::fetch(state, focus, kind, model, start, hours)).await;
                let _ = this.update(cx, |this, cx| {
                    let grid = match result {
                        Ok(Ok(g)) => Ok(g),
                        Ok(Err(e)) => Err(e.to_string()),
                        Err(e) => Err(e.to_string()),
                    };
                    if let Ok(g) = &grid {
                        this.cache.insert(key.clone(), g.clone());
                    }
                    if grid_key(&this.map, model) != key {
                        return;
                    }
                    if let Some(cell) = this.compare.as_mut().and_then(|cells| cells.iter_mut().find(|c| c.model == model)) {
                        match grid {
                            Ok(g) => {
                                cell.grid = Some(g);
                                cell.status.clear();
                            }
                            Err(e) => cell.status = format!("Not loaded: {e}"),
                        }
                    }
                    this.render_compare(cx);
                });
            })
            .detach();
        }
        self.compare = Some(cells);
        self.render_compare(cx);
    }

    /// Draw each loaded model's map (map only, the legend is shared) as a thumbnail.
    fn render_compare(&mut self, cx: &mut Context<Self>) {
        let Some(cells) = &self.compare else { return };
        let font = self.app.read(cx).settings.brand.font_display.clone();
        let jobs: Vec<(GridModel, WinterMap)> = cells
            .iter()
            .filter(|c| c.grid.is_some() && c.image.is_none())
            .map(|c| {
                let mut m = self.map.clone();
                m.grid = c.grid.clone();
                m.zones.clear();
                m.towns = m.towns.min(8);
                (c.model, m)
            })
            .collect();
        for (model, map) in jobs {
            let font = font.clone();
            let task = cx.background_executor().spawn(async move { crate::isolation::guard::draw("a Winter Studio model thumbnail", || thumbnail(&map, &font)).flatten() });
            cx.spawn(async move |this, cx| {
                let image = task.await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(cell) = this.compare.as_mut().and_then(|cells| cells.iter_mut().find(|c| c.model == model)) {
                        cell.image = image;
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Use one model's map (or the average of all loaded ones) and leave the comparison.
    fn adopt(&mut self, grid: WinterGrid, cx: &mut Context<Self>) {
        self.map.model = grid.model;
        self.map.grid = Some(grid);
        self.compare = None;
        self.status = format!("Using {}", self.map.grid.as_ref().map(|g| if g.note.is_empty() { g.model.label().to_string() } else { g.note.clone() }).unwrap_or_default());
        self.changed(cx);
    }

    /// Send the finished zones to a new Forecast Zones graphic in Graphics Studio.
    fn zones_to_graphic(&mut self, cx: &mut Context<Self>) {
        let start = chrono::Local::now() + chrono::Duration::hours(self.map.start as i64);
        let day = (start.date_naive() - chrono::Local::now().date_naive()).num_days();
        let bbox = winter::region_bbox(&self.map.state, self.map.focus);
        let Some((key, overrides)) = self.map.zones_graphic(self.zones_reviewed, day, bbox) else { return };
        self.app.update(cx, |s, cx| {
            match crate::gfx::templates::build(&key) {
                Some(mut doc) => {
                    doc.data_overrides.extend(overrides);
                    if let Some(saved) = s.save_graphic(doc) {
                        s.toast(crate::app::ToastKind::Success, format!("Created \"{}\" from your zones - it's open in Graphics", saved.name));
                        s.open_graphic(saved.id);
                    }
                }
                None => s.toast(crate::app::ToastKind::Error, "The Forecast Zones graphic is not in this version".to_string()),
            }
            cx.notify();
        });
    }

    /// Open one of the related winter graphics (Graphics Studio templates) as a new graphic.
    fn open_related(&mut self, key: &'static str, cx: &mut Context<Self>) {
        self.app.update(cx, |s, cx| {
            match crate::gfx::templates::build(key) {
                Some(doc) => {
                    if let Some(saved) = s.save_graphic(doc) {
                        s.toast(crate::app::ToastKind::Success, format!("Created \"{}\" - it's open in Graphics", saved.name));
                        s.open_graphic(saved.id);
                    }
                }
                None => s.toast(crate::app::ToastKind::Error, "That graphic is not in this version".to_string()),
            }
            cx.notify();
        });
    }

    /// Move the window's start (hours from now), retitle the legend and reload.
    fn set_start(&mut self, start: u32, cx: &mut Context<Self>) {
        if start == self.map.start {
            return;
        }
        self.map.start = start;
        self.map.period = winter::window_text(start, self.map.hours);
        self.reload_inputs = true;
        self.load_model(cx);
        self.changed(cx);
    }

    /// Quick start (CWXB-83): a new map with its window, subtitle and legend heading set.
    fn new_preset(&mut self, kind: WinterKind, hours: u32, subtitle: &str, cx: &mut Context<Self>) {
        let mut m = WinterMap::new(kind, &self.map.state);
        m.model = self.map.model;
        m.hours = hours;
        m.subtitle = subtitle.to_string();
        m.period = winter::window_text(0, hours);
        m.focus = self.map.focus;
        m.auto_area = self.map.auto_area;
        if let Some(bands) = winter::last_bands(kind) {
            m.bands = bands;
        }
        self.open(m, cx);
        self.load_model(cx);
    }

    /// Save the county list (county, value, band) as CSV in Exports and show it in its folder.
    fn export_county_csv(&mut self, cx: &mut Context<Self>) {
        let Some(counties) = crate::map::boundaries::counties_named() else {
            self.status = "County outlines are still downloading; try again in a moment.".into();
            cx.notify();
            return;
        };
        let centres: Vec<(String, String, String, (f64, f64))> = counties.iter().filter(|c| c.state == self.map.state).filter_map(|c| {
            let pts: Vec<&(f64, f64)> = c.rings.iter().flatten().collect();
            let n = pts.len() as f64;
            (n > 0.0).then(|| (c.name.clone(), c.state.clone(), c.fips.clone(), (pts.iter().map(|p| p.0).sum::<f64>() / n, pts.iter().map(|p| p.1).sum::<f64>() / n)))
        }).collect();
        let previous = (!self.map.based_on.is_empty()).then(|| winter::get(&self.map.based_on)).flatten();
        let csv = self.map.county_csv(centres.iter().map(|(n, s, f, p)| (n.as_str(), s.as_str(), f.as_str(), *p)), previous.as_ref());
        let dir = crate::config::LibraryPaths::get().exports.clone();
        let safe: String = self.map.title.chars().map(|ch| if ch.is_alphanumeric() || ch == ' ' || ch == '-' { ch } else { '_' }).collect();
        let path = dir.join(format!("{} counties {}.csv", safe.trim(), chrono::Local::now().format("%Y-%m-%d %H%M")));
        let result = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, csv));
        self.app.update(cx, |s, cx| {
            match result {
                Ok(()) => s.toast(crate::app::ToastKind::Success, format!("Saved {}", path.display())),
                Err(e) => s.toast(crate::app::ToastKind::Error, format!("Could not save the county list: {e}")),
            }
            cx.notify();
        });
    }

    /// Fill the map from the selected model and window (cached for 30 minutes per model).
    fn load_model(&mut self, cx: &mut Context<Self>) {
        if self.map.state.is_empty() {
            self.status = if crate::map::boundaries::counties_named().is_none() {
                "Waiting for county outlines to download…".into()
            } else {
                "Type a state to start".into()
            };
            cx.notify();
            return;
        }
        let key = grid_key(&self.map, self.map.model);
        let now = chrono::Utc::now().timestamp();
        if let Some(g) = self.cache.get(&key).filter(|g| now - g.fetched_at < 1800) {
            self.map.grid = Some(g.clone());
            self.status = format!("{} loaded", self.map.model.label());
            self.changed(cx);
            return;
        }
        if self.loading {
            return;
        }
        self.loading = true;
        self.status = if crate::map::boundaries::counties_named().is_none() {
            "Waiting for county outlines to download…".to_string()
        } else if self.map.model.is_noaa() {
            format!("Loading NOAA {} (about 20 seconds)…", self.map.model.label())
        } else {
            format!("Loading {}…", self.map.model.label())
        };
        cx.notify();
        let (model, start, hours, kind) = (key.0, key.1, key.2, key.3);
        let (state, focus) = (self.map.state.clone(), self.map.focus);
        cx.spawn(async move |this, cx| {
            let result = crate::net::spawn(winter::fetch(state, focus, kind, model, start, hours)).await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(Ok(grid)) => {
                        this.cache.insert(key.clone(), grid.clone());
                        // Only fill if the map still wants this model (the user may have moved on).
                        if grid_key(&this.map, this.map.model) == key {
                            this.map.grid = Some(grid);
                            this.status = format!("{} loaded {}", model.label(), chrono::Local::now().format("%-I:%M %p"));
                            this.changed(cx);
                        } else {
                            this.load_model(cx);
                        }
                    }
                    Ok(Err(e)) => this.status = format!("Model not loaded: {e}"),
                    Err(e) => this.status = format!("Model not loaded: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn fill_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload_inputs = false;
        self.filling = true;
        let m = self.map.clone();
        self.title.update(cx, |s, cx| s.set_value(m.title.clone(), window, cx));
        self.subtitle.update(cx, |s, cx| s.set_value(m.subtitle.clone(), window, cx));
        self.period.update(cx, |s, cx| s.set_value(m.period.clone(), window, cx));
        self.state_input.update(cx, |s, cx| s.set_value(winter::region_codes(&m.state), window, cx));
        self.bands.clear();
        self.band_subs.clear();
        for (i, b) in m.bands.iter().enumerate() {
            let label = cx.new(|cx| InputState::new(window, cx).placeholder("Label"));
            let min = cx.new(|cx| InputState::new(window, cx).placeholder("From"));
            label.update(cx, |s, cx| s.set_value(b.label.clone(), window, cx));
            min.update(cx, |s, cx| s.set_value(trim_num(b.min), window, cx));
            self.band_subs.push(cx.subscribe_in(&label, window, move |this, state, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::Change) && !this.filling {
                    if let Some(b) = this.map.bands.get_mut(i) {
                        b.label = state.read(cx).value().to_string();
                        this.changed(cx);
                    }
                }
            }));
            self.band_subs.push(cx.subscribe_in(&min, window, move |this, state, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::Change) && !this.filling {
                    if let (Some(b), Ok(v)) = (this.map.bands.get_mut(i), state.read(cx).value().trim().trim_end_matches('"').parse::<f32>()) {
                        b.min = v;
                        this.changed(cx);
                    }
                }
            }));
            self.bands.push((label, min));
        }
        self.filling = false;
    }

    fn rerender(&mut self, cx: &mut Context<Self>) {
        self.dirty = false;
        self.render_gen += 1;
        let gen = self.render_gen;
        let doc = crate::gfx::templates::winter_map(&self.map);
        let state = self.app.read(cx);
        let settings = state.settings.clone();
        let data = state.data.clone();
        let task = cx.background_executor().spawn(async move {
            crate::isolation::guard::draw("the Winter Studio preview", || {
                let pm = crate::program::render_graphic(&doc, &settings, &data, crate::gfx::render::SETTLED, 1280, 720, None);
                let (w, h) = (pm.width(), pm.height());
                let mut px = pm.take();
                for p in px.chunks_exact_mut(4) {
                    p.swap(0, 2);
                    p[3] = 255;
                }
                image::RgbaImage::from_raw(w, h, px).map(|b| Arc::new(RenderImage::new(vec![image::Frame::new(b)])))
            })
            .flatten()
        });
        cx.spawn(async move |this, cx| {
            let image = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.render_gen == gen {
                    this.preview = image;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A click on the preview paints the county under it with the selected brush.
    fn paint_at(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.brush == Brush::Off {
            // CWXB-247: a click with nothing picked used to do nothing at all; say what to pick.
            self.status = "Pick a band on the Paint tab (or a shape on the Draw tab), then click the map".into();
            cx.notify();
            return;
        }
        let Some((fx, fy)) = self.slot.to_frame(position) else { return };
        let (mx, my, mw, mh) = crate::gfx::templates::WINTER_MAP_RECT;
        if self.brush == Brush::Zone {
            let Some(p) = crate::gfx::winter_map::to_lonlat(&self.map, mw as f64, mh as f64, fx - mx as f64, fy - my as f64) else { return };
            if let Some(z) = self.map.zones.last_mut().filter(|z| z.open) {
                z.points.push(p);
                // A box, circle or arrow is done after its second point.
                let done = !z.shape.is_empty() && z.points.len() >= 2;
                if done {
                    self.finish_zone();
                }
                self.changed(cx);
            }
            return;
        }
        let Some(fips) = crate::gfx::winter_map::pick(&self.map, mw as f64, mh as f64, fx - mx as f64, fy - my as f64) else { return };
        match self.brush {
            Brush::Band(i) => {
                let Some(v) = band_value(&self.map, i) else { return };
                self.map.overrides.insert(fips, v);
            }
            Brush::NoSnow => {
                self.map.overrides.insert(fips, 0.0);
            }
            Brush::Amount => {
                let typed = self.amount_input.read(cx).value().to_string();
                let Some(v) = parse_amount(&typed) else {
                    self.app.update(cx, |s, cx| {
                        s.toast(crate::app::ToastKind::Info, "Type an amount first, e.g. 4.5".to_string());
                        cx.notify();
                    });
                    return;
                };
                let name = crate::map::boundaries::counties_named()
                    .and_then(|all| all.iter().find(|c| c.fips == fips).map(|c| c.name.clone()))
                    .unwrap_or_else(|| fips.clone());
                self.last_amount = Some((name, v));
                self.map.overrides.insert(fips, v);
            }
            Brush::Erase => {
                self.map.overrides.remove(&fips);
            }
            Brush::Off | Brush::Zone => {}
        }
        self.changed(cx);
    }

    fn take_to_air(&mut self, cx: &mut Context<Self>) {
        let doc = crate::gfx::templates::winter_map(&self.map);
        self.app.update(cx, |s, cx| {
            s.take_graphic(doc, Transition::Fade);
            cx.notify();
        });
    }

    fn open_in_graphics(&mut self, cx: &mut Context<Self>) {
        let doc = crate::gfx::templates::winter_map(&self.map);
        self.app.update(cx, |s, cx| {
            if let Some(saved) = s.save_graphic(doc) {
                s.open_graphic(saved.id);
            }
            cx.notify();
        });
    }
}

/// A 640 x 430 picture of just the map (no header or legend) for the model comparison.
fn thumbnail(map: &WinterMap, font: &str) -> Option<Arc<RenderImage>> {
    let (w, h) = (640u32, 430u32);
    let mut pm = tiny_skia::Pixmap::new(w, h)?;
    pm.fill(tiny_skia::Color::from_rgba8(8, 16, 32, 255));
    let mut glyphs = crate::gfx::text::GlyphCache::default();
    crate::gfx::winter_map::draw_map(&mut pm, &mut glyphs, tiny_skia::Transform::identity(), None, w as f32, h as f32, map, 1.0, font);
    let mut px = pm.take();
    for p in px.chunks_exact_mut(4) {
        p.swap(0, 2);
        p[3] = 255;
    }
    image::RgbaImage::from_raw(w, h, px).map(|b| Arc::new(RenderImage::new(vec![image::Frame::new(b)])))
}

/// The value a painted county gets for band `i`: halfway to the next band up (the top band
/// gets its own threshold plus a little).
/// A typed county amount: "4.5", "4.5\"", "4.5 in", "4-6" (the middle, 5) (CWXB-230).
fn parse_amount(text: &str) -> Option<f32> {
    let t = text.trim().trim_end_matches(|c: char| c == '"' || c.is_alphabetic() || c.is_whitespace()).trim();
    if t.is_empty() {
        return None;
    }
    let v = match t.split_once('-').filter(|(a, _)| !a.trim().is_empty()) {
        Some((a, b)) => (a.trim().parse::<f32>().ok()? + b.trim().trim_end_matches('"').parse::<f32>().ok()?) / 2.0,
        None => t.parse::<f32>().ok()?,
    };
    (v.is_finite() && (0.0..=200.0).contains(&v)).then_some(v)
}

fn band_value(map: &WinterMap, i: usize) -> Option<f32> {
    let b = map.bands.get(i)?;
    let next = map.bands.iter().map(|o| o.min).filter(|m| *m > b.min).fold(f32::MAX, f32::min);
    Some(if next == f32::MAX { b.min * 1.15 + 0.01 } else { ((b.min + next) / 2.0 * 10.0).round() / 10.0 })
}

fn trim_num(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The state the home location is in, when known.
fn home_state(app: &Entity<AppState>, cx: &App) -> Option<String> {
    let home = app.read(cx).settings.home;
    crate::map::boundaries::state_at(home.lat, home.lon)
}

impl Render for WinterStudio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_home(cx);
        if self.reload_inputs {
            self.fill_inputs(window, cx);
        }
        if self.dirty {
            self.rerender(cx);
        }
        let m = self.map.clone();
        let maps = winter::all();

        // --- Maps -----------------------------------------------------------------------
        let map_chips = maps.iter().take(12).enumerate().map(|(i, saved)| {
            let saved = saved.clone();
            let active = saved.id == m.id;
            chip(("ws-map", i), format!("{} · {}{}", saved.title, if saved.state.is_empty() { winter::region_name("") } else { winter::region_codes(&saved.state) }, if saved.based_on.is_empty() { "" } else { " (update)" }), active)
                .on_click(cx.listener(move |this, _, _, cx| this.open(saved.clone(), cx)))
        });
        let maps_section = section("Winter maps")
            .child(row().flex_wrap().gap(px(6.)).children(map_chips))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(WinterKind::ALL.iter().enumerate().map(|(i, k)| {
                        let k = *k;
                        button_small(("ws-new", i), format!("New {}", k.label().to_lowercase())).on_click(cx.listener(move |this, _, _, cx| this.new_map(k, cx)))
                    }))
                    .child(button_small("ws-update", "Make an update (keeps this one)").on_click(cx.listener(|this, _, _, cx| {
                        let update = this.map.make_update();
                        this.open(update, cx);
                    })))
                    .child(button_small("ws-del", if self.ws_confirm_delete { "Click again to delete" } else { "Delete this map" }).on_click(cx.listener(|this, _, _, cx| {
                        // CWXB-247: this one deleted at once, unlike the ribbon's Delete map.
                        if !this.ws_confirm_delete {
                            this.ws_confirm_delete = true;
                            cx.notify();
                            return;
                        }
                        this.ws_confirm_delete = false;
                        winter::delete(&this.map.id);
                        let next = winter::all().first().cloned().unwrap_or_else(|| WinterMap::new(WinterKind::Snow, &this.map.state));
                        this.open(next, cx);
                    }))),
            )
            .child(label("Quick start"))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(button_small("ws-first-call", "First call (3 days)").on_click(cx.listener(|this, _, _, cx| this.new_preset(WinterKind::Snow, 72, "First call", cx))))
                    .child(button_small("ws-final-call", "Final call (2 days)").on_click(cx.listener(|this, _, _, cx| this.new_preset(WinterKind::Snow, 48, "Final call", cx))))
                    .child(button_small("ws-ice-storm", "Ice storm").on_click(cx.listener(|this, _, _, cx| this.new_preset(WinterKind::Ice, 48, "Ice storm", cx)))),
            );

        // --- Text -------------------------------------------------------------------------
        // Area: whole states (one or several) or only the home area (CWXB-83 item 9).
        let home = self.app.read(cx).settings.home;
        let focus_km = m.focus.map(|f| f.km);
        let area_chips = [(None, "Whole states"), (Some(97.0), "60 mi around home"), (Some(161.0), "100 mi around home")].into_iter().enumerate().map(|(i, (km, text))| {
            let on = match (km, focus_km) {
                (None, None) => true,
                (Some(a), Some(b)) => (a - b).abs() < 1.0,
                _ => false,
            };
            chip(("ws-area", i), text, on).on_click(cx.listener(move |this, _, _, cx| {
                let focus = km.map(|km| winter::Focus { lon: home.lon, lat: home.lat, km });
                if focus != this.map.focus {
                    let state = this.map.state.clone();
                    this.set_region(state, focus, cx);
                }
            }))
        });
        let text_section = section(format!("{} · {}", m.kind.label(), m.area_name()))
            .child(label("States"))
            .child(Input::new(&self.state_input))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(area_chips)
                    .child(button_small("ws-nearby", "Add nearby states").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(states) = this.nearby_states(cx) {
                            let focus = this.map.focus;
                            this.map.auto_area = false;
                            this.set_region(states, focus, cx);
                        }
                    }))),
            )
            .child(label("Title"))
            .child(Input::new(&self.title))
            .child(label("Subtitle"))
            .child(Input::new(&self.subtitle))
            .child(label("Legend heading"))
            .child(Input::new(&self.period));

        // --- Model ------------------------------------------------------------------------
        let model_chips = GridModel::ALL.iter().enumerate().map(|(i, g)| {
            let g = *g;
            chip(("ws-model", i), g.label(), m.model == g).on_click(cx.listener(move |this, _, _, cx| {
                this.map.model = g;
                // CWXB-247: a shorter-range model (HRRR reaches 48 hours) used to fail with "model
                // not loaded" on a longer window; fit the window inside its reach instead.
                let reach = g.max_hours();
                if this.map.start + this.map.hours > reach {
                    this.map.start = this.map.start.min(reach.saturating_sub(12));
                    this.map.hours = HOURS.iter().copied().filter(|h| this.map.start + h <= reach).max().unwrap_or(12);
                    this.map.period = winter::window_text(this.map.start, this.map.hours);
                    this.reload_inputs = true;
                    this.status = format!("{} reaches {reach} hours: the window now fits inside it", g.label());
                }
                this.load_model(cx);
                this.changed(cx);
            }))
        });
        let hour_chips = HOURS.iter().enumerate().map(|(i, h)| {
            let h = *h;
            let reach = m.model.max_hours();
            chip(("ws-hours", i), if h < 48 { format!("{h} h") } else { format!("{} days", h / 24) }, m.hours == h)
                .when(h > reach, |d| d.opacity(0.4))
                .on_click(cx.listener(move |this, _, _, cx| {
                    // CWXB-247: a window past the model's reach used to load anyway and fail
                    // ("model not loaded"); say why instead.
                    let reach = this.map.model.max_hours();
                    if this.map.start + h > reach {
                        this.status = format!("{} reaches {reach} hours: pick a shorter window, an earlier start, or a longer-range model", this.map.model.label());
                        cx.notify();
                        return;
                    }
                    this.map.hours = h;
                    this.map.period = winter::window_text(this.map.start, h);
                    this.reload_inputs = true;
                    this.load_model(cx);
                    this.changed(cx);
                }))
        });
        // When the window starts (CWXB-83): "Tonight", "Tomorrow"… are the next such times.
        let start_chips = winter::start_choices().into_iter().enumerate().map(|(i, (text, start))| {
            // The chip for the current start: same label as when it was picked, within an hour.
            let on = if start == 0 { m.start == 0 } else { m.start.abs_diff(start) <= 1 && m.start != 0 };
            chip(("ws-start", i), text, on).on_click(cx.listener(move |this, _, _, cx| {
                // CWXB-247: keep the window inside the model's reach (shorten it if needed).
                let reach = this.map.model.max_hours();
                if start >= reach {
                    this.status = format!("{} doesn't reach that far ({reach} hours)", this.map.model.label());
                    cx.notify();
                    return;
                }
                if start + this.map.hours > reach {
                    this.map.hours = HOURS.iter().copied().filter(|h| start + h <= reach).max().unwrap_or(reach - start);
                }
                this.map.start = start;
                this.map.period = winter::window_text(start, this.map.hours);
                this.reload_inputs = true;
                this.load_model(cx);
                this.changed(cx);
            }))
        });
        let model_section = section("Forecast model")
            .child(row().flex_wrap().gap(px(6.)).children(model_chips))
            .child(label("Starts"))
            .child(row().flex_wrap().gap(px(6.)).children(start_chips))
            // Step through a storm one window at a time (Tonight → Tomorrow → Tomorrow night…).
            .child(
                row()
                    .gap(px(6.))
                    .child(crate::ui::button_icon("ws-prev-period", "arrow-left-s-line", "Previous period", crate::ui::Btn::Small).when(m.start == 0, |d| d.opacity(0.4)).on_click(cx.listener(|this, _, _, cx| {
                        let next = this.map.start.saturating_sub(this.map.hours);
                        this.set_start(next, cx);
                    })))
                    .child(button_small("ws-next-period", "").child("Next period").child(crate::ui::icons::ri("arrow-right-s-line", 13., TEXT)).when(m.start + 2 * m.hours > m.model.max_hours(), |d| d.opacity(0.4)).on_click(cx.listener(|this, _, _, cx| {
                        let next = this.map.start + this.map.hours;
                        if next + this.map.hours <= this.map.model.max_hours() {
                            this.set_start(next, cx);
                        }
                    }))),
            )
            .child(label("Window"))
            .child(row().flex_wrap().gap(px(6.)).children(hour_chips))
            .child(muted(format!("{} reaches {} hours. {}", m.model.label(), m.model.max_hours(), m.model.about())))
            .child(
                row()
                    .gap(px(8.))
                    .child(button_small("ws-reload", if self.loading { "Loading…" } else { "Reload model" }).on_click(cx.listener(|this, _, _, cx| {
                        this.cache.clear();
                        this.load_model(cx);
                    })))
                    .child(button_small("ws-compare", if self.compare.is_some() { "Close comparison" } else { "Compare models" }).on_click(cx.listener(|this, _, _, cx| {
                        if this.compare.is_some() {
                            this.compare = None;
                            cx.notify();
                        } else {
                            this.start_compare(cx);
                        }
                    }))),
            )
            .child(div().text_size(px(12.)).text_color(c(MUTED)).child(self.status.clone()));

        // --- Legend -----------------------------------------------------------------------
        let band_rows = m.bands.iter().enumerate().map(|(i, b)| {
            let inputs = self.bands.get(i).cloned();
            let color = b.color.clone();
            row()
                .id(("ws-band", i))
                .gap(px(6.))
                .child(swatch(("ws-band-color", i), &color, false).on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(b) = this.map.bands.get_mut(i) {
                        let at = PALETTE.iter().position(|p| p.eq_ignore_ascii_case(&b.color)).map(|p| (p + 1) % PALETTE.len()).unwrap_or(0);
                        b.color = PALETTE[at].to_string();
                        this.changed(cx);
                    }
                })))
                .when_some(inputs, |r, (l, v)| r.child(div().flex_1().min_w_0().child(Input::new(&l))).child(div().w(px(64.)).child(Input::new(&v))))
                .child(crate::ui::button_icon(("ws-band-del", i), "close-line", "", crate::ui::Btn::Small).on_click(cx.listener(move |this, _, _, cx| {
                    if this.map.bands.len() > 1 {
                        this.map.bands.remove(i);
                        this.reload_inputs = true;
                        this.changed(cx);
                    }
                })))
        });
        let legend_section = section("Legend (top band first)")
            .child(muted("Colour: click the swatch. Second box: the amount where the band starts."))
            .children(band_rows)
            .child(
                row()
                    .gap(px(6.))
                    .child(button_small("ws-band-add", "Add band").on_click(cx.listener(|this, _, _, cx| {
                        let low = this.map.bands.last().map(|b| b.min).unwrap_or(1.0);
                        this.map.bands.push(Band { label: "New band".into(), color: "#D6ECFF".into(), min: (low / 2.0 * 10.0).round() / 10.0 });
                        this.reload_inputs = true;
                        this.changed(cx);
                    })))
                    .child(button_small("ws-band-sort", "Sort by amount").on_click(cx.listener(|this, _, _, cx| {
                        this.map.sort_bands();
                        this.reload_inputs = true;
                        this.changed(cx);
                    })))
                    .child(button_small("ws-band-reset", "Reset legend").on_click(cx.listener(|this, _, _, cx| {
                        this.map.bands = this.map.kind.default_bands();
                        this.reload_inputs = true;
                        this.changed(cx);
                    }))),
            );

        // --- Paint ------------------------------------------------------------------------
        let brush = self.brush;
        let brushes = m.bands.iter().enumerate().map(|(i, b)| {
            chip(("ws-brush", i), b.label.clone(), brush == Brush::Band(i)).on_click(cx.listener(move |this, _, _, cx| {
                this.brush = if this.brush == Brush::Band(i) { Brush::Off } else { Brush::Band(i) };
                cx.notify();
            }))
        });
        let paint_section = section("Paint counties")
            .child(muted("Pick a band (or type an exact amount), then click counties on the preview. Painted counties override the model."))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(brushes)
                    .child(chip("ws-brush-none", "None", brush == Brush::NoSnow).on_click(cx.listener(|this, _, _, cx| {
                        this.brush = if this.brush == Brush::NoSnow { Brush::Off } else { Brush::NoSnow };
                        cx.notify();
                    })))
                    .child(chip("ws-brush-erase", "Back to model", brush == Brush::Erase).on_click(cx.listener(|this, _, _, cx| {
                        this.brush = if this.brush == Brush::Erase { Brush::Off } else { Brush::Erase };
                        cx.notify();
                    }))),
            )
            // Exact amounts per county (CWXB-230): type it, then click counties.
            .child(
                row()
                    .gap(px(6.))
                    .items_center()
                    .child(div().w(px(150.)).child(Input::new(&self.amount_input)))
                    .child(chip("ws-brush-amount", "Set this amount", brush == Brush::Amount).on_click(cx.listener(|this, _, _, cx| {
                        this.brush = if this.brush == Brush::Amount { Brush::Off } else { Brush::Amount };
                        cx.notify();
                    }))),
            )
            .when_some(self.last_amount.clone().filter(|_| brush == Brush::Amount), |s, (name, v)| s.child(muted(format!("{name}: {}", trim_num(v)))))
            .child(
                row()
                    .gap(px(6.))
                    .child(muted(format!("{} counties painted", m.overrides.len())))
                    .child(button_small("ws-clear-paint", "Clear painting").on_click(cx.listener(|this, _, _, cx| {
                        // CWXB-247: undoable with Put back, like Clear map.
                        if this.map.overrides.is_empty() {
                            return;
                        }
                        this.cleared = Some((this.map.id.clone(), Vec::new(), this.map.overrides.clone()));
                        this.map.overrides.clear();
                        this.changed(cx);
                    }))),
            );

        // --- Hand-drawn zones (CWXB-83 item 8) ------------------------------------------------
        let drawing = brush == Brush::Zone;
        let label_chips = ZONE_LABELS.iter().enumerate().map(|(i, text)| {
            let text = *text;
            chip(("ws-zone-label", i), text, false).on_click(cx.listener(move |this, _, window, cx| {
                this.zone_label.update(cx, |s, cx| s.set_value(text.to_string(), window, cx));
                // Renaming the zone being drawn too.
                if let Some(z) = this.map.zones.last_mut().filter(|z| z.open) {
                    z.label = text.to_string();
                    this.changed(cx);
                }
                cx.notify();
            }))
        });
        let color_chips = ZONE_COLORS.iter().enumerate().map(|(i, col)| {
            swatch(("ws-zone-color", i), col, self.zone_color == i).on_click(cx.listener(move |this, _, _, cx| {
                this.zone_color = i;
                if let Some(z) = this.map.zones.last_mut().filter(|z| z.open) {
                    z.color = ZONE_COLORS[i].to_string();
                    this.changed(cx);
                }
                cx.notify();
            }))
        });
        let zone_rows = m.zones.iter().enumerate().filter(|(_, z)| !z.open).map(|(i, z)| {
            row()
                .gap(px(6.))
                .items_center()
                .child(div().size(px(14.)).rounded(px(3.)).bg(crate::ui::hex_color(&z.color)))
                .child(div().flex_1().min_w_0().text_size(px(13.)).text_color(c(TEXT)).child(if z.label.trim().is_empty() { "(no label)".to_string() } else { z.label.clone() }))
                .child(crate::ui::button_icon(("ws-zone-del", i), "close-line", "", crate::ui::Btn::Small).on_click(cx.listener(move |this, _, _, cx| {
                    if i < this.map.zones.len() {
                        this.map.zones.remove(i);
                        this.changed(cx);
                    }
                })))
        });
        let points = m.zones.last().filter(|z| z.open).map(|z| z.points.len()).unwrap_or(0);
        let needed = m.zones.last().filter(|z| z.open).map(|z| z.points_needed()).unwrap_or(3);
        let shape_now = self.zone_shape.min(ZONE_SHAPES.len() - 1);
        let shape_chips = ZONE_SHAPES.iter().enumerate().map(|(i, (_, text, _))| {
            chip(("ws-zone-shape", i), *text, shape_now == i).on_click(cx.listener(move |this, _, _, cx| {
                this.zone_shape = i;
                // Switching shape while drawing starts that shape over.
                if this.map.zones.last().is_some_and(|z| z.open) {
                    this.map.zones.pop();
                    this.start_zone(cx);
                }
                cx.notify();
            }))
        });
        let zones_section = section("Draw zones")
            .child(muted(format!("{} Drawn zones sit on top of the colours.", ZONE_SHAPES[shape_now].2)))
            .child(row().gap(px(6.)).child(label("Shape")).children(shape_chips))
            .child(row().flex_wrap().gap(px(6.)).children(label_chips))
            .child(Input::new(&self.zone_label))
            .child(row().gap(px(6.)).child(label("Colour")).children(color_chips))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(6.))
                    .when(!drawing, |r| {
                        let start = match ZONE_SHAPES[shape_now].0 { "box" => "Draw a box", "circle" => "Draw a circle", "arrow" => "Draw an arrow", _ => "Draw a zone" };
                        r.child(button_small("ws-zone-start", start).on_click(cx.listener(|this, _, _, cx| this.start_zone(cx))))
                    })
                    .when(drawing, |r| {
                        r.child(button_primary("ws-zone-finish", if points >= needed { "Finish zone" } else { "Cancel" }).on_click(cx.listener(|this, _, _, cx| {
                            this.finish_zone();
                            cx.notify();
                        })))
                        .child(button_small("ws-zone-undo", "Undo last point").when(points == 0, |d| d.opacity(0.4)).on_click(cx.listener(|this, _, _, cx| {
                            if let Some(z) = this.map.zones.last_mut().filter(|z| z.open) {
                                z.points.pop();
                                this.changed(cx);
                            }
                        })))
                    }),
            )
            .children(zone_rows)
            .when(m.zones.iter().any(|z| !z.open), |s| {
                let reviewed = self.zones_reviewed;
                s.child(toggle("ws-zones-reviewed", "I've checked these zones for air", reviewed).on_click(cx.listener(|this, _, _, cx| {
                    this.zones_reviewed = !this.zones_reviewed;
                    cx.notify();
                })))
                .child(button_small("ws-zones-graphic", "Make a Forecast Zones graphic").when(!reviewed, |d| d.opacity(0.4)).on_click(cx.listener(|this, _, _, cx| {
                    if this.zones_reviewed {
                        this.zones_to_graphic(cx);
                    } else {
                        this.app.update(cx, |s, cx| {
                            s.toast(crate::app::ToastKind::Info, "Check the zones first, then tick \"I've checked these zones for air\"".to_string());
                            cx.notify();
                        });
                    }
                })))
            });

        // --- Related graphics (Graphics Studio) -----------------------------------------------
        let related_section = section("More winter graphics")
            .child(muted("Opens a new graphic in Graphics Studio: alerts, reported totals, cold and timeline maps."))
            .child(row().flex_wrap().gap(px(6.)).children(RELATED.iter().enumerate().map(|(i, (text, key))| {
                let key = *key;
                button_small(("ws-related", i), *text).on_click(cx.listener(move |this, _, _, cx| this.open_related(key, cx)))
            })));

        // --- Display ----------------------------------------------------------------------
        let modern = crate::gfx::look::normalize(&m.look) == "modern";
        let display_section = section("On the map")
            .child(row().gap(px(6.)).child(label("Look")).children([("modern", "Modern"), ("classic", "Classic")].into_iter().enumerate().map(|(i, (key, name))| {
                chip(("ws-look", i), name, (key == "modern") == modern).on_click(cx.listener(move |this, _, _, cx| {
                    this.map.look = key.to_string();
                    this.changed(cx);
                }))
            })))
            .child(toggle("ws-smooth", "Smooth model contours (off: whole counties)", m.smooth).on_click(cx.listener(|this, _, _, cx| {
                this.map.smooth = !this.map.smooth;
                this.changed(cx);
            })))
            .child(toggle("ws-blips", "Town totals", m.blips).on_click(cx.listener(|this, _, _, cx| {
                this.map.blips = !this.map.blips;
                this.changed(cx);
            })))
            .child(toggle("ws-blip-bands", "Town placards show the band name instead of the number", m.blip_bands).on_click(cx.listener(|this, _, _, cx| {
                this.map.blip_bands = !this.map.blip_bands;
                this.changed(cx);
            })))
            .child(row().gap(px(6.)).child(label("Towns")).children([6u32, 10, 14, 20].iter().enumerate().map(|(i, n)| {
                let n = *n;
                chip(("ws-towns", i), n.to_string(), m.towns == n).on_click(cx.listener(move |this, _, _, cx| {
                    this.map.towns = n;
                    this.changed(cx);
                }))
            })));

        let painting = self.brush != Brush::Off;
        // Model comparison: thumbnails in a grid, click one to use it.
        let compare_view = self.compare.as_ref().map(|cells| {
            let loaded: Vec<WinterGrid> = cells.iter().filter_map(|c| c.grid.clone()).collect();
            let thumbs = cells.iter().enumerate().map(|(i, cell)| {
                let grid = cell.grid.clone();
                let reach = cell.model.max_hours();
                let note = if !cell.status.is_empty() {
                    cell.status.clone()
                } else if m.start + m.hours > reach {
                    format!("Reaches {reach} h: shorter window")
                } else {
                    "Click to use this model".to_string()
                };
                col()
                    .id(("ws-cmp", i))
                    .w(px(330.))
                    .gap(px(4.))
                    .p(px(6.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(c(BORDER))
                    .bg(c(PANEL))
                    .when(grid.is_some(), |d| d.cursor_pointer().hover(|s| s.border_color(c(TEXT))))
                    .child(div().text_size(px(14.)).text_color(c(TEXT)).child(cell.model.label()))
                    .child(div().w_full().h(px(212.)).child(frame_canvas(cell.image.clone(), cell.slot.clone()).size_full()))
                    .child(div().text_size(px(12.)).text_color(c(MUTED)).child(note))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(g) = grid.clone() {
                            this.adopt(g, cx);
                        }
                    }))
            });
            col()
                .flex_1()
                .min_h_0()
                .p(px(16.))
                .gap(px(10.))
                .id("ws-compare-view")
                .overflow_y_scroll()
                .child(
                    row()
                        .gap(px(8.))
                        .items_center()
                        .child(div().flex_1().text_size(px(13.)).text_color(c(TEXT)).child(format!("{} models, same window and legend. Each is read from NOAA or its maker's own files; one that can't cover this area shows NOAA GFS and says so.", cells.len())))
                        .child(button_small("ws-cmp-avg", format!("Use the average of {} loaded", loaded.len())).when(loaded.len() < 2, |d| d.opacity(0.4)).on_click(cx.listener(move |this, _, _, cx| {
                            let refs: Vec<&WinterGrid> = loaded.iter().collect();
                            if refs.len() >= 2 {
                                if let Some(avg) = WinterGrid::average(&refs) {
                                    this.adopt(avg, cx);
                                }
                            }
                        }))),
                )
                .child(row().flex_wrap().gap(px(10.)).children(thumbs))
        });
        // Word-style ribbon (owner, v1 review: Winter Studio's long left list was the problem):
        // tabs over grouped icon buttons, like Map Studio. Tabs with text boxes (titles, legend
        // bands, zone labels…) also open an options strip under the ribbon, instead of a sidebar.
        let (toolbar, options) = {
            use crate::ui::map_studio::ribbon::{group, rbig, rbig_tone, rcheck, stack};
            let tab = self.ws_tab;
            let tabs = WsTab::ALL.into_iter().map(|t| {
                let on = t == tab;
                div()
                    .id(SharedString::from(format!("ws-tab-{}", t.label())))
                    .px(px(14.))
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_size(px(13.))
                    .border_b_2()
                    .when(on, |d| d.text_color(c(CYAN)).border_color(c(CYAN)))
                    .when(!on, |d| d.text_color(c(MUTED)).border_color(transparent_black()).hover(|s| s.text_color(c(TEXT))))
                    .child(t.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // CWXB-247: a half-done "Delete map" never stays armed for a later click.
                        this.ws_confirm_delete = false;
                        if this.ws_tab == t {
                            // Clicking the open tab again shows or hides its options strip.
                            this.ws_options = !this.ws_options;
                        } else {
                            this.ws_tab = t;
                            this.ws_options = true;
                        }
                        cx.notify();
                    }))
            }).collect::<Vec<_>>();
            let brush_now = self.brush;
            let toggle_brush = |b: Brush| move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                this.finish_zone();
                this.brush = if this.brush == b { Brush::Off } else { b };
                cx.notify();
            };
            let groups: Vec<AnyElement> = match tab {
                WsTab::Maps => vec![
                    group("New map", div().flex().gap(px(2.)).children(WinterKind::ALL.iter().enumerate().map(|(i, k)| {
                        let k = *k;
                        rbig(("ws-rb-new", i), "file-add-line", format!("New {}", k.label().to_lowercase()), false).on_click(cx.listener(move |this, _, _, cx| this.new_map(k, cx)))
                    }))).into_any_element(),
                    group("Quick start", div().flex().gap(px(2.))
                        .child(rbig("ws-rb-first", "snowy-line", "First call (3 days)", false).on_click(cx.listener(|this, _, _, cx| this.new_preset(WinterKind::Snow, 72, "First call", cx))))
                        .child(rbig("ws-rb-final", "snowy-line", "Final call (2 days)", false).on_click(cx.listener(|this, _, _, cx| this.new_preset(WinterKind::Snow, 48, "Final call", cx))))
                        .child(rbig("ws-rb-ice", "hail-line", "Ice storm", false).on_click(cx.listener(|this, _, _, cx| this.new_preset(WinterKind::Ice, 48, "Ice storm", cx))))).into_any_element(),
                    group("This map", div().flex().gap(px(2.))
                        .child(rbig_tone("ws-rb-clear-map", "eraser-line", "Clear map", crate::ui::RED).on_click(cx.listener(|this, _, _, cx| this.clear_drawn(true, cx))))
                        .when(self.cleared.as_ref().is_some_and(|c| c.0 == m.id), |d| d.child(rbig("ws-rb-put-back-map", "arrow-go-back-line", "Put back", false).on_click(cx.listener(|this, _, _, cx| this.put_back(cx)))))
                        .child(rbig("ws-rb-update", "restart-line", "Make an update", false).on_click(cx.listener(|this, _, _, cx| {
                            let update = this.map.make_update();
                            this.open(update, cx);
                        })))
                        .child(rbig_tone("ws-rb-delete", "close-line", if self.ws_confirm_delete { "Click again to delete" } else { "Delete map" }, crate::ui::RED).on_click(cx.listener(|this, _, _, cx| {
                            if !this.ws_confirm_delete {
                                this.ws_confirm_delete = true;
                                cx.notify();
                                return;
                            }
                            this.ws_confirm_delete = false;
                            winter::delete(&this.map.id);
                            let next = winter::all().first().cloned().unwrap_or_else(|| WinterMap::new(WinterKind::Snow, &this.map.state));
                            this.open(next, cx);
                        })))).into_any_element(),
                ],
                WsTab::Area => {
                    let focus_km = m.focus.map(|f| f.km);
                    vec![group("Area", div().flex().gap(px(2.)).children([(None, "Whole states", "map-2-line"), (Some(97.0), "60 mi around home", "focus-3-line"), (Some(161.0), "100 mi around home", "focus-3-line")].into_iter().enumerate().map(|(i, (km, text, icon))| {
                        let on = match (km, focus_km) {
                            (None, None) => true,
                            (Some(a), Some(b)) => (a - b).abs() < 1.0,
                            _ => false,
                        };
                        rbig(("ws-rb-area", i), icon, text, on).on_click(cx.listener(move |this, _, _, cx| {
                            let home = this.app.read(cx).settings.home;
                            let focus = km.map(|km| winter::Focus { lon: home.lon, lat: home.lat, km });
                            if focus != this.map.focus {
                                let state = this.map.state.clone();
                                this.set_region(state, focus, cx);
                            }
                        }))
                    })).child(rbig("ws-rb-nearby", "add-line", "Add nearby states", false).on_click(cx.listener(|this, _, _, cx| {
                        if let Some(states) = this.nearby_states(cx) {
                            let focus = this.map.focus;
                            this.map.auto_area = false;
                            this.set_region(states, focus, cx);
                        }
                    })))).into_any_element()]
                }
                WsTab::Model => vec![
                    group("Load", div().flex().gap(px(2.))
                        .child(rbig("ws-rb-reload", "refresh-line", if self.loading { "Loading…" } else { "Reload model" }, self.loading).on_click(cx.listener(|this, _, _, cx| {
                            this.cache.clear();
                            this.load_model(cx);
                        })))).into_any_element(),
                    group("Period", div().flex().gap(px(2.))
                        .child(rbig("ws-rb-prev", "arrow-left-s-line", "Previous period", false).when(m.start == 0, |d| d.opacity(0.4)).on_click(cx.listener(|this, _, _, cx| {
                            let next = this.map.start.saturating_sub(this.map.hours);
                            this.set_start(next, cx);
                        })))
                        .child(rbig("ws-rb-next", "arrow-right-s-line", "Next period", false).when(m.start + 2 * m.hours > m.model.max_hours(), |d| d.opacity(0.4)).on_click(cx.listener(|this, _, _, cx| {
                            let next = this.map.start + this.map.hours;
                            if next + this.map.hours <= this.map.model.max_hours() {
                                this.set_start(next, cx);
                            }
                        })))).into_any_element(),
                    group("Models", div().flex().gap(px(2.))
                        .child(rbig("ws-rb-compare", "layout-grid-line", "Compare models", self.compare.is_some()).on_click(cx.listener(|this, _, _, cx| {
                            if this.compare.is_some() {
                                this.compare = None;
                                cx.notify();
                            } else {
                                this.start_compare(cx);
                            }
                        })))
                        .child(rbig("ws-rb-side", "layout-column-line", "Model beside the map", self.side.is_some()).on_click(cx.listener(|this, _, _, cx| this.toggle_side(cx))))).into_any_element(),
                ],
                WsTab::Legend => vec![group("Bands", div().flex().gap(px(2.))
                    .child(rbig("ws-rb-band-add", "add-line", "Add band", false).on_click(cx.listener(|this, _, _, cx| {
                        let low = this.map.bands.last().map(|b| b.min).unwrap_or(1.0);
                        this.map.bands.push(Band { label: "New band".into(), color: "#D6ECFF".into(), min: (low / 2.0 * 10.0).round() / 10.0 });
                        this.reload_inputs = true;
                        this.ws_options = true;
                        this.changed(cx);
                    })))
                    .child(rbig("ws-rb-band-sort", "list-check", "Sort by amount", false).on_click(cx.listener(|this, _, _, cx| {
                        this.map.sort_bands();
                        this.reload_inputs = true;
                        this.changed(cx);
                    })))
                    .child(rbig("ws-rb-band-reset", "restart-line", "Reset legend", false).on_click(cx.listener(|this, _, _, cx| {
                        this.map.bands = this.map.kind.default_bands();
                        this.reload_inputs = true;
                        this.changed(cx);
                    })))).into_any_element()],
                WsTab::Paint => {
                    let mut paint = div().flex().gap(px(2.));
                    for (i, band) in m.bands.iter().enumerate() {
                        paint = paint.child(rbig(("ws-rb-band", i), "brush-line", band.label.clone(), brush_now == Brush::Band(i)).on_click(cx.listener(toggle_brush(Brush::Band(i)))));
                    }
                    vec![
                        group("Paint counties", paint
                            .child(rbig("ws-rb-none", "close-line", "None", brush_now == Brush::NoSnow).on_click(cx.listener(toggle_brush(Brush::NoSnow))))
                            .child(rbig("ws-rb-amount", "pencil-line", "Exact amount", brush_now == Brush::Amount).on_click(cx.listener(move |this, _, _, cx| {
                                this.finish_zone();
                                this.brush = if this.brush == Brush::Amount { Brush::Off } else { Brush::Amount };
                                this.ws_options = true;
                                cx.notify();
                            })))
                            .child(rbig("ws-rb-erase", "arrow-go-back-line", "Back to model", brush_now == Brush::Erase).on_click(cx.listener(toggle_brush(Brush::Erase))))).into_any_element(),
                        group("Painted", div().flex().gap(px(2.))
                            .child(rbig("ws-rb-clear-paint", "eraser-line", format!("Clear painting ({})", m.overrides.len()), false).when(m.overrides.is_empty(), |d| d.opacity(0.4)).on_click(cx.listener(|this, _, _, cx| {
                                // CWXB-247: same as Clear map, so Put back can undo it.
                                if this.map.overrides.is_empty() {
                                    return;
                                }
                                this.cleared = Some((this.map.id.clone(), Vec::new(), this.map.overrides.clone()));
                                this.map.overrides.clear();
                                this.changed(cx);
                            })))
                            .when(self.cleared.as_ref().is_some_and(|c| c.0 == m.id), |d| d.child(rbig("ws-rb-put-back-paint", "arrow-go-back-line", "Put back", false).on_click(cx.listener(|this, _, _, cx| this.put_back(cx)))))).into_any_element(),
                    ]
                }
                WsTab::Draw => {
                    let drawing_shape = (brush_now == Brush::Zone).then_some(self.zone_shape);
                    let shape_icons = ["shape-2-line", "shape-line", "checkbox-blank-circle-line", "arrow-right-up-line"];
                    let open_points = m.zones.last().filter(|z| z.open).map(|z| (z.points.len(), z.points_needed()));
                    let mut v = vec![group("Shapes", div().flex().gap(px(2.)).children(ZONE_SHAPES.iter().enumerate().map(|(i, (_, label, _))| {
                        rbig(("ws-rb-shape", i), shape_icons[i], *label, drawing_shape == Some(i)).on_click(cx.listener(move |this, _, _, cx| {
                            if this.brush == Brush::Zone && this.zone_shape == i {
                                // A second click on the active shape stops drawing.
                                this.finish_zone();
                            } else {
                                this.zone_shape = i;
                                this.start_zone(cx);
                            }
                            cx.notify();
                        }))
                    }))).into_any_element()];
                    if let Some((points, needed)) = open_points {
                        v.push(group("Drawing", div().flex().gap(px(2.))
                            .child(rbig("ws-rb-finish", "checkbox-blank-circle-line", if points >= needed { "Finish" } else { "Cancel" }, points >= needed).on_click(cx.listener(|this, _, _, cx| {
                                this.finish_zone();
                                cx.notify();
                            })))
                            .child(rbig("ws-rb-undo", "arrow-go-back-line", "Undo last point", false).when(points == 0, |d| d.opacity(0.4)).on_click(cx.listener(|this, _, _, cx| {
                                if let Some(z) = this.map.zones.last_mut().filter(|z| z.open) {
                                    z.points.pop();
                                    this.changed(cx);
                                }
                            })))).into_any_element());
                    }
                    let finished = m.zones.iter().filter(|z| !z.open).count();
                    v.push(group("Drawn", div().flex().gap(px(2.))
                        .child(rbig("ws-rb-zone-last", "arrow-go-back-line", "Remove last shape", false).when(finished == 0, |d| d.opacity(0.4)).on_click(cx.listener(|this, _, _, cx| {
                            this.finish_zone();
                            this.map.zones.pop();
                            this.changed(cx);
                        })))
                        .child(rbig_tone("ws-rb-zone-clear", "eraser-line", format!("Clear drawings ({finished})"), crate::ui::RED).when(m.zones.is_empty(), |d| d.opacity(0.4)).on_click(cx.listener(|this, _, _, cx| this.clear_drawn(false, cx))))
                        .when(self.cleared.as_ref().is_some_and(|c| c.0 == m.id), |d| d.child(rbig("ws-rb-put-back", "arrow-go-back-line", "Put back", false).on_click(cx.listener(|this, _, _, cx| this.put_back(cx)))))).into_any_element());
                    v
                }
                WsTab::Display => {
                    let modern = crate::gfx::look::normalize(&m.look) == "modern";
                    vec![
                        group("Look", div().flex().gap(px(2.)).children([("modern", "Modern"), ("classic", "Classic")].into_iter().enumerate().map(|(i, (key, name))| {
                            rbig(("ws-rb-look", i), "palette-line", name, (key == "modern") == modern).on_click(cx.listener(move |this, _, _, cx| {
                                this.map.look = key.to_string();
                                this.changed(cx);
                            }))
                        }))).into_any_element(),
                        group("Show", stack()
                            .child(rcheck("ws-rb-smooth", "Smooth model contours", m.smooth).on_click(cx.listener(|this, _, _, cx| {
                                this.map.smooth = !this.map.smooth;
                                this.changed(cx);
                            })))
                            .child(rcheck("ws-rb-blips", "Town totals", m.blips).on_click(cx.listener(|this, _, _, cx| {
                                this.map.blips = !this.map.blips;
                                this.changed(cx);
                            })))
                            .child(rcheck("ws-rb-blip-bands", "Band names on towns", m.blip_bands).on_click(cx.listener(|this, _, _, cx| {
                                this.map.blip_bands = !this.map.blip_bands;
                                this.changed(cx);
                            })))).into_any_element(),
                        group("Towns", div().flex().gap(px(2.)).children([6u32, 10, 14, 20].into_iter().enumerate().map(|(i, n)| {
                            rbig(("ws-rb-towns", i), "map-pin-2-line", format!("{n} towns"), m.towns == n).on_click(cx.listener(move |this, _, _, cx| {
                                this.map.towns = n;
                                this.changed(cx);
                            }))
                        }))).into_any_element(),
                    ]
                }
                WsTab::Output => vec![
                    group("Send", div().flex().gap(px(2.))
                        .child(rbig_tone("ws-air", "broadcast-line", "Take to air", crate::ui::RED).on_click(cx.listener(|this, _, _, cx| this.take_to_air(cx))))
                        .child(rbig_tone("ws-open-gfx", "palette-line", "Open in Graphics Studio", crate::ui::GREEN).on_click(cx.listener(|this, _, _, cx| this.open_in_graphics(cx))))
                        .child(rbig("ws-csv", "download-2-line", "County list (CSV)", false).on_click(cx.listener(|this, _, _, cx| this.export_county_csv(cx))))).into_any_element(),
                    group("More winter graphics", div().flex().gap(px(2.))
                        .child(rbig("ws-rb-related", "gallery-line", "More graphics ▾", self.ws_options).on_click(cx.listener(|this, _, _, cx| {
                            this.ws_options = !this.ws_options;
                            cx.notify();
                        })))).into_any_element(),
                ],
            };
            // The options strip for this tab: the text boxes and lists that don't fit on buttons.
            let options: Option<AnyElement> = if !self.ws_options {
                None
            } else {
                match tab {
                    WsTab::Maps => Some(maps_section.into_any_element()),
                    WsTab::Area => Some(text_section.into_any_element()),
                    WsTab::Model => Some(model_section.into_any_element()),
                    WsTab::Legend => Some(legend_section.into_any_element()),
                    WsTab::Paint => Some(paint_section.into_any_element()),
                    WsTab::Draw => Some(zones_section.into_any_element()),
                    WsTab::Display => None,
                    WsTab::Output => Some(related_section.into_any_element()),
                }
            };
            let bar = col()
                .w_full()
                .flex_shrink_0()
                .child(div().flex().items_end().w_full().px(px(6.)).bg(c(BG)).border_b_1().border_color(c(BORDER)).children(tabs))
                .child(div().id("ws-ribbon").flex().flex_wrap().w_full().pt(px(2.)).bg(c(PANEL)).border_b_1().border_color(c(BORDER)).children(groups));
            (bar, options)
        };
        // CWXB-250: the tab's options (text boxes, lists) sit in a side panel on the right instead
        // of a strip under the toolbar, so the toolbar stays for navigation and the preview keeps
        // its full height.
        // Same side panel as Graphics Studio: a heading that says what it edits and a Hide button
        // that folds it to a thin strip.
        let tab_name = self.ws_tab.label();
        let has_options = !matches!(self.ws_tab, WsTab::Display);
        let options_panel = match options {
            Some(o) => Some(
                div()
                    .id("ws-options")
                    .w(px(340.))
                    .flex_shrink_0()
                    .h_full()
                    .overflow_y_scroll()
                    .bg(c(PANEL))
                    .border_l_1()
                    .border_color(c(BORDER))
                    .child(
                        row()
                            .justify_between()
                            .px(px(12.))
                            .py(px(9.))
                            .border_b_1()
                            .border_color(c(BORDER))
                            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(format!("{tab_name} options")))
                            .child(
                                div().id("ws-side-hide").flex().items_center().gap(px(2.)).cursor_pointer().text_size(px(11.)).text_color(c(MUTED)).hover(|s| s.text_color(c(TEXT)))
                                    .child("Hide")
                                    .child(crate::ui::icons::ri("arrow-right-s-line", 13., MUTED))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ws_options = false;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(o)
                    .into_any_element(),
            ),
            None if has_options => Some(
                div()
                    .id("ws-side-strip")
                    .flex()
                    .flex_col()
                    .w(px(30.))
                    .flex_shrink_0()
                    .h_full()
                    .items_center()
                    .pt(px(10.))
                    .gap(px(8.))
                    .bg(c(PANEL))
                    .border_l_1()
                    .border_color(c(BORDER))
                    .cursor_pointer()
                    .hover(|s| s.bg(c(PANEL_2)))
                    .child(crate::ui::icons::ri("arrow-left-s-line", 16., TEXT))
                    .child(crate::ui::icons::ri("settings-3-line", 15., MUTED))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ws_options = true;
                        cx.notify();
                    }))
                    .into_any_element(),
            ),
            None => None,
        };
        let stage = col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(c(BG))
            .child(
                row()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(c(BORDER))
                    .child(div().flex_1().text_size(px(13.)).text_color(c(TEXT)).child(if self.brush == Brush::Zone {
                        format!("Drawing: {}", ZONE_SHAPES[self.zone_shape.min(ZONE_SHAPES.len() - 1)].2)
                    } else if painting {
                        "Painting: click counties on the map".to_string()
                    } else {
                        format!("{} · {}", m.title, m.source_text())
                    }))
                    // CWXB-247: loading, errors and hints used to show only inside the Model tab's
                    // options, so a failed load looked like a broken map. Shown here on every tab.
                    .when(!self.status.is_empty(), |r| r.child(div().max_w(px(520.)).text_size(px(12.)).text_color(c(MUTED)).child(self.status.clone()))),
            )
            .when_some(compare_view, |s, v| s.child(v))
            .when(self.compare.is_none(), |s| {
                let canvas = div()
                    .id("ws-canvas")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .p(px(16.))
                    .when(painting, |d| d.cursor_crosshair())
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| this.paint_at(e.position, cx)))
                    .child(frame_canvas(self.preview.clone(), self.slot.clone()).size_full());
                match &self.side {
                    None => s.child(canvas),
                    // Split screen (CWXB-231): the map on the left, the model loop on the right.
                    Some(side) => {
                        let pick_now = side.pick;
                        let picks = crate::gfx::winter_map::MODEL_PANELS.iter().enumerate().map(|(i, (label, _, _))| {
                            chip(("ws-side-pick", i), *label, pick_now == i).on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(side) = this.side.as_mut() {
                                    side.pick = i;
                                    side.step = 0;
                                }
                                this.render_side(cx);
                            }))
                        });
                        let step = |delta: i64| {
                            cx.listener(move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                                if let Some(side) = this.side.as_mut() {
                                    side.playing = false;
                                    side.step = (side.step as i64 + delta).max(0) as usize;
                                }
                                this.render_side(cx);
                            })
                        };
                        let panel = col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .p(px(16.))
                            .gap(px(8.))
                            .border_l_1()
                            .border_color(c(BORDER))
                            .child(row().flex_wrap().gap(px(6.)).children(picks))
                            .child(
                                row()
                                    .gap(px(6.))
                                    .items_center()
                                    .child(crate::ui::button_icon("ws-side-back", "skip-back-line", "", crate::ui::Btn::Small).on_click(step(-1)))
                                    .child(crate::ui::button_icon("ws-side-play", if side.playing { "pause-line" } else { "play-line" }, if side.playing { "Pause" } else { "Play" }, crate::ui::Btn::Small).on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(side) = this.side.as_mut() {
                                            side.playing = !side.playing;
                                        }
                                        cx.notify();
                                    })))
                                    .child(crate::ui::button_icon("ws-side-next", "skip-forward-line", "", crate::ui::Btn::Small).on_click(step(1)))
                                    .child(div().flex_1().min_w_0().text_size(px(12.)).text_color(c(MUTED)).child(side.caption.clone())),
                            )
                            .child(div().flex_1().min_h_0().child(frame_canvas(side.image.clone(), side.slot.clone()).size_full()));
                        s.child(row().flex_1().min_h_0().child(canvas).child(panel))
                    }
                }
            });

        col().size_full().child(toolbar).child(row().flex_1().min_h_0().w_full().items_start().child(stage).children(options_panel))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn typed_county_amounts() {
        assert_eq!(super::parse_amount("4.5"), Some(4.5));
        assert_eq!(super::parse_amount(" 4.5\" "), Some(4.5));
        assert_eq!(super::parse_amount("6 in"), Some(6.0));
        assert_eq!(super::parse_amount("4-6"), Some(5.0));
        assert_eq!(super::parse_amount("4-6\""), Some(5.0));
        assert_eq!(super::parse_amount("0"), Some(0.0));
        assert_eq!(super::parse_amount(""), None);
        assert_eq!(super::parse_amount("lots"), None);
        assert_eq!(super::parse_amount("-3"), None);
    }

    /// Every "More winter graphics" button opens a template this version has.
    #[test]
    fn related_graphics_exist() {
        for (name, key) in super::RELATED {
            assert!(crate::gfx::templates::build(key).is_some(), "{name}: {key}");
        }
    }
}
