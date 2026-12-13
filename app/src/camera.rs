//! Presenter webcam on Program (CWXB-188). Off by default. A camera is read on its own thread
//! through Windows Media Foundation (no extra software), converted to RGBA, and the compositor
//! draws the newest picture in a corner box (Settings > On-air & output > Presenter webcam).

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread::JoinHandle,
    time::Instant,
};

use tiny_skia::{FillRule, Mask, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Transform};

/// One camera picture, RGBA, premultiplied (opaque, so the same).
#[derive(Clone)]
pub struct CameraFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    pub at: Instant,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CameraInfo {
    pub name: String,
    /// Windows' device id (stable across restarts).
    pub id: String,
}

struct Running {
    id: String,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    running: Option<Running>,
    latest: Option<CameraFrame>,
    error: Option<String>,
}

fn shared() -> &'static Mutex<Shared> {
    static S: OnceLock<Mutex<Shared>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Shared::default()))
}

/// The newest picture (None when the webcam is off or has no picture yet).
pub fn latest() -> Option<CameraFrame> {
    shared().lock().ok()?.latest.clone()
}

/// Why the camera isn't showing, if it failed.
pub fn error() -> Option<String> {
    shared().lock().ok()?.error.clone()
}

/// Starts the chosen camera (or the first one when `id` is empty), or stops it with `on = false`.
/// Cheap to call every tick: it only acts when something changed.
pub fn ensure(on: bool, id: &str) {
    let Ok(mut s) = shared().lock() else { return };
    let same = s.running.as_ref().is_some_and(|r| r.id == id);
    if on && same {
        return;
    }
    if let Some(mut r) = s.running.take() {
        r.stop.store(true, Ordering::Relaxed);
        if let Some(h) = r.handle.take() {
            std::thread::spawn(move || {
                let _ = h.join();
            });
        }
        s.latest = None;
    }
    if !on {
        s.error = None;
        return;
    }
    s.error = None;
    let stop = Arc::new(AtomicBool::new(false));
    let (st, wanted) = (stop.clone(), id.to_string());
    let handle = std::thread::Builder::new()
        .name("webcam".into())
        .spawn(move || {
            if let Err(e) = capture(&wanted, &st) {
                log::warn!("webcam: {e}");
                if let Ok(mut s) = shared().lock() {
                    s.error = Some(e.to_string());
                    s.latest = None;
                }
            }
        })
        .ok();
    s.running = Some(Running { id: id.to_string(), stop, handle });
}

/// Cameras Windows knows about.
pub fn list() -> Vec<CameraInfo> {
    #[cfg(windows)]
    {
        mf::list().unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

fn capture(id: &str, stop: &AtomicBool) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        mf::capture(id, stop, |frame| {
            if let Ok(mut s) = shared().lock() {
                s.latest = Some(frame);
            }
        })
    }
    #[cfg(not(windows))]
    {
        let _ = (id, stop);
        anyhow::bail!("the webcam needs Windows for now")
    }
}

// ------------------------------------------------------------------ drawing ---

/// Where the box goes: (x, y, w, h) in a `fw` x `fh` frame. `size` is the box width as a share
/// of the frame width; the box keeps the camera's shape (16:9 if unknown); `circle` is square.
pub fn box_rect(corner: &str, size: f32, circle: bool, cam_aspect: f32, fw: f32, fh: f32) -> (f32, f32, f32, f32) {
    let w = fw * size.clamp(0.1, 0.5);
    let h = if circle { w } else { w / cam_aspect.max(0.1) };
    let margin = 40.0;
    // Bottom corners clear the crawl / lower-third band.
    let bottom = fh - h - 130.0;
    let (x, y) = match corner {
        "top-left" => (margin, 150.0),
        "top-right" => (fw - w - margin, 150.0),
        "bottom-left" => (margin, bottom),
        _ => (fw - w - margin, bottom),
    };
    (x, y.max(margin), w, h)
}

/// Draws the camera picture into `pm`: cropped to fill the box (never stretched), with rounded
/// corners or a circle, a thin border in `border` and a soft shadow.
pub fn draw(pm: &mut Pixmap, frame: &CameraFrame, corner: &str, size: f32, shape: &str, border: tiny_skia::Color) {
    let circle = shape == "circle";
    let (fw, fh) = (pm.width() as f32, pm.height() as f32);
    let aspect = frame.width as f32 / frame.height.max(1) as f32;
    let (x, y, w, h) = box_rect(corner, size, circle, aspect, fw, fh);
    let Some(src) = Pixmap::from_vec(frame.rgba.as_ref().clone(), tiny_skia::IntSize::from_wh(frame.width, frame.height).unwrap_or(tiny_skia::IntSize::from_wh(1, 1).unwrap())) else { return };
    // Cover: scale so the picture fills the box, centred.
    let scale = (w / frame.width as f32).max(h / frame.height as f32);
    let (dw, dh) = (frame.width as f32 * scale, frame.height as f32 * scale);
    let (ox, oy) = (x + (w - dw) / 2.0, y + (h - dh) / 2.0);
    let radius = match shape {
        "circle" => w / 2.0,
        "square" => 0.0,
        _ => 18.0,
    };
    let outline = |grow: f32| {
        let mut pb = PathBuilder::new();
        if circle {
            pb.push_circle(x + w / 2.0, y + h / 2.0, w / 2.0 + grow);
            pb.finish()
        } else {
            crate::gfx::render::rounded_rect(x - grow, y - grow, w + 2.0 * grow, h + 2.0 * grow, radius + grow)
        }
    };
    let Some(path) = outline(0.0) else { return };
    let mut shadow = Paint::default();
    shadow.set_color(tiny_skia::Color::from_rgba8(0, 0, 0, 120));
    pm.fill_path(&path, &shadow, FillRule::Winding, Transform::from_translate(4.0, 6.0), None);
    let Some(mut mask) = Mask::new(pm.width(), pm.height()) else { return };
    mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
    pm.draw_pixmap(0, 0, src.as_ref(), &PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() }, Transform::from_row(scale, 0.0, 0.0, scale, ox, oy), Some(&mask));
    let mut edge = Paint::default();
    edge.set_color(border);
    edge.anti_alias = true;
    let stroke = tiny_skia::Stroke { width: 4.0, ..Default::default() };
    pm.stroke_path(&path, &edge, &stroke, Transform::identity(), None);
    let _ = Rect::from_xywh(0.0, 0.0, 1.0, 1.0);
}

#[cfg(windows)]
mod mf {
    use super::{CameraFrame, CameraInfo};
    use anyhow::{anyhow, Result};
    use std::sync::{atomic::AtomicBool, atomic::Ordering, Arc};
    use windows::core::{Interface, PWSTR};
    use windows::Win32::{Media::MediaFoundation::*, System::Com::*};

    unsafe fn devices() -> Result<Vec<IMFActivate>> {
        unsafe {
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 1)?;
            let attrs = attrs.ok_or_else(|| anyhow!("no attributes"))?;
            attrs.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
            let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count = 0u32;
            MFEnumDeviceSources(&attrs, &mut list, &mut count)?;
            if list.is_null() {
                return Ok(Vec::new());
            }
            let out = std::slice::from_raw_parts(list, count as usize).iter().flatten().cloned().collect();
            for i in 0..count as usize {
                std::ptr::drop_in_place(list.add(i));
            }
            CoTaskMemFree(Some(list as *const _));
            Ok(out)
        }
    }

    unsafe fn string(a: &IMFActivate, key: &windows::core::GUID) -> String {
        unsafe {
            let mut p = PWSTR::null();
            let mut len = 0u32;
            if a.GetAllocatedString(key, &mut p, &mut len).is_err() || p.is_null() {
                return String::new();
            }
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        }
    }

    fn startup() -> Result<()> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        }
        Ok(())
    }

    pub fn list() -> Result<Vec<CameraInfo>> {
        startup()?;
        unsafe {
            let out = devices()?
                .iter()
                .map(|a| CameraInfo { name: string(a, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME), id: string(a, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK) })
                .collect();
            Ok(out)
        }
    }

    pub fn capture(id: &str, stop: &AtomicBool, mut on_frame: impl FnMut(CameraFrame)) -> Result<()> {
        startup()?;
        unsafe {
            let all = devices()?;
            let activate = all
                .iter()
                .find(|a| !id.is_empty() && string(a, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK) == id)
                .or_else(|| all.first())
                .ok_or_else(|| anyhow!("no camera found"))?;
            let source: IMFMediaSource = activate.ActivateObject()?;
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 1)?;
            let attrs = attrs.ok_or_else(|| anyhow!("no attributes"))?;
            // Lets Windows convert whatever the camera sends (MJPEG, NV12, YUY2) to RGB.
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromMediaSource(&source, &attrs)?;
            let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let want = MFCreateMediaType()?;
            want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(stream, None, &want)?;
            let current = reader.GetCurrentMediaType(stream)?;
            let size = current.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (w, h) = ((size >> 32) as u32, (size & 0xFFFF_FFFF) as u32);
            if w == 0 || h == 0 {
                return Err(anyhow!("the camera reported no picture size"));
            }
            log::info!("webcam: {w}x{h}");
            let mut rgba = vec![0u8; (w * h * 4) as usize];
            while !stop.load(Ordering::Relaxed) {
                let mut flags = 0u32;
                let mut sample: Option<IMFSample> = None;
                reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
                if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 | MF_SOURCE_READERF_ERROR.0 as u32) != 0 {
                    return Err(anyhow!("the camera stopped sending pictures"));
                }
                let Some(sample) = sample else { continue };
                let buffer = sample.ConvertToContiguousBuffer()?;
                // 2D lock gives the true first row and pitch (RGB32 is often stored bottom-up).
                if let Ok(b2) = buffer.cast::<IMF2DBuffer>() {
                    let mut scan0 = std::ptr::null_mut();
                    let mut pitch = 0i32;
                    b2.Lock2D(&mut scan0, &mut pitch)?;
                    for row in 0..h as isize {
                        let src = std::slice::from_raw_parts(scan0.offset(row * pitch as isize), (w * 4) as usize);
                        let dst = &mut rgba[(row as usize * w as usize * 4)..((row as usize + 1) * w as usize * 4)];
                        for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                            d[0] = s[2];
                            d[1] = s[1];
                            d[2] = s[0];
                            d[3] = 255;
                        }
                    }
                    b2.Unlock2D()?;
                } else {
                    let mut p = std::ptr::null_mut();
                    let mut len = 0u32;
                    buffer.Lock(&mut p, None, Some(&mut len))?;
                    let src = std::slice::from_raw_parts(p, (len as usize).min(rgba.len()));
                    for (d, s) in rgba.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                        d[0] = s[2];
                        d[1] = s[1];
                        d[2] = s[0];
                        d[3] = 255;
                    }
                    buffer.Unlock()?;
                }
                on_frame(CameraFrame { width: w, height: h, rgba: Arc::new(rgba.clone()), at: std::time::Instant::now() });
            }
            let _ = source.Shutdown();
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_sits_in_its_corner_clear_of_the_crawl() {
        let (x, y, w, h) = box_rect("bottom-right", 0.25, false, 16.0 / 9.0, 1920.0, 1080.0);
        assert_eq!(w, 480.0);
        assert!((h - 270.0).abs() < 0.01);
        assert!(x + w <= 1920.0 - 39.0 && y + h <= 1080.0 - 129.0, "clear of the crawl band");
        let (x, y, w, h) = box_rect("top-left", 0.2, true, 16.0 / 9.0, 1920.0, 1080.0);
        assert_eq!((x, y), (40.0, 150.0), "under the title row");
        assert_eq!(w, h, "a circle is square");
    }

    #[test]
    fn draws_a_frame_into_the_box() {
        let mut pm = Pixmap::new(1920, 1080).unwrap();
        let frame = CameraFrame { width: 64, height: 36, rgba: Arc::new([200u8, 30, 30, 255].repeat(64 * 36)), at: Instant::now() };
        draw(&mut pm, &frame, "bottom-right", 0.25, "rounded", tiny_skia::Color::WHITE);
        let (x, y, w, h) = box_rect("bottom-right", 0.25, false, 64.0 / 36.0, 1920.0, 1080.0);
        let px = pm.pixel((x + w / 2.0) as u32, (y + h / 2.0) as u32).unwrap();
        assert!(px.red() > 150 && px.green() < 80, "camera picture in the middle of the box");
        assert_eq!(pm.pixel(10, 10).unwrap().alpha(), 0, "nothing outside the box");
    }

    /// Lists this PC's cameras (prints them; passes with none).
    #[test]
    fn lists_cameras() {
        for c in list() {
            println!("camera: {} ({})", c.name, c.id.len());
        }
    }
}
