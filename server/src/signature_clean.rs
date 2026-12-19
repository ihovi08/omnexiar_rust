//! Uploaded-signature clean-up (src/lib/signing/signature-clean.ts), shared by the browser (instant feedback, via
//! #[path] in the web crate) and the server (authoritative pass). Pure RGBA maths: paper → transparent, strokes →
//! signature ink, then crop to the strokes. Running it on its own output gives the same picture.

pub const SIGNATURE_INK: [u8; 3] = [0x0a, 0x1f, 0x44]; // same ink as drawn / typed signatures

pub struct Rgba { pub data: Vec<u8>, pub width: usize, pub height: usize }

const NOT_FOUND: &str = "We couldn’t find a signature in that image. Use a clear photo or scan of your signature on white paper.";

/// JS Math.round (halves round up).
fn round(x: f64) -> f64 { (x + 0.5).floor() }

/// The cleaned, cropped image, or an error a signer can act on.
pub fn clean_signature(img: &Rgba) -> Result<Rgba, String> {
    let (data, w, h) = (&img.data, img.width, img.height);
    let n = w * h;
    if n == 0 || data.len() < n * 4 { return Err("That image is empty.".into()); }
    // Lightness of every pixel as if laid on white paper.
    let mut lum = vec![0u8; n];
    let mut hist = [0u32; 256];
    for i in 0..n {
        let o = i * 4;
        let a = data[o + 3] as f64 / 255.0;
        let l = 0.299 * data[o] as f64 + 0.587 * data[o + 1] as f64 + 0.114 * data[o + 2] as f64;
        let v = round(a * l + (1.0 - a) * 255.0).clamp(0.0, 255.0) as u8;
        lum[i] = v;
        hist[v as usize] += 1;
    }
    // Already on a transparent background (a PNG cut-out, or our own output): keep its alpha, just recolour and crop.
    let transparent = (0..n).filter(|i| data[i * 4 + 3] == 0).count();
    let keep_alpha = transparent as f64 >= n as f64 * 0.1;
    let pct = |p: f64| { let target = n as f64 * p; let mut acc = 0f64; for v in 0..256 { acc += hist[v] as f64; if acc >= target { return v as f64; } } 255.0 };
    let paper = pct(0.5); // most of a signature photo is paper
    let ink = pct(0.002);
    if !keep_alpha && paper - ink < 40.0 { return Err(NOT_FOUND.into()); }
    let clear = paper - (paper - ink) * 0.25; // lighter than this → transparent
    let solid = ink + (paper - ink) * 0.25; // darker than this → full ink
    let mut out = vec![0u8; n * 4];
    let (mut x0, mut y0, mut x1, mut y1) = (w as i64, h as i64, -1i64, -1i64);
    for i in 0..n {
        let a = if keep_alpha { data[i * 4 + 3] as f64 / 255.0 } else { ((clear - lum[i] as f64) / (clear - solid)).clamp(0.0, 1.0) };
        let o = i * 4;
        out[o] = SIGNATURE_INK[0];
        out[o + 1] = SIGNATURE_INK[1];
        out[o + 2] = SIGNATURE_INK[2];
        out[o + 3] = round(a * 255.0) as u8;
        if a > 0.15 {
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            x0 = x0.min(x); x1 = x1.max(x); y0 = y0.min(y); y1 = y1.max(y);
        }
    }
    if x1 < 0 { return Err(NOT_FOUND.into()); }
    // Too much "ink" means a busy photo rather than a signature on paper.
    let inked = (0..n).filter(|i| out[i * 4 + 3] > 128).count();
    if !keep_alpha && inked as f64 > n as f64 * 0.35 {
        return Err("That image looks like a photo, not a signature. Sign on white paper and take a close, well-lit photo.".into());
    }
    let pad = 8;
    let (x0, y0) = ((x0 - pad).max(0) as usize, (y0 - pad).max(0) as usize);
    let (x1, y1) = ((x1 + pad).min(w as i64 - 1) as usize, (y1 + pad).min(h as i64 - 1) as usize);
    let (cw, ch) = (x1 - x0 + 1, y1 - y0 + 1);
    let mut crop = Vec::with_capacity(cw * ch * 4);
    for y in 0..ch { crop.extend_from_slice(&out[((y0 + y) * w + x0) * 4..((y0 + y) * w + x1 + 1) * 4]); }
    Ok(Rgba { data: crop, width: cw, height: ch })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn paper(w: usize, h: usize) -> Rgba { Rgba { data: [250u8, 248, 240, 255].repeat(w * h), width: w, height: h } }
    #[test]
    fn cleans_and_crops() {
        let mut img = paper(100, 50);
        for x in 20..80 { for y in 24..27 { let o = (y * 100 + x) * 4; img.data[o..o + 3].copy_from_slice(&[20, 20, 30]); } }
        let r = clean_signature(&img).unwrap();
        assert_eq!((r.width, r.height), (60 + 16, 3 + 16));
        assert_eq!(&r.data[(8 * r.width + 8) * 4..(8 * r.width + 8) * 4 + 4], &[0x0a, 0x1f, 0x44, 255]);
        assert_eq!(r.data[3], 0);
        // Idempotent: cleaning the output again keeps it.
        let again = clean_signature(&r).unwrap();
        assert_eq!((again.width, again.height), (r.width, r.height));
        assert!(clean_signature(&paper(40, 40)).is_err());
    }
}
