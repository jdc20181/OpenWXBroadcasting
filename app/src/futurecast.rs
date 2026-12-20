//! NOAA GFS precipitation frames fetched through DCWeatherSite.
use anyhow::{ensure, Context, Result};
use futures_util::{stream, StreamExt};
use grib::LatLons;

use crate::{config::GeoView, grid::PrecipKind};

pub const MAX_LEAD: u32 = 384;
pub const SPANS: [u32; 9] = [3, 12, 24, 48, 72, 120, 168, 240, MAX_LEAD];
const RESOLUTION: f64 = 0.25;

#[path = "futurecast_projected.rs"]
mod projected;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Source { Gfs, Hrrr, Nbm, Rap, Rrfs3 }

impl Source {
    /// How many loop sources there are (size of every per-source array).
    pub const COUNT: usize = 5;
    pub const ALL: [Self; Self::COUNT] = [Self::Gfs, Self::Hrrr, Self::Nbm, Self::Rap, Self::Rrfs3];

    pub fn index(self) -> usize { self as usize }

    fn cache_kind(self) -> &'static str {
        match self { Self::Gfs => "loop-gfs", Self::Hrrr => "loop-hrrr", Self::Nbm => "loop-nbm", Self::Rap => "loop-rap", Self::Rrfs3 => "loop-rrfs3" }
    }

    pub fn label(self) -> &'static str {
        match self { Self::Gfs => "GFS", Self::Hrrr => "HRRR", Self::Nbm => "NBM", Self::Rap => "RAP", Self::Rrfs3 => "RRFS 3 km" }
    }

    fn max_lead(self) -> i64 {
        match self { Self::Gfs => i64::from(MAX_LEAD), Self::Hrrr => 48, Self::Nbm => 264, Self::Rap => 21, Self::Rrfs3 => 48 }
    }

    /// RAP and RRFS 3 km loops are read straight from NOAA NOMADS (CWXB-58 step 3): the relay's
    /// model-frame route only serves GFS, HRRR and NBM.
    fn direct_model(self) -> Option<crate::grid::GridModel> {
        match self {
            Self::Rap => Some(crate::grid::GridModel::Rap),
            Self::Rrfs3 => Some(crate::grid::GridModel::Rrfs3),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RunPin {
    pub run: i64,
    pub start: i64,
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub enum Product {
    #[default]
    Precipitation,
    Temperature,
    GfsReflectivity,
    HrrrReflectivity,
    Snowfall,
    Ice,
    SnowfallLow,
    SnowfallHigh,
    IceLow,
    IceHigh,
    SnowfallChance,
    IceChance,
    PrecipitationRate,
    /// GFS total precipitation (liquid equivalent) from now to the frame, from APCP.
    TotalPrecip,
    /// GFS 2 m dew point.
    DewPoint,
    /// GFS 2 m relative humidity.
    Humidity,
    /// GFS 10 m wind speed.
    Wind,
    /// GFS surface wind gust.
    Gust,
    /// GFS mean sea-level pressure.
    Pressure,
    /// RAP composite reflectivity (simulated radar), NOAA NOMADS hourly runs.
    RapReflectivity,
    /// RRFS 3 km composite reflectivity (simulated radar), NOAA NOMADS.
    RrfsReflectivity,
}

impl Product {
    /// Top-level choices in the forecast picker. Winter variants live under Display.
    pub const PICKER_GROUPS: [(&'static str, &'static [Self]); 4] = [
        ("Precipitation", &[Self::Precipitation, Self::PrecipitationRate, Self::TotalPrecip]),
        ("Surface", &[Self::Temperature, Self::DewPoint, Self::Humidity, Self::Wind, Self::Gust, Self::Pressure]),
        ("Simulated radar", &[Self::GfsReflectivity, Self::HrrrReflectivity, Self::RapReflectivity, Self::RrfsReflectivity]),
        ("Winter", &[Self::Snowfall, Self::Ice]),
    ];

    pub fn source(self) -> Source {
        match self {
            Self::HrrrReflectivity => Source::Hrrr,
            Self::RapReflectivity => Source::Rap,
            Self::RrfsReflectivity => Source::Rrfs3,
            Self::Snowfall | Self::Ice | Self::SnowfallLow | Self::SnowfallHigh | Self::IceLow | Self::IceHigh | Self::SnowfallChance | Self::IceChance => Source::Nbm,
            _ => Source::Gfs,
        }
    }

    pub fn broadcast_title(self) -> &'static str {
        match self {
            Self::Precipitation => "Rain, Mix and Snow Forecast",
            Self::PrecipitationRate => "Precipitation Rate Forecast",
            Self::TotalPrecip => "Total Precipitation Forecast",
            Self::DewPoint => "Dew Point Forecast",
            Self::Humidity => "Humidity Forecast",
            Self::Wind => "Wind Forecast",
            Self::Gust => "Wind Gust Forecast",
            Self::Pressure => "Pressure Forecast",
            Self::Temperature => "Temperature Outlook",
            Self::GfsReflectivity | Self::HrrrReflectivity | Self::RapReflectivity | Self::RrfsReflectivity => "Future Radar",
            Self::Snowfall => "Snowfall Forecast",
            Self::SnowfallLow => "Low-End Snowfall Forecast",
            Self::SnowfallHigh => "High-End Snowfall Forecast",
            Self::Ice => "Ice Accumulation Forecast",
            Self::IceLow => "Low-End Ice Forecast",
            Self::IceHigh => "High-End Ice Forecast",
            Self::SnowfallChance => "Chance of 1 Inch of Snow",
            Self::IceChance => "Chance of ¼ Inch of Ice",
        }
    }

    pub fn winter_choices(self) -> Option<[Self; 4]> {
        match self {
            Self::Snowfall | Self::SnowfallLow | Self::SnowfallHigh | Self::SnowfallChance => Some([Self::Snowfall, Self::SnowfallLow, Self::SnowfallHigh, Self::SnowfallChance]),
            Self::Ice | Self::IceLow | Self::IceHigh | Self::IceChance => Some([Self::Ice, Self::IceLow, Self::IceHigh, Self::IceChance]),
            _ => None,
        }
    }

    pub fn projected_slot(self) -> Option<usize> {
        match self {
            // RAP and RRFS loops are their own ModelLoops, so their reflectivity also uses slot 0.
            Self::HrrrReflectivity | Self::RapReflectivity | Self::RrfsReflectivity => Some(0),
            Self::Snowfall => Some(1),
            Self::Ice => Some(2),
            Self::SnowfallLow => Some(3),
            Self::SnowfallHigh => Some(4),
            Self::IceLow => Some(5),
            Self::IceHigh => Some(6),
            Self::SnowfallChance => Some(7),
            Self::IceChance => Some(8),
            _ => None,
        }
    }

    pub fn spans(self) -> &'static [u32] {
        match self.source() {
            Source::Gfs => &SPANS,
            Source::Hrrr | Source::Rrfs3 => &[3, 6, 12, 24, 48],
            Source::Rap => &[3, 6, 12, 21],
            Source::Nbm => &[12, 24, 48, 72, 120, 168, 264],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Precipitation => "Rain, mix and snow",
            Self::PrecipitationRate => "Precipitation rate",
            Self::TotalPrecip => "Total precipitation",
            Self::DewPoint => "Dew point",
            Self::Humidity => "Humidity",
            Self::Wind => "Wind (10 m)",
            Self::Gust => "Wind gusts",
            Self::Pressure => "Sea-level pressure",
            Self::Temperature => "Temperature",
            Self::GfsReflectivity | Self::HrrrReflectivity => "Simulated radar",
            Self::RapReflectivity => "Simulated radar (RAP)",
            Self::RrfsReflectivity => "Simulated radar (RRFS 3 km)",
            Self::Snowfall => "6h snowfall",
            Self::Ice => "6h flat ice",
            Self::SnowfallLow => "6h snowfall P10",
            Self::SnowfallHigh => "6h snowfall P90",
            Self::IceLow => "6h flat ice P10",
            Self::IceHigh => "6h flat ice P90",
            Self::SnowfallChance => "6h chance of 1 inch of snow",
            Self::IceChance => "6h chance of ¼ inch of ice",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Region {
    south: f64,
    west: f64,
    north: f64,
    east: f64,
}

impl Region {
    pub fn for_view(view: GeoView) -> Result<Self> {
        let (north, south, west, east) = crate::grid::view_bounds(view, 0.08);
        let region = Self {
            south: (south / 5.0).floor() * 5.0,
            west: (west / 5.0).floor() * 5.0,
            north: (north / 5.0).ceil() * 5.0,
            east: (east / 5.0).ceil() * 5.0,
        };
        ensure!(
            region.east - region.west <= 100.0
                && region.north - region.south <= 65.0
                && region.west >= -180.0
                && region.east < 180.0
                && region.south >= -85.0
                && region.north <= 85.0,
            "Zoom in to a region that does not cross the date line to load GFS"
        );
        Ok(region)
    }

    pub fn validate(self, source: Source) -> Result<()> {
        ensure!(source == Source::Gfs || (self.south >= 15.0 && self.north <= 60.0
            && self.west >= -135.0 && self.east <= -55.0
            && self.north - self.south <= 20.0 && self.east - self.west <= 30.0),
            "Zoom to a region within the continental U.S. model domain");
        Ok(())
    }

    fn cache_box(self) -> crate::model_cache::Box4 {
        (self.south as i32, self.west as i32, self.north as i32, self.east as i32)
    }

    pub fn covers(self, view: GeoView) -> bool {
        let (north, south, west, east) = crate::grid::view_bounds(view, 0.0);
        south >= self.south && north <= self.north && west >= self.west && east <= self.east
    }
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct ModelFrame {
    pub time: i64,
    north: f64,
    west: f64,
    width: usize,
    height: usize,
    rate: Vec<f32>,
    instantaneous_rate: bool,
    kind: Vec<Option<PrecipKind>>,
    temperature: Option<Vec<f32>>,
    reflectivity: Option<Vec<f32>>,
    /// Run-total APCP (inches); after fetch, the total since the loop's first frame.
    apcp: Option<Vec<f32>>,
    /// Dew point (K), RH (%), 10 m U and V (m/s), gust (m/s), sea-level pressure (Pa).
    surface: [Option<Vec<f32>>; 6],
    projected: Option<projected::ProjectedFields>,
}

impl ModelFrame {
    pub fn has_product(&self, product: Product) -> bool {
        match product {
            Product::Precipitation => !self.rate.is_empty() && !self.kind.is_empty(),
            Product::PrecipitationRate => self.instantaneous_rate && !self.rate.is_empty(),
            Product::Temperature => self.temperature.is_some(),
            Product::GfsReflectivity => self.reflectivity.is_some(),
            Product::TotalPrecip => self.apcp.is_some(),
            Product::DewPoint => self.surface[0].is_some(),
            Product::Humidity => self.surface[1].is_some(),
            Product::Wind => self.surface[2].is_some() && self.surface[3].is_some(),
            Product::Gust => self.surface[4].is_some(),
            Product::Pressure => self.surface[5].is_some(),
            product => product.projected_slot().is_some_and(|slot| {
                self.projected.as_ref().is_some_and(|fields| fields.values[slot].is_some())
            }),
        }
    }

    pub fn temperature(&self, lat: f64, lon: f64) -> Option<f32> {
        let kelvin = self.scalar(self.temperature.as_ref()?, lat, lon)?;
        Some((kelvin - 273.15) * 1.8 + 32.0)
    }

    pub fn value(&self, product: Product, lat: f64, lon: f64) -> Option<f32> {
        match product {
            Product::PrecipitationRate if self.has_product(product) => {
                self.scalar(&self.rate, lat, lon).map(|rate| rate.max(0.0))
            }
            Product::Temperature => self.temperature(lat, lon),
            Product::GfsReflectivity => self.scalar(self.reflectivity.as_ref()?, lat, lon),
            Product::TotalPrecip => self.scalar(self.apcp.as_ref()?, lat, lon).map(|v| v.max(0.0)),
            Product::DewPoint => self.scalar(self.surface[0].as_ref()?, lat, lon).map(|k| (k - 273.15) * 1.8 + 32.0),
            Product::Humidity => self.scalar(self.surface[1].as_ref()?, lat, lon).map(|v| v.clamp(0.0, 100.0)),
            Product::Wind => {
                let u = self.scalar(self.surface[2].as_ref()?, lat, lon)?;
                let v = self.scalar(self.surface[3].as_ref()?, lat, lon)?;
                Some(u.hypot(v) * 2.236_94)
            }
            Product::Gust => self.scalar(self.surface[4].as_ref()?, lat, lon).map(|ms| ms * 2.236_94),
            Product::Pressure => self.scalar(self.surface[5].as_ref()?, lat, lon).map(|pa| pa / 100.0),
            product => self.projected.as_ref()?.sample(product.projected_slot()?, lat, lon),
        }
    }

    fn scalar(&self, grid: &[f32], lat: f64, lon: f64) -> Option<f32> {
        let (x, y) = self.grid_position(lat, lon)?;
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (dx, dy) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
        let north = grid[y0 * self.width + x0] * (1.0 - dx) + grid[y0 * self.width + x1] * dx;
        let south = grid[y1 * self.width + x0] * (1.0 - dx) + grid[y1 * self.width + x1] * dx;
        let value = north * (1.0 - dy) + south * dy;
        value.is_finite().then_some(value)
    }

    fn grid_position(&self, lat: f64, lon: f64) -> Option<(f64, f64)> {
        let x = (lon - self.west) / RESOLUTION;
        let y = (self.north - lat) / RESOLUTION;
        if x < 0.0 || y < 0.0 || x > (self.width - 1) as f64 || y > (self.height - 1) as f64 {
            return None;
        }
        Some((x, y))
    }

    pub fn sample(&self, lat: f64, lon: f64) -> Option<(f32, PrecipKind)> {
        if !self.has_product(Product::Precipitation) {
            return None;
        }
        let (x, y) = self.grid_position(lat, lon)?;
        let x0 = x.floor() as usize;
        let y0 = y.floor() as usize;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let dx = (x - x0 as f64) as f32;
        let dy = (y - y0 as f64) as f32;
        let kind = self.kind[y.round() as usize * self.width + x.round() as usize]?;
        // Smooth the intensity within each category while keeping rain/snow edges distinct.
        let mut rate = 0.0;
        for (i, j, weight) in [
            (x0, y0, (1.0 - dx) * (1.0 - dy)),
            (x1, y0, dx * (1.0 - dy)),
            (x0, y1, (1.0 - dx) * dy),
            (x1, y1, dx * dy),
        ] {
            let index = j * self.width + i;
            if self.kind[index] == Some(kind) && self.rate[index].is_finite() {
                rate += self.rate[index] * weight;
            }
        }
        Some((rate, kind))
    }
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct ModelLoop {
    pub region: Region,
    pub hours: u32,
    pub run: i64,
    pub fetched_at: i64,
    pub skipped: usize,
    frames: Vec<ModelFrame>,
}

impl ModelLoop {
    /// Rough memory held by the loop's decoded fields (for the memory report in the dev log).
    pub fn approx_bytes(&self) -> usize {
        let v = |o: &Option<Vec<f32>>| o.as_ref().map_or(0, |v| v.len() * 4);
        self.frames
            .iter()
            .map(|f| f.rate.len() * 4 + f.kind.len() * 2 + v(&f.temperature) + v(&f.reflectivity) + v(&f.apcp) + f.surface.iter().map(v).sum::<usize>())
            .sum()
    }

    pub fn pin(&self) -> RunPin { RunPin { run: self.run, start: self.start_time() } }

    pub fn start_time(&self) -> i64 {
        self.frames[0].time
    }

    /// First frame time (Unix s) at or after `from` with precipitation at a point: snow only
    /// (`snow`, the arrival or changeover to snow) or any type, at `min_rate` or more
    /// (CWXB-233 arrival map). None: not in this loop.
    pub fn first_arrival(&self, lat: f64, lon: f64, from: i64, snow: bool, min_rate: f32) -> Option<i64> {
        self.frames
            .iter()
            .filter(|frame| frame.time >= from && frame.has_product(Product::Precipitation))
            .find(|frame| frame.sample(lat, lon).is_some_and(|(rate, kind)| rate >= min_rate && (!snow || kind == PrecipKind::Snow)))
            .map(|frame| frame.time)
    }

    pub fn timeline_hours(&self, span: u32, product: Product) -> impl Iterator<Item = u32> + '_ {
        self.frames.iter().filter(move |frame| frame.has_product(product))
            .map(|frame| ((frame.time - self.start_time()) / 3600) as u32)
            .take_while(move |&hour| hour <= span)
    }

    pub fn exact_frame(&self, valid: i64) -> Option<&ModelFrame> {
        self.frames.binary_search_by_key(&valid, |frame| frame.time).ok().map(|index| &self.frames[index])
    }

    pub fn frame(&self, hour: f32, span: u32, product: Product) -> Option<&ModelFrame> {
        let valid = self.start_time() + (hour.clamp(0.0, span as f32) * 3600.0).round() as i64;
        let at = self.frames.partition_point(|frame| frame.time <= valid);
        let end = self.start_time() + i64::from(span) * 3600;
        self.frames[..at].iter().rev().find(|frame| frame.has_product(product))
            .or_else(|| self.frames[at..].iter().take_while(|frame| frame.time <= end)
                .find(|frame| frame.has_product(product)))
    }
}

fn decode(bytes: &[u8], time: i64) -> Result<ModelFrame> {
    let message = grib::from_reader(std::io::Cursor::new(bytes))?;
    let mut fields: [Option<Vec<f32>>; 14] = Default::default();
    let mut grid = None;
    let mut instantaneous_rate = false;
    for (_, field) in message.iter() {
        if field.indicator().discipline != 0 {
            continue;
        }
        let def = field.prod_def();
        let instantaneous = def.prod_tmpl_num() == 0;
        // Surface type and value of the first fixed surface (103 = height above ground,
        // 1 = ground, 101 = mean sea level).
        let level_is = |kind: u8, value: f64| def.fixed_surfaces().is_some_and(|(level, _)| {
            level.surface_type == kind && (kind == 1 || kind == 101 || (level.value() as f64 - value).abs() < 0.01)
        });
        let slot = match (def.parameter_category(), def.parameter_number()) {
            (Some(1), Some(7)) if instantaneous || fields[0].is_none() => 0,
            (Some(16), Some(196)) => 6,
            // APCP. NOAA ships two records per lead: the 6-hour bucket and the run total from
            // hour 0 (identical at f003/f006). The run total contains the bucket, so the
            // point-wise maximum is the run total in every case.
            (Some(1), Some(8)) => 7,
            (Some(0), Some(6)) if level_is(103, 2.0) => 8,
            (Some(1), Some(1)) if level_is(103, 2.0) => 9,
            (Some(2), Some(2)) if level_is(103, 10.0) => 10,
            (Some(2), Some(3)) if level_is(103, 10.0) => 11,
            (Some(2), Some(22)) if level_is(1, 0.0) => 12,
            (Some(3), Some(1)) if level_is(101, 0.0) => 13,
            (Some(1), Some(33 | 192)) => 1,
            (Some(1), Some(34 | 193)) => 2,
            (Some(1), Some(35 | 194)) => 3,
            (Some(1), Some(36 | 195)) => 4,
            (Some(0), Some(0)) if def.fixed_surfaces().is_some_and(|(level, _)| {
                level.surface_type == 103 && level.value() == 2.0
            }) => 5,
            _ => continue,
        };
        let coordinates: Vec<_> = field
            .latlons()?
            .map(|(lat, lon)| (lat as f64, (lon as f64 + 180.0).rem_euclid(360.0) - 180.0))
            .collect();
        ensure!(
            !coordinates.is_empty() && coordinates.len() <= 120_000,
            "Invalid GFS region size"
        );
        let north = coordinates
            .iter()
            .map(|p| p.0)
            .fold(f64::NEG_INFINITY, f64::max);
        let south = coordinates
            .iter()
            .map(|p| p.0)
            .fold(f64::INFINITY, f64::min);
        let east = coordinates
            .iter()
            .map(|p| p.1)
            .fold(f64::NEG_INFINITY, f64::max);
        let west = coordinates
            .iter()
            .map(|p| p.1)
            .fold(f64::INFINITY, f64::min);
        let width = ((east - west) / RESOLUTION).round() as usize + 1;
        let height = ((north - south) / RESOLUTION).round() as usize + 1;
        ensure!(
            width * height == coordinates.len(),
            "GFS region is not a rectangular 0.25° grid"
        );
        let geometry = (north, west, width, height);
        ensure!(
            grid.is_none() || grid == Some(geometry),
            "GFS fields have different grids"
        );
        grid = Some(geometry);
        let decoder = grib::Grib2SubmessageDecoder::from(field)?;
        let mut values = vec![f32::NAN; width * height];
        for ((lat, lon), value) in coordinates.into_iter().zip(decoder.dispatch()?) {
            let row = ((north - lat) / RESOLUTION).round() as usize;
            let col = ((lon - west) / RESOLUTION).round() as usize;
            values[row * width + col] = value;
        }
        if slot == 7 {
            if let Some(previous) = fields[7].take() {
                values = values.into_iter().zip(previous).map(|(a, b)| if a.is_nan() { b } else if b.is_nan() { a } else { a.max(b) }).collect();
            }
        }
        fields[slot] = Some(values);
        if slot == 0 {
            instantaneous_rate = instantaneous;
        }
    }
    let (north, west, width, height) = grid.context("GFS response has no precipitation fields")?;
    let [rate, rain, freezing, pellets, snow, temperature, reflectivity, apcp, dew, rh, u10, v10, gust, mslp] = fields;
    let surface = [dew, rh, u10, v10, gust, mslp];
    // kg/m² is mm of liquid water.
    let apcp = apcp.map(|v| v.into_iter().map(|mm| mm / 25.4).collect::<Vec<f32>>());
    let rate = rate.unwrap_or_default();
    let kind = if let (Some(rain), Some(freezing), Some(pellets), Some(snow)) = (rain, freezing, pellets, snow) {
        (0..rate.len())
        .map(|i| {
            if freezing[i] > 0.5 || pellets[i] > 0.5 || (rain[i] > 0.5 && snow[i] > 0.5) {
                Some(PrecipKind::Mix)
            } else if snow[i] > 0.5 {
                Some(PrecipKind::Snow)
            } else if rain[i] > 0.5 {
                Some(PrecipKind::Rain)
            } else {
                None
            }
        })
        .collect()
    } else {
        Vec::new()
    };
    // kg/m²/s equals mm/s of liquid water. Convert to inches of liquid equivalent per hour.
    let rate = rate.into_iter().map(|r| r * 3600.0 / 25.4).collect();
    Ok(ModelFrame {
        time,
        north,
        west,
        width,
        height,
        rate,
        instantaneous_rate,
        kind,
        temperature,
        reflectivity,
        apcp,
        surface,
        projected: None,
    })
}

/// `first`, then every whole multiple of `step` up to `last`, then `last`. Whole multiples stay
/// the same hours as time passes, so a refresh finds most of its files already saved.
fn aligned(first: i64, last: i64, step: i64) -> impl Iterator<Item = i64> {
    std::iter::once(first)
        .chain(((first.div_euclid(step) + 1) * step..last).step_by(step as usize))
        .chain(std::iter::once(last))
}

fn forecast_leads(first: i64, hours: u32) -> Vec<i64> {
    let step = match hours {
        0..=12 => 1,
        13..=48 => 3,
        49..=120 => 6,
        121..=240 => 12,
        _ => 24,
    };
    let last = (first + hours as i64).min(MAX_LEAD as i64);
    let last = if last > 120 { last / 3 * 3 } else { last };
    // NOAA publishes every third hour after hour 120. Keep the last published frame.
    let mut leads: Vec<_> = aligned(first, last, step as i64)
        .map(|lead| if lead > 120 { (lead + 2) / 3 * 3 } else { lead })
        .collect();
    leads.dedup();
    leads
}

/// Where a loop's files sit in the model cache. Direct NOMADS files (RAP / RRFS 3 km) hold the
/// whole CONUS field, so one entry serves every view; relay files are cut to the region.
fn cache_area(source: Source, region: Region) -> crate::model_cache::Box4 {
    if source.direct_model().is_some() { (0, 0, 0, 0) } else { region.cache_box() }
}

/// The newest run on disk for a region, if it is recent enough to show while a newer one loads.
pub fn saved_run(source: Source, region: Region) -> Option<i64> {
    let run = crate::model_cache::newest_run(source.cache_kind(), cache_area(source, region))?;
    (0..=36 * 3600).contains(&(chrono::Utc::now().timestamp() - run)).then_some(run)
}

/// Loads a loop. `saved`: build it only from this run's files on disk, with no network.
pub async fn fetch(base: &str, region: Region, hours: u32, source: Source, pin: Option<RunPin>, saved: Option<i64>) -> Result<ModelLoop> {
    region.validate(source)?;
    let base = format!("{}/api/weatherbroadcaster", base.trim_end_matches('/'));
    let now = chrono::Utc::now().timestamp();
    let (run, start) = if let Some(run) = saved {
        (run, now)
    } else if let Some(pin) = pin {
        ensure!((0..=72 * 3600).contains(&(now - pin.run)), "Pinned NOAA run has expired");
        (pin.run, pin.start)
    } else if let Some(model) = source.direct_model() {
        // Newest NOMADS run whose last file of this loop is out.
        (crate::grid::noaa::loop_run(model, hours.min(source.max_lead() as u32)).await?, now)
    } else {
        // Worked out here, the same rule as the relay's model-run route (which can time out).
        (crate::grid::noaa::cycle_run(now), now)
    };
    let first = ((start - run).div_euclid(3600)).max(1);
    let leads = match source {
        Source::Gfs => forecast_leads(first, hours),
        Source::Hrrr | Source::Rap | Source::Rrfs3 => aligned(first, (first + i64::from(hours)).min(source.max_lead()), if hours > 24 { 2 } else { 1 }).collect(),
        Source::Nbm => (((first + 5) / 6 * 6)..=(first + i64::from(hours)).min(source.max_lead()))
            .step_by(6).collect(),
    };
    let mut leads = leads;
    leads.dedup();
    let outcomes = stream::iter(leads)
        .map(|lead| {
            let url = format!(
                "{base}/model-frame?source={}&fields=standard&run={run}&lead={lead}&south={}&west={}&north={}&east={}",
                source.label().to_ascii_lowercase(), region.south, region.west, region.north, region.east
            );
            async move {
                let (kind, area) = (source.cache_kind(), cache_area(source, region));
                let bytes = match crate::model_cache::get(kind, area, run, lead) {
                    Some(bytes) => bytes::Bytes::from(bytes),
                    None if saved.is_some() => anyhow::bail!("not saved"),
                    None if source.direct_model().is_some() => {
                        let model = source.direct_model().context("direct model")?;
                        let bytes = crate::grid::noaa::reflectivity_file(model, run, lead, std::time::Duration::from_secs(35)).await?;
                        crate::model_cache::put(kind, area, run, lead, &bytes);
                        bytes
                    }
                    None => {
                        // NOAA directly first, the relay as the backup.
                        let label = source.label().to_ascii_lowercase();
                        let fields = if source == Source::Gfs { "standard" } else { "" };
                        let direct = crate::grid::noaa::nomads_filter_url(&label, fields, run, lead, region.south, region.west, region.north, region.east);
                        let relay_path = url.split("/api/weatherbroadcaster/").nth(1).unwrap_or_default().to_string();
                        let bytes = crate::grid::noaa::nomads_or_relay(direct, &relay_path, std::time::Duration::from_secs(35)).await?;
                        ensure!(bytes.len() <= 8 * 1024 * 1024, "GFS response too large");
                        crate::model_cache::put(kind, area, run, lead, &bytes);
                        bytes
                    }
                };
                tokio::task::spawn_blocking(move || {
                    let time = run + lead * 3600;
                    if source == Source::Gfs { return decode(&bytes, time); }
                    Ok(ModelFrame {
                        time, north: 0.0, west: 0.0, width: 0, height: 0,
                        rate: Vec::new(), instantaneous_rate: false, kind: Vec::new(), temperature: None, reflectivity: None, apcp: None, surface: Default::default(),
                        projected: Some({
                            let fields = projected::decode(&bytes, source, lead)?;
                            // Whole-CONUS RAP / RRFS fields: keep only the loop's region.
                            if source.direct_model().is_some() { fields.crop(region.south, region.west, region.north, region.east) } else { fields }
                        }),
                    })
                }).await?
            }
        })
        .buffer_unordered(2)
        .collect::<Vec<Result<ModelFrame>>>()
        .await;
    let mut first_error = None;
    let mut skipped = 0;
    let mut frames = Vec::new();
    for outcome in outcomes {
        match outcome {
            Ok(frame) => frames.push(frame),
            Err(error) => {
                skipped += 1;
                if first_error.is_none() { first_error = Some(error); }
            }
        }
    }
    if frames.len() < 2 {
        return Err(first_error.unwrap_or_else(|| anyhow::anyhow!("Fewer than two GFS frames returned")));
    }
    frames.sort_by_key(|f| f.time);
    // Total precipitation is measured from the first frame (now), never by adding buckets.
    if let Some(base) = frames[0].apcp.clone() {
        for frame in &mut frames {
            if let Some(total) = frame.apcp.as_mut().filter(|t| t.len() == base.len()) {
                for (value, start) in total.iter_mut().zip(&base) {
                    *value = (*value - start).max(0.0);
                }
            } else {
                frame.apcp = None;
            }
        }
    }
    ensure!(pin.is_none_or(|pin| pin.start == frames[0].time), "Pinned NOAA start frame is unavailable");
    Ok(ModelLoop {
        region,
        hours,
        run,
        fetched_at: now,
        skipped,
        frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temperature_interpolates_and_converts_kelvin_to_fahrenheit() {
        let frame = ModelFrame {
            time: 0,
            north: 40.0,
            west: -90.0,
            width: 2,
            height: 2,
            rate: vec![0.0; 4],
            instantaneous_rate: true,
            kind: vec![None; 4],
            temperature: Some(vec![273.15, 283.15, 283.15, 293.15]),
            reflectivity: None,
            apcp: None,
            surface: Default::default(),
            projected: None,
        };
        let sample = frame.temperature(39.875, -89.875).unwrap();
        assert!((sample - 50.0).abs() < 0.001);
        assert!(frame.temperature(39.0, -90.0).is_none());
    }

    /// An hour later, a 48-hour loop of the same run asks for the same hours except its ends.
    #[test]
    fn refreshed_loops_reuse_their_hours() {
        for step in [2, 3] {
            let a: Vec<i64> = aligned(7, 48, step).collect();
            let b: Vec<i64> = aligned(8, 48, step).collect();
            assert_eq!((a[0], b[0], a.last(), b.last()), (7, 8, Some(&48), Some(&48)));
            assert!(b.iter().skip(1).all(|lead| a.contains(lead)), "{a:?} {b:?}");
            assert!(a.windows(2).all(|w| w[0] < w[1] && w[1] - w[0] <= step));
        }
        assert_eq!(aligned(9, 12, 1).collect::<Vec<_>>(), [9, 10, 11, 12]);
    }

    /// Downloads a loop, then builds it again from disk alone (network, first part).
    #[test]
    #[ignore]
    fn saved_loop_live() {
        let base = crate::config::Settings::default().api_base;
        let view = GeoView { lat: 38.3, lon: -86.9, zoom: 7.0 };
        for source in Source::ALL {
            let region = Region::for_view(view).unwrap();
            let time = |saved| {
                let start = std::time::Instant::now();
                let model = crate::net::runtime().block_on(fetch(&base, region, 48, source, None, saved));
                (model, start.elapsed().as_secs_f32())
            };
            let (first, t1) = time(None);
            let first = match first {
                Ok(m) => m,
                Err(e) => { eprintln!("{}: not available: {e:#}", source.label()); continue; }
            };
            let (again, t2) = time(None);
            let (saved, t3) = time(Some(saved_run(source, region).expect("saved run")));
            let (again, saved) = (again.unwrap(), saved.unwrap());
            eprintln!("{}: {} frames, {} skipped, download {t1:.1} s, refresh {t2:.1} s, from disk {t3:.1} s", source.label(), first.frames.len(), first.skipped);
            assert_eq!((first.run, first.frames.len()), (saved.run, saved.frames.len()));
            assert!(again.frames.iter().zip(&saved.frames).all(|(a, b)| a.time == b.time && a.rate == b.rate));
        }
    }

    #[test]
    fn lead_schedule_reaches_the_end_of_noaa_run() {
        assert_eq!(forecast_leads(9, 3), [9, 10, 11, 12]);
        let full = forecast_leads(9, MAX_LEAD);
        assert_eq!(full.first(), Some(&9));
        assert_eq!(full.last(), Some(&384));
        assert!(full.windows(2).all(|w| w[0] < w[1]));
        assert!(full.iter().all(|&lead| lead <= 120 || lead % 3 == 0));
    }

    #[test]
    #[ignore = "requires real regional NOAA GRIB2 fixtures in CWX_HRRR_FIXTURE and CWX_NBM_FIXTURE"]
    fn decodes_projected_noaa_products() {
        for (variable, source, lead, slots) in [
            ("CWX_HRRR_FIXTURE", Source::Hrrr, 18, &[0][..]),
            ("CWX_NBM_FIXTURE", Source::Nbm, 24, &[1, 2, 3, 4, 5, 6, 7, 8][..]),
        ] {
            let bytes = std::fs::read(std::env::var_os(variable).unwrap()).unwrap();
            let fields = projected::decode(&bytes, source, lead).unwrap();
            for &slot in slots {
                let value = fields.sample(slot, 39.0, -87.0).expect("finite field at fixture location");
                if slot >= 7 { assert!((0.0..=100.0).contains(&value)); }
                assert!(fields.sample(slot, 0.0, 0.0).is_none());
            }
        }
    }

    #[test]
    #[ignore = "requires a NOMADS full-horizon subset in CWX_GFS_FULL_FIXTURE"]
    fn decodes_gfs_full_run_temperature_and_reflectivity() {
        let bytes = std::fs::read(std::env::var_os("CWX_GFS_FULL_FIXTURE").unwrap()).unwrap();
        let frame = decode(&bytes, 384 * 3600).unwrap();
        assert!(frame.temperature(39.0, -87.0).is_some());
        assert!(frame.value(Product::GfsReflectivity, 39.0, -87.0).is_some());
    }

    #[test]
    #[ignore = "requires a NOMADS GFS GRIB2 subset in CWX_GFS_FIXTURE"]
    fn decodes_noaa_precipitation_subset() {
        let bytes = std::fs::read(std::env::var_os("CWX_GFS_FIXTURE").unwrap()).unwrap();
        let frame = decode(&bytes, 3600).unwrap();
        assert_eq!(frame.time, 3600);
        assert!(frame.width > 1 && frame.height > 1);
        assert!(frame
            .rate
            .iter()
            .all(|value| value.is_finite() && *value >= 0.0));
        assert!(frame.kind.iter().any(Option::is_some));
        let i = frame.kind.iter().position(Option::is_some).unwrap();
        let lat = frame.north - (i / frame.width) as f64 * RESOLUTION;
        let lon = frame.west + (i % frame.width) as f64 * RESOLUTION;
        assert_eq!(
            frame.sample(lat, lon),
            Some((frame.rate[i], frame.kind[i].unwrap()))
        );
    }
}
