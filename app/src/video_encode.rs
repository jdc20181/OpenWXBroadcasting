//! H.264 video encoding for Go Live and recordings (CWXB-114 / 202).
//!
//! "auto" uses the graphics card's encoder (NVIDIA NVENC, Intel Quick Sync or AMD AMF, reached
//! through Windows Media Foundation) and falls back to the CPU encoder (OpenH264) when there is
//! none. Frames come in as RGBA at any size; [`scale_rgba`] resizes Program to the output size.

use anyhow::{anyhow, Result};

/// One encoded picture, ready for RTMP / MP4: NAL units with 4-byte length prefixes.
#[derive(Clone, Debug, Default)]
pub struct EncodedFrame {
    pub sps: Option<Vec<u8>>,
    pub pps: Option<Vec<u8>>,
    pub avcc: Vec<u8>,
    pub key: bool,
}

/// Splits an Annex B stream (start codes) into SPS, PPS and the length-prefixed picture.
pub fn annex_b_to_frame(annex_b: &[u8]) -> EncodedFrame {
    let mut f = EncodedFrame::default();
    for nal in split_annex_b(annex_b) {
        if nal.is_empty() {
            continue;
        }
        match nal[0] & 0x1F {
            7 => f.sps = Some(nal.to_vec()),
            8 => f.pps = Some(nal.to_vec()),
            9 => {} // access unit delimiter
            kind => {
                f.key |= kind == 5;
                f.avcc.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                f.avcc.extend_from_slice(nal);
            }
        }
    }
    f
}

/// NAL units of an Annex B stream, without their start codes.
pub fn split_annex_b(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push((i, i + 3));
            i += 3;
        } else if i + 4 <= data.len() && data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 0 && data[i + 3] == 1 {
            starts.push((i, i + 4));
            i += 4;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    for (n, &(_, body)) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map_or(data.len(), |&(next, _)| next);
        // Trailing zero bytes belong to the next start code.
        let mut e = end;
        while e > body && data[e - 1] == 0 && n + 1 < starts.len() {
            e -= 1;
        }
        out.push(&data[body..e]);
    }
    out
}

/// AVCDecoderConfigurationRecord for an RTMP / FLV video header.
pub fn avc_config(sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let mut body = vec![0x01, sps[1], sps[2], sps[3], 0xFF, 0xE1];
    body.extend_from_slice(&(sps.len() as u16).to_be_bytes());
    body.extend_from_slice(sps);
    body.push(0x01);
    body.extend_from_slice(&(pps.len() as u16).to_be_bytes());
    body.extend_from_slice(pps);
    body
}

/// Bitrate for a picture size and frame rate (bit/s): about what YouTube recommends.
pub fn video_bps(width: u32, height: u32, fps: u32) -> u32 {
    let pixels = width as u64 * height as u64;
    let base: u32 = if pixels <= 1280 * 720 {
        3_000_000
    } else if pixels <= 1920 * 1080 {
        4_500_000
    } else if pixels <= 2560 * 1440 {
        9_000_000
    } else {
        16_000_000
    };
    if fps > 30 { base / 2 * 3 } else { base }
}

/// Resizes an RGBA picture (Program is 1920x1080) to the output size; returns it as is when the
/// sizes match.
pub fn scale_rgba(rgba: &[u8], width: u32, height: u32, out_w: u32, out_h: u32) -> Result<std::borrow::Cow<'_, [u8]>> {
    if width == out_w && height == out_h {
        return Ok(std::borrow::Cow::Borrowed(rgba));
    }
    use fast_image_resize::{images::{Image, ImageRef}, FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
    let src = ImageRef::new(width, height, rgba, PixelType::U8x4).map_err(|e| anyhow!("scale: {e}"))?;
    let mut dst = Image::new(out_w, out_h, PixelType::U8x4);
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::CatmullRom));
    Resizer::new().resize(&src, &mut dst, &options).map_err(|e| anyhow!("scale: {e}"))?;
    Ok(std::borrow::Cow::Owned(dst.into_vec()))
}

/// RGBA to NV12 (BT.709, limited range), for the graphics card encoders.
pub fn rgba_to_nv12(rgba: &[u8], width: usize, height: usize, out: &mut Vec<u8>) {
    out.clear();
    out.resize(width * height * 3 / 2, 0);
    let (y_plane, uv_plane) = out.split_at_mut(width * height);
    for (row, y_row) in y_plane.chunks_exact_mut(width).enumerate() {
        let src = &rgba[row * width * 4..(row + 1) * width * 4];
        for (x, y) in y_row.iter_mut().enumerate() {
            let (r, g, b) = (src[x * 4] as i32, src[x * 4 + 1] as i32, src[x * 4 + 2] as i32);
            *y = ((47 * r + 157 * g + 16 * b + 128) / 256 + 16).clamp(16, 235) as u8;
        }
    }
    for cy in 0..height / 2 {
        let uv_row = &mut uv_plane[cy * width..(cy + 1) * width];
        for cx in 0..width / 2 {
            let (mut r, mut g, mut b) = (0i32, 0i32, 0i32);
            for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let i = ((cy * 2 + dy) * width + cx * 2 + dx) * 4;
                r += rgba[i] as i32;
                g += rgba[i + 1] as i32;
                b += rgba[i + 2] as i32;
            }
            let (r, g, b) = (r / 4, g / 4, b / 4);
            uv_row[cx * 2] = ((-26 * r - 87 * g + 112 * b + 128) / 256 + 128).clamp(16, 240) as u8;
            uv_row[cx * 2 + 1] = ((112 * r - 102 * g - 10 * b + 128) / 256 + 128).clamp(16, 240) as u8;
        }
    }
}

/// The H.264 encoder in use.
pub enum VideoEncoder {
    Software(Box<openh264::encoder::Encoder>),
    #[cfg(windows)]
    Hardware(Box<hw::MfEncoder>),
}

impl VideoEncoder {
    /// `kind`: "auto", "hardware" or "software" (Settings > Output > Video encoder).
    pub fn new(kind: &str, width: u32, height: u32, fps: u32, bps: u32) -> Result<Self> {
        #[cfg(windows)]
        if kind != "software" {
            match hw::MfEncoder::new(width, height, fps, bps) {
                Ok(e) => return Ok(Self::Hardware(Box::new(e))),
                Err(e) if kind == "hardware" => return Err(anyhow!("graphics card encoder: {e}")),
                Err(e) => log::info!("video: no graphics card encoder ({e}); using the CPU encoder"),
            }
        }
        #[cfg(not(windows))]
        if kind == "hardware" {
            return Err(anyhow!("graphics card encoding needs Windows; choose Auto or CPU"));
        }
        let _ = (width, height);
        use openh264::{
            encoder::{BitRate, Encoder, EncoderConfig, FrameRate},
            OpenH264API,
        };
        let config = EncoderConfig::new().bitrate(BitRate::from_bps(bps)).max_frame_rate(FrameRate::from_hz(fps as f32));
        let enc = Encoder::with_api_config(OpenH264API::from_source(), config).map_err(|e| anyhow!("H.264 encoder: {e}"))?;
        Ok(Self::Software(Box::new(enc)))
    }

    /// "graphics card" or "CPU", for the Live tab.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Software(_) => "CPU (OpenH264)",
            #[cfg(windows)]
            Self::Hardware(_) => "Graphics card",
        }
    }

    /// Encodes one RGBA picture. May return nothing (still working) or more than one frame.
    pub fn encode(&mut self, rgba: &[u8], width: u32, height: u32, force_key: bool) -> Result<Vec<EncodedFrame>> {
        match self {
            Self::Software(enc) => {
                use openh264::formats::{RgbaSliceU8, YUVBuffer};
                if force_key {
                    enc.force_intra_frame();
                }
                let yuv = YUVBuffer::from_rgb8_source(RgbaSliceU8::new(rgba, (width as usize, height as usize)));
                let annex_b = enc.encode(&yuv).map_err(|e| anyhow!("encode frame: {e}"))?.to_vec();
                Ok(vec![annex_b_to_frame(&annex_b)])
            }
            #[cfg(windows)]
            Self::Hardware(enc) => enc.encode(rgba, width, height, force_key),
        }
    }
}

#[cfg(windows)]
mod hw {
    //! Windows Media Foundation H.264 encoder MFT on the graphics card (asynchronous model).
    use super::{annex_b_to_frame, rgba_to_nv12, EncodedFrame};
    use anyhow::{anyhow, Result};
    use windows::core::Interface;
    use windows::Win32::{Media::MediaFoundation::*, System::Com::*};

    pub struct MfEncoder {
        mft: IMFTransform,
        events: IMFMediaEventGenerator,
        need_input: u32,
        provides_samples: bool,
        out_size: u32,
        frame: i64,
        fps: u32,
        nv12: Vec<u8>,
        /// SPS/PPS from the output type, for encoders that don't repeat them in the stream.
        header: Option<(Vec<u8>, Vec<u8>)>,
        sent_header: bool,
    }

    // The MFT is only used from the stream's own thread.
    unsafe impl Send for MfEncoder {}

    fn pack(hi: u32, lo: u32) -> u64 {
        ((hi as u64) << 32) | lo as u64
    }

    impl MfEncoder {
        pub fn new(width: u32, height: u32, fps: u32, bps: u32) -> Result<Self> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
                let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
                let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
                let mut count = 0u32;
                MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG(MFT_ENUM_FLAG_HARDWARE.0 | MFT_ENUM_FLAG_SORTANDFILTER.0), None, Some(&output), &mut list, &mut count)?;
                if count == 0 || list.is_null() {
                    return Err(anyhow!("no graphics card H.264 encoder found"));
                }
                let activates = std::slice::from_raw_parts(list, count as usize).to_vec();
                CoTaskMemFree(Some(list as *const _));
                let mut last = anyhow!("no graphics card H.264 encoder could start");
                for activate in activates.into_iter().flatten() {
                    match Self::open(&activate, width, height, fps, bps) {
                        Ok(e) => return Ok(e),
                        Err(e) => last = e,
                    }
                }
                Err(last)
            }
        }

        unsafe fn open(activate: &IMFActivate, width: u32, height: u32, fps: u32, bps: u32) -> Result<Self> {
            unsafe {
                let mft: IMFTransform = activate.ActivateObject()?;
                let attrs = mft.GetAttributes()?;
                if attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                    attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
                }
                let out_type = MFCreateMediaType()?;
                out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
                out_type.SetUINT32(&MF_MT_AVG_BITRATE, bps)?;
                out_type.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
                out_type.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
                out_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
                out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main.0 as u32)?;
                // A key frame every 2 seconds, as the streaming platforms ask.
                out_type.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, fps * 2)?;
                mft.SetOutputType(0, &out_type, 0)?;
                let in_type = MFCreateMediaType()?;
                in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
                in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
                in_type.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
                in_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
                in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                mft.SetInputType(0, &in_type, 0)?;
                let header = mft.GetOutputCurrentType(0).ok().and_then(|t| sequence_header(&t));
                let info = mft.GetOutputStreamInfo(0)?;
                let provides_samples = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
                let events: IMFMediaEventGenerator = mft.cast()?;
                mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
                mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
                Ok(Self {
                    mft,
                    events,
                    need_input: 0,
                    provides_samples,
                    out_size: info.cbSize.max(width * height),
                    frame: 0,
                    fps: fps.max(1),
                    nv12: Vec::new(),
                    header,
                    sent_header: false,
                })
            }
        }

        /// Handles one encoder event; returns false when there was none (only with `no_wait`).
        unsafe fn pump(&mut self, no_wait: bool, out: &mut Vec<EncodedFrame>) -> Result<bool> {
            unsafe {
                let flags = if no_wait { MF_EVENT_FLAG_NO_WAIT } else { MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0) };
                let event = match self.events.GetEvent(flags) {
                    Ok(e) => e,
                    Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => return Ok(false),
                    Err(e) => return Err(e.into()),
                };
                let kind = event.GetType()?;
                if kind == METransformNeedInput.0 as u32 {
                    self.need_input += 1;
                } else if kind == METransformHaveOutput.0 as u32 {
                    self.take_output(out)?;
                }
                Ok(true)
            }
        }

        unsafe fn take_output(&mut self, out: &mut Vec<EncodedFrame>) -> Result<()> {
            unsafe {
                let sample = if self.provides_samples {
                    None
                } else {
                    let s = MFCreateSample()?;
                    s.AddBuffer(&MFCreateMemoryBuffer(self.out_size)?)?;
                    Some(s)
                };
                let mut data = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, pSample: std::mem::ManuallyDrop::new(sample), dwStatus: 0, pEvents: std::mem::ManuallyDrop::new(None) }];
                let mut status = 0u32;
                let result = self.mft.ProcessOutput(0, &mut data, &mut status);
                let sample = std::mem::ManuallyDrop::take(&mut data[0].pSample);
                let _ = std::mem::ManuallyDrop::take(&mut data[0].pEvents);
                match result {
                    Ok(()) => {}
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        // The encoder picked its final output type: take its headers and go on.
                        if let Ok(t) = self.mft.GetOutputAvailableType(0, 0) {
                            let _ = self.mft.SetOutputType(0, &t, 0);
                            self.header = sequence_header(&t).or(self.header.take());
                        }
                        return Ok(());
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    Err(e) => return Err(e.into()),
                }
                let Some(sample) = sample else { return Ok(()) };
                let buffer = sample.ConvertToContiguousBuffer()?;
                let mut p = std::ptr::null_mut();
                let mut len = 0u32;
                buffer.Lock(&mut p, None, Some(&mut len))?;
                let bytes = std::slice::from_raw_parts(p, len as usize).to_vec();
                buffer.Unlock()?;
                let mut frame = annex_b_to_frame(&bytes);
                frame.key |= sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
                if frame.key && (frame.sps.is_none() || frame.pps.is_none()) {
                    if let Some((sps, pps)) = &self.header {
                        frame.sps.get_or_insert_with(|| sps.clone());
                        frame.pps.get_or_insert_with(|| pps.clone());
                    }
                }
                if frame.sps.is_some() {
                    self.sent_header = true;
                }
                out.push(frame);
                Ok(())
            }
        }

        pub fn encode(&mut self, rgba: &[u8], width: u32, height: u32, force_key: bool) -> Result<Vec<EncodedFrame>> {
            let _ = force_key; // key frames come every 2 s (MF_MT_MAX_KEYFRAME_SPACING)
            let mut out = Vec::new();
            unsafe {
                // Wait until the encoder asks for input (handling its output meanwhile).
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while self.need_input == 0 {
                    if std::time::Instant::now() > deadline {
                        return Err(anyhow!("the graphics card encoder stopped answering"));
                    }
                    if !self.pump(true, &mut out)? {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                }
                rgba_to_nv12(rgba, width as usize, height as usize, &mut self.nv12);
                let buffer = MFCreateMemoryBuffer(self.nv12.len() as u32)?;
                let mut p = std::ptr::null_mut();
                buffer.Lock(&mut p, None, None)?;
                std::ptr::copy_nonoverlapping(self.nv12.as_ptr(), p, self.nv12.len());
                buffer.Unlock()?;
                buffer.SetCurrentLength(self.nv12.len() as u32)?;
                let sample = MFCreateSample()?;
                sample.AddBuffer(&buffer)?;
                sample.SetSampleTime(self.frame * 10_000_000 / self.fps as i64)?;
                sample.SetSampleDuration(10_000_000 / self.fps as i64)?;
                self.frame += 1;
                self.mft.ProcessInput(0, &sample, 0)?;
                self.need_input -= 1;
                // Collect whatever is ready now, without waiting.
                while self.pump(true, &mut out)? {}
            }
            Ok(out)
        }
    }

    impl Drop for MfEncoder {
        fn drop(&mut self) {
            unsafe {
                let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
                let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
                let _ = MFShutdown();
            }
        }
    }

    /// SPS and PPS from MF_MT_MPEG_SEQUENCE_HEADER (Annex B), if the encoder sets it.
    fn sequence_header(t: &IMFMediaType) -> Option<(Vec<u8>, Vec<u8>)> {
        unsafe {
            let size = t.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER).ok()?;
            let mut blob = vec![0u8; size as usize];
            t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut blob, None).ok()?;
            let f = annex_b_to_frame(&blob);
            Some((f.sps?, f.pps?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annex_b_splits_into_sps_pps_and_picture() {
        let stream = [0, 0, 0, 1, 0x67, 1, 2, 3, 0, 0, 0, 1, 0x68, 4, 5, 0, 0, 1, 0x65, 9, 9, 9];
        let f = annex_b_to_frame(&stream);
        assert_eq!(f.sps.as_deref(), Some(&[0x67, 1, 2, 3][..]));
        assert_eq!(f.pps.as_deref(), Some(&[0x68, 4, 5][..]));
        assert!(f.key);
        assert_eq!(f.avcc, vec![0, 0, 0, 4, 0x65, 9, 9, 9]);
        let p = annex_b_to_frame(&[0, 0, 1, 0x41, 7]);
        assert!(!p.key && p.sps.is_none());
    }

    #[test]
    fn bitrate_grows_with_size_and_rate() {
        assert_eq!(video_bps(1920, 1080, 30), 4_500_000);
        assert!(video_bps(3840, 2160, 30) > video_bps(2560, 1440, 30));
        assert!(video_bps(1280, 720, 30) < video_bps(1920, 1080, 30));
        assert!(video_bps(1920, 1080, 60) > video_bps(1920, 1080, 30));
    }

    #[test]
    fn scaling_to_4k_and_nv12_layout() {
        let (w, h) = (192, 108);
        let rgba: Vec<u8> = (0..w * h).flat_map(|_| [255u8, 255, 255, 255]).collect();
        let big = scale_rgba(&rgba, w, h, 384, 216).unwrap();
        assert_eq!(big.len(), 384 * 216 * 4);
        assert!(big.chunks(4).all(|p| p[0] > 250), "white stays white");
        let same = scale_rgba(&rgba, w, h, w, h).unwrap();
        assert!(matches!(same, std::borrow::Cow::Borrowed(_)));
        let mut nv12 = Vec::new();
        rgba_to_nv12(&rgba, w as usize, h as usize, &mut nv12);
        assert_eq!(nv12.len(), (w * h * 3 / 2) as usize);
        assert!(nv12[..(w * h) as usize].iter().all(|&y| y == 235), "white is Y 235");
        assert!(nv12[(w * h) as usize..].iter().all(|&c| (127..=129).contains(&c)), "white has no colour");
    }

    /// Runs on this PC's graphics card when it has an H.264 encoder (skips otherwise).
    #[test]
    #[cfg(windows)]
    fn hardware_encoder_makes_key_frames_when_present() {
        let Ok(mut enc) = hw::MfEncoder::new(640, 360, 30, 1_000_000) else { return };
        let rgba = vec![128u8; 640 * 360 * 4];
        let mut frames = Vec::new();
        for _ in 0..40 {
            frames.extend(enc.encode(&rgba, 640, 360, false).expect("encode"));
        }
        assert!(!frames.is_empty(), "the encoder returned pictures");
        assert!(frames.iter().any(|f| f.key && f.sps.is_some() && f.pps.is_some()), "a key frame with headers");
    }
}
