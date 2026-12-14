//! WPC 7-day rain forecast (QPF) as a shaded field for graphics: the "Tropical Rain Outlook"
//! and any rain-forecast map. Read straight from NOAA's map service
//! (`mapservices.weather.noaa.gov/vector/rest/services/precip/wpc_qpf`, layer 11 = 168 h,
//! Day 1-7). WPC's contours are nested polygons, one per amount; each map node takes the largest
//! amount whose polygon contains it. During a tropical storm WPC's QPF carries the storm's rain.

use anyhow::{Context, Result};

use super::chance_map::Field;

const SERVICE: &str = "https://mapservices.weather.noaa.gov/vector/rest/services/precip/wpc_qpf/MapServer/11/query";

/// Ray-casting point-in-ring test on (lon, lat) rings.
fn inside(ring: &[(f64, f64)], lon: f64, lat: f64) -> bool {
    let mut c = false;
    let n = ring.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (xi, yi) = ring[i];
        let (xj, yj) = ring[j];
        if (yi > lat) != (yj > lat) && lon < (xj - xi) * (lat - yi) / (yj - yi) + xi {
            c = !c;
        }
        j = i;
    }
    c
}

/// (amount in inches, outer rings) for each QPF polygon in a GeoJSON answer.
pub fn parse(json: &serde_json::Value) -> Vec<(f32, Vec<Vec<(f64, f64)>>)> {
    let ring = |r: &serde_json::Value| -> Vec<(f64, f64)> {
        r.as_array().map(|pts| pts.iter().filter_map(|p| Some((p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))).collect()).unwrap_or_default()
    };
    let mut out = Vec::new();
    for f in json.get("features").and_then(|f| f.as_array()).into_iter().flatten() {
        let qpf = f.pointer("/properties/qpf").and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())));
        let Some(qpf) = qpf else { continue };
        let geom = f.get("geometry");
        let rings: Vec<Vec<(f64, f64)>> = match geom.and_then(|g| g.get("type")).and_then(|t| t.as_str()) {
            Some("Polygon") => geom.and_then(|g| g.get("coordinates")).and_then(|c| c.as_array()).and_then(|c| c.first()).map(|r| vec![ring(r)]).unwrap_or_default(),
            Some("MultiPolygon") => geom
                .and_then(|g| g.get("coordinates"))
                .and_then(|c| c.as_array())
                .map(|polys| polys.iter().filter_map(|p| p.as_array().and_then(|p| p.first()).map(ring)).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        if !rings.is_empty() {
            out.push((qpf as f32, rings));
        }
    }
    out
}

/// Each node's amount: the largest polygon amount containing it (0 outside every polygon).
pub fn rasterize(polys: &[(f32, Vec<Vec<(f64, f64)>>)], bbox: (f64, f64, f64, f64), start: i64, end: i64) -> Field {
    let (nx, ny, points) = Field::nodes(bbox);
    let values = points
        .iter()
        .map(|&(lat, lon)| polys.iter().filter(|(_, rings)| rings.iter().any(|r| inside(r, lon, lat))).map(|(v, _)| *v).fold(0.0f32, f32::max))
        .collect();
    Field { bbox, nx, ny, values, run: start, start, end }
}

/// The 7-day rain forecast field around `bbox`.
pub async fn fetch(bbox: (f64, f64, f64, f64)) -> Result<Field> {
    let (w, s, e, n) = bbox;
    let url = format!(
        "{SERVICE}?where=1%3D1&outFields=qpf&geometry={w:.3},{s:.3},{e:.3},{n:.3}&geometryType=esriGeometryEnvelope&inSR=4326&spatialRel=esriSpatialRelIntersects&outSR=4326&geometryPrecision=3&f=geojson"
    );
    let bytes = super::chance_map::get(&url, None).await.context("WPC 7-day rain forecast")?;
    let json: serde_json::Value = serde_json::from_slice(&bytes).context("WPC QPF is not GeoJSON")?;
    let polys = parse(&json);
    let now = chrono::Utc::now().timestamp();
    Ok(rasterize(&polys, bbox, now, now + 7 * 86_400))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_contours_take_the_largest_amount() {
        let json = serde_json::json!({ "features": [
            { "properties": { "qpf": 1.0 }, "geometry": { "type": "Polygon", "coordinates": [[[-90.0, 36.0], [-84.0, 36.0], [-84.0, 40.0], [-90.0, 40.0], [-90.0, 36.0]]] } },
            { "properties": { "qpf": "2.5" }, "geometry": { "type": "MultiPolygon", "coordinates": [[[[-88.0, 37.0], [-86.0, 37.0], [-86.0, 39.0], [-88.0, 39.0], [-88.0, 37.0]]]] } },
        ]});
        let polys = parse(&json);
        assert_eq!(polys.len(), 2);
        let f = rasterize(&polys, (-91.0, 35.0, -83.0, 41.0), 0, 1);
        assert_eq!(f.at(-87.0, 38.0), Some(2.5));
        assert_eq!(f.at(-85.0, 38.0), Some(1.0));
        assert_eq!(f.at(-90.8, 40.8), Some(0.0));
    }

    /// Live check (network, --ignored): the 7-day forecast around the default home.
    #[test]
    #[ignore]
    fn live_wpc_qpf() {
        let f = crate::net::runtime().block_on(fetch((-88.5, 37.2, -85.4, 39.6))).unwrap();
        println!("max {:.2}\", home {:?}", f.values.iter().copied().fold(0.0, f32::max), f.at(-86.93, 38.39));
    }
}
