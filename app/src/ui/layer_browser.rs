//! Map layers (CWXB-262): every map the studio can show, as picture tiles, in a panel beside the
//! map (or filling Map Studio when expanded). It replaces the Data Discovery tab.
//!
//! The ribbon is the quick way to a layer and this is the visual way: a tile does exactly what
//! the matching ribbon or menu choice does (`MapStudio::run_layer` calls the same functions).
//! Forecast maps come straight from `DataField::ALL`, radar products from `SiteProduct::ALL` and
//! so on, so a new one shows up here by itself.
//!
//! The pictures are fixed samples bundled with the app (`layer_pictures.rs`), drawn with the
//! app's own colour scales. Nothing is rendered or downloaded to show this panel.

use std::sync::OnceLock;

use gpui_kit::{
    component::input::{Input, InputEvent, InputState},
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    app::AppState,
    config::Basemap,
    futurecast::Product,
    map::scene::{DataField, FieldGroup, MapScene, PanelLayout, PrecipWindow, RadarSource, SatChannel, SiteProduct},
    ui::{c, ca, chip, col, icons::ri, muted, row, AMBER, BG, BORDER, CYAN, GREEN, MUTED, PANEL, PANEL_2, TEXT},
};

/// What a tile puts on the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Radar,
    FutureRadar,
    Site(SiteProduct),
    /// Composite radar beside single-site velocity.
    TwoUp,
    Satellite(SatChannel),
    Totals(PrecipWindow),
    Field(DataField),
    Noaa(Product),
    /// SPC day 1-3 and layer, or day 0 with "ero" / "fire".
    Outlook(u8, &'static str),
    /// Chance of more than an amount (the ribbon's Chance menu): a `chance:` spec.
    Chance(&'static str),
    /// A layer that is simply on or off.
    Flag(Flag),
    Rings,
    StormTrack,
    Basemap(Basemap),
}

macro_rules! flags {
    ($($name:ident => $($field:ident).+;)+) => {
        /// Map layers that are one switch.
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub enum Flag { $($name),+ }

        impl Flag {
            pub fn get(self, l: &MapScene) -> bool {
                match self { $(Flag::$name => l.$($field).+),+ }
            }

            pub fn toggle(self, l: &mut MapScene) {
                match self { $(Flag::$name => l.$($field).+ = !l.$($field).+),+ }
            }
        }
    };
}

flags! {
    Warnings => warnings;
    Lightning => lightning;
    LightningDensity => lightning_density;
    StormIcons => storm_cells;
    StormPaths => cell_paths;
    StormTracks => storm_tracks;
    Reports => reports;
    Discussions => mesoscale;
    SquallLines => mcs;
    Nowcast => nowcast;
    TornadoHistory => tornado_history;
    Damage => damage_map;
    WindFlow => data.wind_particles;
    SnowBand => snow_band;
    Rivers => rivers;
    FloodMap => flood_map;
    UrbanFlood => urban_flood;
    Airports => metar_plots;
    Roads => roads;
    Traffic => traffic;
    Outages => outages;
    Impacts => impact_callouts;
    Tropical => tropical;
    Wildfires => wildfires;
    Drought => drought;
    Quakes => quakes;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Radar,
    Satellite,
    Severe,
    Ingredients,
    Precipitation,
    Winter,
    Temperature,
    Wind,
    AirFire,
    Flooding,
    Ground,
}

impl Group {
    pub const ALL: [Group; 11] = [
        Group::Radar, Group::Satellite, Group::Severe, Group::Ingredients, Group::Precipitation, Group::Winter,
        Group::Temperature, Group::Wind, Group::AirFire, Group::Flooding, Group::Ground,
    ];

    fn label(self) -> &'static str {
        match self {
            Group::Radar => "Radar",
            Group::Satellite => "Satellite and clouds",
            Group::Severe => "Severe",
            Group::Ingredients => "Storm ingredients",
            Group::Precipitation => "Precipitation",
            Group::Winter => "Winter",
            Group::Temperature => "Temperature",
            Group::Wind => "Wind and pressure",
            Group::AirFire => "Air and fire",
            Group::Flooding => "Flooding",
            Group::Ground => "Around the map",
        }
    }

    fn of(field: DataField) -> Group {
        match field.group() {
            FieldGroup::Precipitation => Group::Precipitation,
            FieldGroup::Winter => Group::Winter,
            FieldGroup::Temperature => Group::Temperature,
            FieldGroup::Wind => Group::Wind,
            FieldGroup::Severe => Group::Ingredients,
            FieldGroup::Clouds => Group::Satellite,
            FieldGroup::AirFire => Group::AirFire,
            FieldGroup::Flooding => Group::Flooding,
        }
    }
}

pub struct Tile {
    /// Names the picture, and the tile in favorites and recent.
    pub key: String,
    pub name: String,
    pub note: String,
    tags: String,
    pub group: Group,
    /// The first is what a click on the picture does; more than one shows as small buttons.
    pub picks: Vec<(String, Pick)>,
}

/// What a forecast map shows, in plain words.
fn about(field: DataField) -> &'static str {
    use DataField::*;
    match field {
        Temperature => "Temperatures with town values, now and ahead",
        FeelsLike => "Heat index or wind chill",
        DewPoint => "How humid the air feels: 60s muggy, 70s oppressive",
        Humidity => "Relative humidity",
        WindSpeed => "Wind speed and direction",
        WindGust => "How hard gusts could blow",
        Pressure => "Isobars with highs and lows",
        CloudCover => "How much of the sky is cloudy",
        Futurecast => "Rain, mix and snow as the model moves it",
        RainTotal => "Rain adding up to the hour you pick",
        SnowTotal => "Snow adding up, as the model reports it",
        HighTemp => "Warmest in the next 24 hours",
        LowTemp => "Coldest in the next 24 hours",
        TempChange => "Warmer or colder this time tomorrow",
        MaxGust => "Strongest gust in the next 24 hours",
        IceTotal => "Freezing rain and mix, next 48 hours",
        Convergence => "Where winds meet and storms can start",
        MoistureConvergence => "Where storms can find moisture",
        ThetaE => "Heat and moisture together",
        ThetaEAdvection => "Warm, moist air moving in or out",
        PressureAnomaly => "Small highs and lows",
        Dryline => "The edge between dry and humid air",
        Boundaries => "Fronts and storm outflow",
        DiffHeating => "Sunny and cloudy edges",
        ColdPool => "Air cooled by rain",
        SnowChance => "Odds of an inch or more in 24 hours",
        RoadHazard => "Wet, icy or snow-covered roads",
        FogRisk => "Where fog is likely",
        Cape => "Fuel for thunderstorms",
        Stp => "Where strong tornadoes are possible",
        Scp => "Where rotating storms are possible",
        LapseRate => "How fast air cools with height",
        Lcl => "How high the cloud bases are",
        WetBulbZero => "Melting height for hail and snow",
        FreezingLevel => "How high the freezing level is",
        Omega => "Rising and sinking air",
        QVector => "Large areas of lift",
        TempAdvection => "Warm or cold air blowing in",
        Frontogenesis => "Where fronts are sharpening",
        PrecipType => "Rain, mix or snow",
        IceAccretion => "How fast ice could build up",
        SnowRate => "Inches of snow an hour",
        SnowRatio => "Fluffy or wet snow",
        LakeEffect => "Lake-effect snow bands",
        GroundTemp => "Will the snow stick?",
        SnowSquall => "Sudden bursts of heavy snow",
        AirQuality => "US air quality index",
        Smoke => "Fine particles, mostly wildfire smoke",
        SmokeVisibility => "How far you can see through smoke",
        FireDanger => "Dry, windy and warm enough to burn",
        SoilMoisture => "How wet the ground is",
        FloodGuidance => "Rain needed to cause flooding",
        FloodRatio => "Expected rain against what it takes to flood",
        FloodPotential => "Flash flood risk from 0 to 10",
        RainRateExceed => "Rain of an inch an hour or more",
        Snow10 => "Snow at a fixed 10 to 1 ratio",
        SnowKuchera => "Snow adjusted for how cold the air is",
    }
}

const NOAA: [Product; 15] = [
    Product::Precipitation, Product::PrecipitationRate, Product::TotalPrecip, Product::Temperature, Product::DewPoint,
    Product::Humidity, Product::Wind, Product::Gust, Product::Pressure, Product::HrrrReflectivity, Product::GfsReflectivity,
    Product::RapReflectivity, Product::RrfsReflectivity, Product::Snowfall, Product::Ice,
];

/// The forecast map that shows the same thing as a NOAA full-detail product.
fn same_field(product: Product) -> Option<DataField> {
    crate::ui::map_studio::MapStudio::noaa_field(product)
}

pub fn tiles() -> &'static [Tile] {
    static TILES: OnceLock<Vec<Tile>> = OnceLock::new();
    TILES.get_or_init(build)
}

fn build() -> Vec<Tile> {
    let mut out: Vec<Tile> = Vec::new();
    let mut add = |key: &str, name: &str, note: &str, tags: &str, group: Group, picks: Vec<(String, Pick)>| {
        out.push(Tile { key: key.to_lowercase(), name: name.into(), note: note.into(), tags: tags.to_lowercase(), group, picks });
    };
    let one = |p: Pick| vec![(String::new(), p)];

    add("radar", "Live radar", "Where it's raining or snowing now", "doppler composite reflectivity loop", Group::Radar, one(Pick::Radar));
    add("future-radar", "Future radar", "The live loop, carried on past now", "nowcast projected next hour", Group::Radar, one(Pick::FutureRadar));
    for p in SiteProduct::ALL {
        let note = match p {
            SiteProduct::SuperRes => "The sharpest view, from the nearest radar",
            SiteProduct::Reflectivity => "Standard single-radar view",
            SiteProduct::Velocity => "Wind toward (green) and away (red)",
            SiteProduct::StormRelative => "Best for spotting rotation",
            SiteProduct::EchoTops => "How tall the storms are",
            SiteProduct::Correlation => "Finds tornado debris and hail",
            SiteProduct::DiffReflectivity => "Big drops or hail",
        };
        add(&format!("site-{p:?}"), p.label(), note, "single site nexrad dual pol cc zdr srv tornado debris rotation", Group::Radar, one(Pick::Site(p)));
    }
    add("two-up", "Radar and velocity", "Two maps side by side", "2up dual split compare reflectivity", Group::Radar, one(Pick::TwoUp));
    add("totals", "Rain totals", "What has fallen, by radar and gauges", "mrms rainfall estimate flood 24 72 hour", Group::Radar,
        PrecipWindow::ALL.into_iter().map(|w| (w.label().to_string(), Pick::Totals(w))).collect());

    for ch in SatChannel::ALL {
        let note = match ch {
            SatChannel::Infrared => "Cloud tops, day and night",
            SatChannel::CleanIr => "Sharper cloud tops from GOES-East",
            SatChannel::Visible => "Like a photo from space, daytime only",
            SatChannel::WaterVapor => "Moisture aloft, jet streams and dry slots",
        };
        add(&format!("satellite-{ch:?}"), ch.label(), note, "goes satellite clouds infrared ir", Group::Satellite, one(Pick::Satellite(ch)));
    }

    add("warnings", "Warnings and watches", "Active alerts in NWS colors", "nws alerts polygons tornado severe flood advisories", Group::Severe, one(Pick::Flag(Flag::Warnings)));
    let days = |layer: &'static str| vec![("Today".to_string(), Pick::Outlook(1, layer)), ("Tomorrow".to_string(), Pick::Outlook(2, layer))];
    add("outlook", "Severe outlook", "Overall storm risk from SPC", "spc convective categorical risk day 1 2 3", Group::Severe,
        (1..=3u8).map(|d| (format!("Day {d}"), Pick::Outlook(d, "categorical"))).collect());
    add("outlook-tornado", "Tornado chance", "SPC tornado outlook", "spc probability", Group::Severe, days("tornado"));
    add("outlook-wind", "Damaging wind chance", "SPC wind outlook", "spc probability gusts", Group::Severe, days("wind"));
    add("outlook-hail", "Large hail chance", "SPC hail outlook", "spc probability", Group::Severe, days("hail"));
    add("outlook-significant", "Significant severe", "Where the worst storms could be", "spc hatched", Group::Severe, days("significant"));
    for (key, name, note, tags, flag) in [
        ("lightning", "Lightning", "Strikes in the last 15 minutes", "strikes bolts", Flag::Lightning),
        ("lightning-density", "Lightning density", "Where strikes are packed together", "strikes", Flag::LightningDensity),
        ("storm-icons", "Storm cells", "Each storm, with hail and intensity", "icons tracking hail", Flag::StormIcons),
        ("storm-paths", "Storm paths", "Where storms go in 30 and 60 minutes", "projected motion arrows", Flag::StormPaths),
        ("storm-tracks", "Storm history", "Where each storm has been", "tracks path", Flag::StormTracks),
        ("squall-lines", "Squall lines", "Outlines of storm lines and clusters", "mcs bow echo", Flag::SquallLines),
        ("nowcast", "Storm arrival", "When storms reach each town", "nowcast eta cones", Flag::Nowcast),
        ("reports", "Storm reports", "Hail, wind and tornado reports", "lsr local damage", Flag::Reports),
        ("discussions", "Mesoscale discussions", "SPC areas being watched closely", "spc md", Flag::Discussions),
        ("tornado-history", "Past tornadoes", "Tornado tracks since 1950", "history ef rating", Flag::TornadoHistory),
        ("damage", "Damage map", "Damage reports after the storm", "survey", Flag::Damage),
    ] {
        add(key, name, note, tags, Group::Severe, one(Pick::Flag(flag)));
    }
    add("storm-track", "Storm track tool", "Drag a path and get town arrival times", "cone eta arrival", Group::Severe, one(Pick::StormTrack));

    add("sim-radar", "Simulated radar", "What radar could look like, hour by hour", "future model reflectivity hrrr gfs rap rrfs", Group::Precipitation, vec![
        ("HRRR".into(), Pick::Noaa(Product::HrrrReflectivity)),
        ("GFS".into(), Pick::Noaa(Product::GfsReflectivity)),
        ("RAP".into(), Pick::Noaa(Product::RapReflectivity)),
        ("RRFS".into(), Pick::Noaa(Product::RrfsReflectivity)),
    ]);
    add("precip-rate", "Precipitation rate", "How hard it's coming down, from GFS", "intensity rain noaa", Group::Precipitation, one(Pick::Noaa(Product::PrecipitationRate)));
    add("chance", "Chance of snow or ice", "NOAA's odds over the next day", "probability wpc gefs winter", Group::Winter, vec![
        ("Snow".into(), Pick::Chance("chance:snow:.1:24")),
        ("Ice".into(), Pick::Chance("chance:ice:.01:24")),
    ]);
    add("snow-band", "Snow band track", "Where the heaviest snow goes next", "snowfall heavy", Group::Winter, one(Pick::Flag(Flag::SnowBand)));
    add("wind-flow", "Wind flow", "Moving streaks, colored by speed", "particles streamlines animated", Group::Wind, one(Pick::Flag(Flag::WindFlow)));
    add("fire-outlook", "Fire weather outlook", "SPC fire risk areas", "red flag dry", Group::AirFire, one(Pick::Outlook(0, "fire")));
    add("wildfires", "Wildfires", "Active fire perimeters", "fire nifc", Group::AirFire, one(Pick::Flag(Flag::Wildfires)));
    add("rain-outlook", "Flooding rain outlook", "WPC excessive rainfall risk", "ero flood", Group::Flooding, one(Pick::Outlook(0, "ero")));
    for (key, name, note, tags, group, flag) in [
        ("rivers", "River gauges", "Colored by flood level", "stream flood stage", Group::Flooding, Flag::Rivers),
        ("flood-map", "Flood map", "Warnings, gauges and flooded roads", "extent", Group::Flooding, Flag::FloodMap),
        ("urban-flood", "Town drainage", "Towns where heavy rain could pond", "urban flooding", Group::Flooding, Flag::UrbanFlood),
        ("airports", "Airport observations", "Temperature, wind and sky at airports", "metar station plots asos", Group::Ground, Flag::Airports),
        ("roads", "Road events", "INDOT closures and crashes", "indot travel", Group::Ground, Flag::Roads),
        ("traffic", "Traffic", "Slowdowns and crashes by impact", "incidents indot", Group::Ground, Flag::Traffic),
        ("outages", "Power outages", "Customers out, by county", "electric", Group::Ground, Flag::Outages),
        ("impacts", "Impact labels", "Calls out the worst spots by itself", "callouts", Group::Ground, Flag::Impacts),
        ("tropical", "Tropical", "Hurricane cone, track and warnings", "nhc hurricane storm surge", Group::Ground, Flag::Tropical),
        ("drought", "Drought", "US Drought Monitor", "dry", Group::Ground, Flag::Drought),
        ("quakes", "Earthquakes", "Recent quakes by size and age", "usgs seismic", Group::Ground, Flag::Quakes),
    ] {
        add(key, name, note, tags, group, one(Pick::Flag(flag)));
    }
    add("rings", "Distance rings", "10, 25 and 50 miles from home", "range miles", Group::Ground, one(Pick::Rings));
    add("basemap-satellite", "Satellite background", "Real ground imagery under the weather", "basemap imagery", Group::Ground, one(Pick::Basemap(Basemap::Satellite)));
    add("basemap-terrain", "Terrain background", "Hills and valleys under the weather", "basemap relief", Group::Ground, one(Pick::Basemap(Basemap::Terrain)));

    for field in DataField::ALL {
        let mut picks = if field == DataField::Futurecast {
            vec![("Forecast".to_string(), Pick::Noaa(Product::Precipitation))]
        } else {
            vec![("Towns".to_string(), Pick::Field(field))]
        };
        // The same map at NOAA's full detail, where there is one.
        for p in NOAA.into_iter().filter(|p| same_field(*p) == Some(field)) {
            picks.push((format!("{} detail", p.source().label()), Pick::Noaa(p)));
        }
        let name = if field == DataField::Futurecast { "Futurecast" } else { field.label() };
        add(&format!("field-{field:?}"), name, about(field), &format!("{} {} forecast model", field.viewer_label(), field.broadcast_title()), Group::of(field), picks);
    }
    // The maps used every day lead their group; the rest keep their order.
    out.sort_by_key(|t| EVERYDAY.iter().position(|k| *k == t.key).unwrap_or(EVERYDAY.len()));
    out
}

const EVERYDAY: [&str; 24] = [
    "field-futurecast", "sim-radar", "field-raintotal", "field-snowtotal", "field-snow10", "field-snowkuchera", "chance", "field-icetotal",
    "field-roadhazard", "field-temperature", "field-feelslike", "field-hightemp", "field-lowtemp", "field-dewpoint", "field-windgust",
    "field-windspeed", "wind-flow", "field-maxgust", "field-pressure", "field-cape", "field-stp", "field-scp", "field-airquality", "field-floodpotential",
];

impl Pick {
    /// Whether this is on the map right now.
    pub fn is_on(self, l: &MapScene) -> bool {
        let radar = l.radar.enabled && l.data.field.is_none();
        match self {
            Pick::Radar => radar && l.radar.source == RadarSource::Composite && l.layout == PanelLayout::Single,
            Pick::FutureRadar => radar && l.radar.source == RadarSource::Composite && l.radar.include_nowcast,
            Pick::Site(p) => radar && l.radar.source == RadarSource::Site && l.radar.product == p,
            Pick::TwoUp => radar && l.layout == PanelLayout::Dual,
            Pick::Satellite(ch) => l.satellite.enabled && l.satellite.channel == ch,
            Pick::Totals(w) => l.precip_total == Some(w),
            Pick::Field(f) => l.data.field == Some(f),
            Pick::Noaa(p) => l.data.field == Some(DataField::Futurecast) && l.data.model_product == p,
            Pick::Outlook(0, "ero") => l.ero_day.is_some(),
            Pick::Outlook(0, _) => l.fire_outlook,
            Pick::Outlook(d, layer) => l.spc_day == Some(d) && (l.spc_layer == layer || (l.spc_layer.is_empty() && layer == "categorical")),
            Pick::Chance(spec) => l.chance.as_deref().is_some_and(|now| now.split(':').nth(1) == spec.split(':').nth(1)),
            Pick::Flag(f) => f.get(l),
            Pick::Rings => l.range_rings.is_some(),
            Pick::StormTrack => l.storm_track.is_some(),
            Pick::Basemap(b) => l.basemap == b,
        }
    }
}

/// Favorites and recent saved by the old Data Discovery tab were product names; these are the
/// tiles that replaced the ones whose name changed.
fn key_for(saved: &str) -> String {
    let by_name = match saved {
        "Live Doppler • Modern HD" | "Classic Radar" | "NEXRAD Level III Style" | "TITAN" | "Universal Blue" | "Meteored" | "Rainbow" | "Dark Sky" | "Raw Reflectivity" => "radar",
        "Future Radar (Nowcast)" => "future-radar",
        "Base Velocity (single site)" => "site-velocity",
        "Storm-Relative Velocity" => "site-stormrelative",
        "Super-Res Reflectivity (single site)" => "site-superres",
        "Echo Tops" => "site-echotops",
        "Correlation Coefficient (CC)" => "site-correlation",
        "Differential Reflectivity (ZDR)" => "site-diffreflectivity",
        "Reflectivity / Velocity 2-Up" => "two-up",
        "MRMS Rainfall 24 hr" | "MRMS Rainfall 72 hr" => "totals",
        "Lightning" => "lightning",
        "Futurecast" => "field-futurecast",
        "Temperatures" => "field-temperature",
        "Feels Like" => "field-feelslike",
        "Dew Points" | "Dew Point (GFS)" => "field-dewpoint",
        "Winds" | "Wind (GFS)" => "field-windspeed",
        "Wind Gusts" => "field-windgust",
        "Animated Wind Flow" => "wind-flow",
        "Pressure & Isobars" => "field-pressure",
        "Snowfall Forecast" | "Snowfall (National Blend)" => "field-snowtotal",
        "Rainfall Forecast" | "Total Precipitation (GFS)" => "field-raintotal",
        "Forecast Highs" => "field-hightemp",
        "Forecast Lows" => "field-lowtemp",
        "24-Hour Temperature Change" => "field-tempchange",
        "Peak Gusts" => "field-maxgust",
        "Ice Forecast" | "Ice (National Blend)" => "field-icetotal",
        "Surface Convergence" => "field-convergence",
        "Moisture Convergence" => "field-moistureconvergence",
        "Theta-E" => "field-thetae",
        "Theta-E Advection" => "field-thetaeadvection",
        "Pressure Perturbation" => "field-pressureanomaly",
        "Dryline" => "field-dryline",
        "Boundaries" => "field-boundaries",
        "Differential Heating" => "field-diffheating",
        "Chance of 1\" Snow" => "field-snowchance",
        "Winter Road Hazard" => "field-roadhazard",
        "Fog Risk" => "field-fogrisk",
        "Cold Pools" => "field-coldpool",
        "Snow (10:1)" => "field-snow10",
        "Snow (Kuchera)" => "field-snowkuchera",
        "Precipitation Type" => "field-preciptype",
        "Snow-to-Liquid Ratio" => "field-snowratio",
        "Precipitation Rate (GFS)" => "precip-rate",
        "Simulated Radar (HRRR)" => "sim-radar",
        "Airport Observations" => "airports",
        "Instability (CAPE)" => "field-cape",
        "Significant Tornado Parameter" => "field-stp",
        "Supercell Composite" => "field-scp",
        "Air Quality Index" => "field-airquality",
        "Wildfire Smoke" => "field-smoke",
        "Fire Danger" => "field-firedanger",
        "Flash Flood Potential" => "field-floodpotential",
        "Cloud Cover" => "field-cloudcover",
        "GOES Visible" => "satellite-visible",
        "Water Vapor" => "satellite-watervapor",
        "GOES Clean IR" => "satellite-cleanir",
        "Infrared Satellite" => "satellite-infrared",
        "Satellite Basemap" => "basemap-satellite",
        "Shaded Terrain" => "basemap-terrain",
        "NWS Warnings & Watches" => "warnings",
        "Storm Cell Tracking" => "storm-icons",
        "SPC Day 1 Outlook" | "SPC Day 2 Outlook" | "SPC Day 3 Outlook" => "outlook",
        "Range Rings" => "rings",
        "Storm Track" => "storm-track",
        other => other,
    };
    by_name.to_string()
}

fn keys_for(saved: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in saved.iter().map(|s| key_for(s)) {
        if tiles().iter().any(|t| t.key == key) && !out.contains(&key) {
            out.push(key);
        }
    }
    out
}

/// Layers worth a look right now, from the alerts and the forecast at home.
fn suggestions(s: &AppState) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    if !s.coverage_warnings().is_empty() {
        out.extend(["warnings", "storm-icons", "lightning"]);
    }
    if let Some(g) = s.data.grid.as_deref() {
        let home = s.settings.home;
        let tf = g.time_index(0.0);
        let v = |f: DataField| g.value(f, tf, home.lat, home.lon).unwrap_or(0.0);
        if v(DataField::SnowTotal) > 0.5 || v(DataField::SnowChance) > 30.0 {
            out.extend(["field-snowtotal", "field-roadhazard"]);
        }
        if v(DataField::IceTotal) > 0.05 {
            out.push("field-icetotal");
        }
        if v(DataField::HighTemp) >= 92.0 {
            out.push("field-feelslike");
        }
        if v(DataField::LowTemp) <= 15.0 {
            out.push("field-lowtemp");
        }
        if v(DataField::RainTotal) > 1.0 {
            out.push("field-raintotal");
        }
        if v(DataField::FogRisk) > 60.0 {
            out.push("field-fogrisk");
        }
        if v(DataField::MaxGust) >= 40.0 {
            out.push("field-maxgust");
        }
    }
    out.truncate(6);
    out
}

#[derive(Clone, Copy, Debug)]
pub enum LayerEvent {
    Pick(Pick),
    Close,
    /// Fill Map Studio, or go back beside the map.
    Resize,
}

impl EventEmitter<LayerEvent> for LayerBrowser {}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Favorites,
    Group(Group),
}

pub struct LayerBrowser {
    app: Entity<AppState>,
    search: Entity<InputState>,
    query: String,
    filter: Filter,
    open: bool,
    big: bool,
    favorites: Vec<String>,
    /// Read when the panel opens, so tiles don't move while the operator clicks through them.
    recent: Vec<String>,
    suggested: Vec<&'static str>,
    /// Which picks were on at the last look: the panel redraws when this changes, not with the map.
    on: Vec<bool>,
    _subscriptions: Vec<Subscription>,
}

impl LayerBrowser {
    pub fn new(app: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search layers: snow, hail, wind…"));
        let subscriptions = vec![
            cx.observe(&app, |this, app, cx| {
                if !this.open {
                    return;
                }
                let on = Self::on_now(&app.read(cx).live);
                if on != this.on {
                    this.on = on;
                    cx.notify();
                }
            }),
            cx.subscribe_in(&search, window, |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = state.read(cx).value().to_lowercase();
                    cx.notify();
                }
            }),
        ];
        Self {
            app,
            search,
            query: String::new(),
            filter: Filter::All,
            open: false,
            big: false,
            favorites: Vec::new(),
            recent: Vec::new(),
            suggested: Vec::new(),
            on: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    fn on_now(l: &MapScene) -> Vec<bool> {
        tiles().iter().flat_map(|t| t.picks.iter()).map(|(_, p)| p.is_on(l)).collect()
    }

    pub fn set_open(&mut self, open: bool, big: bool, cx: &mut Context<Self>) {
        if open && !self.open {
            let s = self.app.read(cx);
            self.favorites = keys_for(&s.settings.favorites);
            self.recent = keys_for(&s.settings.recent_products);
            self.recent.truncate(4);
            self.suggested = suggestions(s);
            self.on = Self::on_now(&s.live);
        }
        self.open = open;
        self.big = big;
        cx.notify();
    }

    /// The search box has the keyboard (Map Studio's single-letter tools must not react).
    pub fn typing(&self, window: &Window, cx: &App) -> bool {
        self.search.read(cx).focus_handle(cx).is_focused(window)
    }

    fn pick(&mut self, key: &str, pick: Pick, cx: &mut Context<Self>) {
        self.app.update(cx, |s, _| {
            let mut settings = s.settings.clone();
            let mut recent = keys_for(&settings.recent_products);
            recent.retain(|k| k != key);
            recent.insert(0, key.to_string());
            recent.truncate(10);
            settings.recent_products = recent;
            s.apply_settings(settings);
        });
        cx.emit(LayerEvent::Pick(pick));
    }

    fn toggle_favorite(&mut self, key: &str, cx: &mut Context<Self>) {
        match self.favorites.iter().position(|k| k == key) {
            Some(i) => {
                self.favorites.remove(i);
            }
            None => self.favorites.push(key.to_string()),
        }
        let favorites = self.favorites.clone();
        self.app.update(cx, |s, _| {
            let mut settings = s.settings.clone();
            settings.favorites = favorites;
            s.apply_settings(settings);
        });
        cx.notify();
    }

    fn tile(&self, section: &'static str, i: usize, t: &'static Tile, live: &MapScene, cx: &mut Context<Self>) -> AnyElement {
        let (w, h) = if self.big { (236., 133.) } else { (190., 107.) };
        let on = t.picks.iter().any(|(_, p)| p.is_on(live));
        let favorite = self.favorites.contains(&t.key);
        let first = t.picks[0].1;
        let choices = (t.picks.len() > 1).then(|| {
            row().flex_wrap().gap(px(4.)).children(t.picks.iter().enumerate().map(|(k, (label, pick))| {
                let pick = *pick;
                let lit = pick.is_on(live);
                div()
                    .id((section, i * 100 + k + 10_000))
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(4.))
                    .text_size(px(11.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(if lit { ca(CYAN, 0.9) } else { ca(BORDER, 1.0) })
                    .text_color(if lit { c(CYAN) } else { c(MUTED) })
                    .hover(|s| s.text_color(c(TEXT)).border_color(ca(CYAN, 0.7)))
                    .child(label.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.pick(&t.key, pick, cx);
                    }))
            }).collect::<Vec<_>>())
        });
        col()
            .id((section, i))
            .w(px(w))
            .flex_shrink_0()
            .rounded(px(8.))
            .overflow_hidden()
            .cursor_pointer()
            .bg(c(PANEL_2))
            .border_1()
            .border_color(if on { ca(CYAN, 1.0) } else { ca(BORDER, 1.0) })
            .hover(|s| s.border_color(ca(CYAN, 0.75)))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(h))
                    .bg(c(BG))
                    .child(img(SharedString::from(format!("layers/{}.jpg", t.key))).w_full().h_full().object_fit(ObjectFit::Cover))
                    .child(
                        div()
                            .id((section, i + 50_000))
                            .absolute()
                            .top(px(5.))
                            .right(px(5.))
                            .p(px(4.))
                            .rounded(px(5.))
                            .bg(ca(BG, 0.75))
                            .hover(|s| s.bg(ca(BG, 1.0)))
                            .child(ri("star-line", 13., if favorite { AMBER } else { TEXT }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_favorite(&t.key, cx);
                            })),
                    )
                    .when(on, |d| {
                        d.child(div().absolute().top(px(6.)).left(px(6.)).px(px(7.)).py(px(1.)).rounded(px(4.)).bg(c(CYAN)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(c(0xFFFFFF)).child("On"))
                    }),
            )
            .child(
                col()
                    .px(px(9.))
                    .pt(px(6.))
                    .pb(px(8.))
                    .gap(px(3.))
                    .child(div().text_size(px(13.)).text_color(if on { c(CYAN) } else { c(TEXT) }).truncate().child(t.name.clone()))
                    .child(div().text_size(px(11.)).line_height(px(14.)).text_color(c(MUTED)).line_clamp(2).child(t.note.clone()))
                    .children(choices),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.pick(&t.key, first, cx)))
            .into_any_element()
    }

    fn section(&self, title: &'static str, list: Vec<&'static Tile>, live: &MapScene, cx: &mut Context<Self>) -> Option<Div> {
        if list.is_empty() {
            return None;
        }
        let cards = list.into_iter().enumerate().map(|(i, t)| self.tile(title, i, t, live, cx)).collect::<Vec<_>>();
        Some(
            col()
                .gap(px(8.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(title))
                .child(row().items_start().flex_wrap().gap(px(8.)).children(cards)),
        )
    }
}

impl Render for LayerBrowser {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let live = self.app.read(cx).live.clone();
        let find = |key: &str| tiles().iter().find(|t| t.key == key);
        let words: Vec<String> = self.query.split_whitespace().map(String::from).collect();
        let mut sections: Vec<Div> = Vec::new();
        if !words.is_empty() {
            let mut hits: Vec<(bool, &'static Tile)> = tiles()
                .iter()
                .filter_map(|t| {
                    let name = t.name.to_lowercase();
                    let text = format!("{name} {} {} {}", t.note.to_lowercase(), t.tags, t.group.label().to_lowercase());
                    words.iter().all(|w| text.contains(w.as_str())).then(|| (!name.contains(words[0].as_str()), t))
                })
                .collect();
            hits.sort_by_key(|(far, _)| *far);
            sections.extend(self.section("Matches", hits.into_iter().map(|h| h.1).collect(), &live, cx));
        } else {
            match self.filter {
                Filter::All => {
                    let suggested = self.suggested.iter().filter_map(|k| find(k)).collect();
                    let favorites = self.favorites.iter().filter_map(|k| find(k)).collect();
                    let recent = self.recent.iter().filter_map(|k| find(k)).collect();
                    sections.extend(self.section("Suggested right now", suggested, &live, cx));
                    sections.extend(self.section("Favorites", favorites, &live, cx));
                    sections.extend(self.section("Recent", recent, &live, cx));
                    for g in Group::ALL {
                        sections.extend(self.section(g.label(), tiles().iter().filter(|t| t.group == g).collect(), &live, cx));
                    }
                }
                Filter::Favorites => {
                    let favorites = self.favorites.iter().filter_map(|k| find(k)).collect();
                    sections.extend(self.section("Favorites", favorites, &live, cx));
                }
                Filter::Group(g) => sections.extend(self.section(g.label(), tiles().iter().filter(|t| t.group == g).collect(), &live, cx)),
            }
        }
        let empty = sections.is_empty();
        let nothing = if words.is_empty() { "No favorites yet. Click the star on a tile to keep it here." } else { "Nothing matches. Try another word." };

        let mut filters = row().flex_wrap().gap(px(5.));
        let choices = [(Filter::All, "All"), (Filter::Favorites, "Favorites")].into_iter().chain(Group::ALL.into_iter().map(|g| (Filter::Group(g), g.label())));
        for (i, (filter, label)) in choices.enumerate() {
            filters = filters.child(chip(("layer-filter", i), label, self.filter == filter).on_click(cx.listener(move |this, _, window, cx| {
                this.filter = filter;
                if !this.query.is_empty() {
                    this.query.clear();
                    this.search.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                }
                cx.notify();
            })));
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
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(c(BORDER))
                    .child(
                        row()
                            .gap(px(6.))
                            .child(div().flex_1().min_w_0().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).truncate().child("Map layers"))
                            .child(tool("layers-radar", "radar-line", "Live radar", GREEN).on_click(cx.listener(|_, _, _, cx| cx.emit(LayerEvent::Pick(Pick::Radar)))))
                            .child(tool("layers-size", if big { "layout-left-line" } else { "layout-grid-line" }, if big { "Beside the map" } else { "Expand" }, CYAN).on_click(cx.listener(|_, _, _, cx| cx.emit(LayerEvent::Resize))))
                            .child(tool("layers-close", "close-line", "", MUTED).on_click(cx.listener(|_, _, _, cx| cx.emit(LayerEvent::Close)))),
                    )
                    .child(div().w_full().child(Input::new(&self.search)))
                    .child(filters),
            )
            .child(
                col()
                    .id("layer-tiles")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(12.))
                    .py(px(12.))
                    .gap(px(16.))
                    .when(empty, |d| d.child(muted(nothing)))
                    .children(sections),
            )
    }
}

#[cfg(test)]
#[path = "layer_pictures_make.rs"]
mod make;

#[cfg(test)]
mod tests {
    // By name: the UI library's own `test` macro would come in with a wildcard.
    use super::{keys_for, tiles, DataField, Pick, EVERYDAY, NOAA};

    #[test]
    fn every_tile_is_unique_and_has_a_picture() {
        let mut keys: Vec<&str> = tiles().iter().map(|t| t.key.as_str()).collect();
        let total = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), total, "two tiles share a key");
        let missing: Vec<&&str> = keys.iter().filter(|k| crate::ui::layer_pictures::get(k).is_none()).collect();
        assert!(missing.is_empty(), "no picture for {missing:?}: run `cargo test make_layer_pictures -- --ignored`");
    }

    #[test]
    fn every_forecast_map_has_a_tile() {
        for f in DataField::ALL.into_iter().filter(|f| *f != DataField::Futurecast) {
            assert!(tiles().iter().any(|t| t.picks.iter().any(|(_, p)| *p == Pick::Field(f))), "{f:?} has no tile");
        }
        for p in NOAA {
            assert!(tiles().iter().any(|t| t.picks.iter().any(|(_, x)| *x == Pick::Noaa(p))), "{p:?} has no tile");
        }
    }

    #[test]
    fn old_favorites_and_suggestions_point_at_real_tiles() {
        let saved: Vec<String> = ["Snowfall Forecast", "SPC Day 1 Outlook", "SPC Day 2 Outlook", "GOES Visible", "7-Day Forecast", "field-cape"].iter().map(|s| s.to_string()).collect();
        assert_eq!(keys_for(&saved), ["field-snowtotal", "outlook", "satellite-visible", "field-cape"]);
        for key in ["warnings", "storm-icons", "lightning", "field-snowtotal", "field-roadhazard", "field-icetotal", "field-feelslike", "field-lowtemp", "field-raintotal", "field-fogrisk", "field-maxgust"] {
            assert!(tiles().iter().any(|t| t.key == key), "suggestion {key} has no tile");
        }
        for key in EVERYDAY {
            assert!(tiles().iter().any(|t| t.key == key), "everyday layer {key} has no tile");
        }
    }

    #[test]
    fn chance_tiles_use_real_choices() {
        for t in tiles() {
            for (_, p) in &t.picks {
                if let Pick::Chance(spec) = p {
                    assert!(crate::gfx::chance_map::parse(spec).is_some(), "{spec}");
                }
            }
        }
    }
}
