//! SVG pictures, drawn to pixels at the size they are shown. Nothing outside the file is read:
//! links to other files and addresses are left out.

use std::sync::{Arc, OnceLock};

use resvg::{tiny_skia, usvg};

/// Largest SVG read, after unpacking an `.svgz`.
const MAX_BYTES: usize = 32 << 20;

/// Is this an SVG document (plain or gzipped)? Looks at the start only.
pub fn is_svg(bytes: &[u8]) -> bool {
    let head = bytes.get(..4096).unwrap_or(bytes);
    head.starts_with(&[0x1f, 0x8b]) || head.windows(4).any(|w| w == b"<svg") || head.windows(5).any(|w| w == b":svg ")
}

/// The computer's fonts, read the first time an SVG with text is drawn.
fn fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone()
}

fn tree(bytes: &[u8]) -> Option<usvg::Tree> {
    if bytes.len() > MAX_BYTES || !is_svg(bytes) {
        return None;
    }
    let mut opt = usvg::Options { font_family: "Liberation Sans".into(), ..Default::default() };
    opt.image_href_resolver.resolve_string = Box::new(|_, _| None);
    if bytes.starts_with(&[0x1f, 0x8b]) || bytes.windows(5).any(|w| w == b"<text") {
        opt.fontdb = fonts();
    }
    usvg::Tree::from_data(bytes, &opt).ok()
}

/// The size an SVG gives itself, in 96-dpi pixels.
pub fn size(bytes: &[u8]) -> Option<(f64, f64)> {
    let s = tree(bytes)?.size();
    Some((f64::from(s.width()), f64::from(s.height())))
}

/// The SVG with its longer side `side` pixels.
pub fn rasterize(bytes: &[u8], side: u32) -> Option<image::RgbaImage> {
    let tree = tree(bytes)?;
    let (w, h) = (tree.size().width(), tree.size().height());
    let k = side.clamp(1, 8192) as f32 / w.max(h);
    if !(k.is_finite() && k > 0.0) {
        return None;
    }
    let (pw, ph) = (((w * k).round() as u32).max(1), ((h * k).round() as u32).max(1));
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(pw as f32 / w, ph as f32 / h), &mut pixmap.as_mut());
    let straight = pixmap.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    });
    image::RgbaImage::from_raw(pw, ph, straight.collect())
}

/// The ordinary picture kept beside an SVG for programs that don't draw one: its PNG bytes, the
/// longer side at least three times its own size and between 512 and 2,048 pixels.
pub fn fallback_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let (w, h) = size(bytes)?;
    let img = rasterize(bytes, (w.max(h) * 3.0).clamp(512.0, 2048.0) as u32)?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOGO: &[u8] = br##"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
        <rect width="40" height="20" fill="#0047FF"/><circle cx="10" cy="10" r="5" fill="#fff"/>
        <image href="/etc/hosts" width="10" height="10"/></svg>"##;

    #[test]
    fn an_svg_is_drawn_at_the_size_asked_for() {
        assert_eq!(size(LOGO), Some((40.0, 20.0)));
        let img = rasterize(LOGO, 400).unwrap();
        assert_eq!(img.dimensions(), (400, 200));
        assert_eq!((img.get_pixel(300, 100).0, img.get_pixel(100, 100).0), ([0, 71, 255, 255], [255; 4]));
        let png = image::load_from_memory(&fallback_png(LOGO).unwrap()).unwrap();
        assert_eq!((png.width(), png.height()), (512, 256));
        assert!(rasterize(b"<svg", 64).is_none() && rasterize(b"not one", 64).is_none());
    }
}
