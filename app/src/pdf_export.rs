//! PDF export: one graphic, or a set of them (every graphic in a show), as a printable PDF for
//! EMAs, schools and sponsors. US Letter landscape, one graphic per page with its name above it
//! and the station and time below. Written by hand (JPEG images + the standard Helvetica font),
//! so no PDF library is needed.
use anyhow::Result;
use std::path::PathBuf;

/// Letter landscape in points.
const PAGE_W: f32 = 792.0;
const PAGE_H: f32 = 612.0;
const MARGIN: f32 = 36.0;

/// One page: a title and the rendered graphic.
pub struct Page {
    pub title: String,
    pub image: tiny_skia::Pixmap,
}

/// Text for a PDF string in WinAnsi (Helvetica's encoding): escape, map a few common symbols,
/// and drop anything the font can't show.
fn pdf_text(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for ch in s.chars() {
        match ch {
            '(' | ')' | '\\' => {
                out.push(b'\\');
                out.push(ch as u8);
            }
            '•' => out.push(0x95),
            '–' => out.push(0x96),
            '—' => out.push(0x97),
            '°' => out.push(0xB0),
            '‘' | '’' => out.push(b'\''),
            '“' | '”' => out.push(b'"'),
            c if (c as u32) >= 0x20 && (c as u32) < 0x7F => out.push(c as u8),
            c if (c as u32) >= 0xA0 && (c as u32) <= 0xFF => out.push(c as u32 as u8),
            _ => out.push(b'?'),
        }
    }
    out
}

/// JPEG bytes for a pixmap, flattened onto white (overlays have see-through areas).
fn jpeg(pm: &tiny_skia::Pixmap) -> Result<Vec<u8>> {
    // Premultiplied RGBA over white: c + (255 - a).
    let rgb: Vec<u8> = pm.data().chunks_exact(4).flat_map(|p| {
        let back = 255 - p[3];
        [p[0].saturating_add(back), p[1].saturating_add(back), p[2].saturating_add(back)]
    }).collect();
    let mut buf = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90);
    image::ImageEncoder::write_image(enc, &rgb, pm.width(), pm.height(), image::ExtendedColorType::Rgb8)
        .map_err(|e| anyhow::anyhow!("JPEG: {e}"))?;
    Ok(buf)
}

/// Build the PDF bytes.
pub fn build(pages: &[Page], footer: &str) -> Result<Vec<u8>> {
    anyhow::ensure!(!pages.is_empty(), "nothing to export");
    // Objects: 1 catalog, 2 pages, 3 font, then per page: page, contents, image.
    let mut objects: Vec<Vec<u8>> = Vec::new();
    let n = pages.len();
    let page_obj = |i: usize| 4 + i * 3;
    objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", page_obj(i))).collect();
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).into_bytes());
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec());
    for (i, page) in pages.iter().enumerate() {
        let (pw, ph) = (page.image.width() as f32, page.image.height() as f32);
        // Fit the image between the title (top) and footer (bottom).
        let (top, bottom) = (PAGE_H - MARGIN - 30.0, MARGIN + 22.0);
        let (box_w, box_h) = (PAGE_W - 2.0 * MARGIN, top - bottom);
        let scale = (box_w / pw).min(box_h / ph);
        let (w, h) = (pw * scale, ph * scale);
        let (x, y) = ((PAGE_W - w) / 2.0, bottom + (box_h - h) / 2.0);
        let mut content = Vec::new();
        content.extend_from_slice(format!("q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /Im0 Do Q\n").as_bytes());
        content.extend_from_slice(format!("BT /F1 18 Tf {MARGIN:.1} {:.1} Td (", PAGE_H - MARGIN - 14.0).as_bytes());
        content.extend(pdf_text(&page.title));
        content.extend_from_slice(b") Tj ET\n");
        content.extend_from_slice(format!("BT /F1 9 Tf {MARGIN:.1} {:.1} Td (", MARGIN).as_bytes());
        content.extend(pdf_text(&format!("{footer}   •   Page {} of {n}", i + 1)));
        content.extend_from_slice(b") Tj ET\n");
        let img = jpeg(&page.image)?;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] /Resources << /Font << /F1 3 0 R >> /XObject << /Im0 {} 0 R >> >> /Contents {} 0 R >>",
            page_obj(i) + 2,
            page_obj(i) + 1
        ).into_bytes());
        let mut c = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        c.extend(content);
        c.extend_from_slice(b"\nendstream");
        objects.push(c);
        let mut im = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            page.image.width(),
            page.image.height(),
            img.len()
        ).into_bytes();
        im.extend(img);
        im.extend_from_slice(b"\nendstream");
        objects.push(im);
    }
    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(obj);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    Ok(out)
}

/// Write the PDF to Exports and return its path.
pub fn export(pages: &[Page], name: &str, footer: &str) -> Result<PathBuf> {
    let dir = crate::library::exports_dir();
    std::fs::create_dir_all(&dir)?;
    let clean: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let path = dir.join(format!("{clean}_{}.pdf", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S")));
    std::fs::write(&path, build(pages, footer)?)?;
    Ok(path)
}

/// Footer line: station name and when it was made.
pub fn footer(settings: &crate::config::Settings) -> String {
    let station = settings.station_name.trim();
    let when = chrono::Local::now().format("%b %-d, %Y %-I:%M %p");
    if station.is_empty() { format!("Made {when}") } else { format!("{station}   •   Made {when}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builds_a_valid_two_page_pdf() {
        let mut a = tiny_skia::Pixmap::new(160, 90).unwrap();
        a.fill(tiny_skia::Color::from_rgba8(20, 60, 120, 255));
        let b = tiny_skia::Pixmap::new(90, 160).unwrap();
        let pdf = build(&[Page { title: "Today (High 54°F)".into(), image: a }, Page { title: "Overlay".into(), image: b }], "Test station").unwrap();
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(text.contains("/Count 2"));
        assert!(text.contains("Today \\(High 54"));
        // xref offsets point at the objects.
        // (Byte offsets: the lossy text above shifts once it reaches the JPEG data.)
        let xref_at: usize = text.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        assert!(pdf[xref_at..].starts_with(b"xref"));
        let table = String::from_utf8_lossy(&pdf[xref_at..]).to_string();
        let offsets: Vec<usize> = table.lines().skip(3).take(9).map(|l| l[..10].parse().unwrap()).collect();
        for (i, at) in offsets.iter().enumerate() {
            assert!(pdf[*at..].starts_with(format!("{} 0 obj", i + 1).as_bytes()), "object {} offset", i + 1);
        }
    }
}
