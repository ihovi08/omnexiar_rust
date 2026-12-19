//! The drawing layer for contract PDFs (pdf-lib's role in the Next app), on lopdf: A4 pages, the standard
//! Helvetica / Courier fonts (WinAnsi, pdf-lib's widths and kerning from pdf_metrics.rs), the Outfit font (Type0,
//! Identity-H, the whole TrueType file embedded), PNG images with alpha, page-template pages as form XObjects,
//! rounded panels, and an optional recording of every draw call for the signer's preview
//! (src/lib/signing/preview-types.ts: the same coordinates as the PDF, replayed as SVG in the browser).
use crate::pdf_metrics as pm;
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream, StringFormat};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use unicode_normalization::UnicodeNormalization;

pub const W: f64 = 595.28;
pub const H: f64 = 841.89;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rgb(pub f64, pub f64, pub f64);
impl Rgb {
    pub const fn b(r: u8, g: u8, b: u8) -> Rgb { Rgb(r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0) }
    /// "#1676F4" → colour (the trading name's palette).
    pub fn hex(s: &str) -> Rgb {
        let p = |i: usize| s.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok()).unwrap_or(0);
        Rgb::b(p(1), p(3), p(5))
    }
    pub fn to_hex(self) -> String {
        let c = |x: f64| (x * 255.0).round().clamp(0.0, 255.0) as u8;
        format!("#{:02x}{:02x}{:02x}", c(self.0), c(self.1), c(self.2))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Font { Helv, HelvB, HelvI, HelvBI, Mono, OutR, OutM, OutS, OutB }
const FONTS: [Font; 9] = [Font::Helv, Font::HelvB, Font::HelvI, Font::HelvBI, Font::Mono, Font::OutR, Font::OutM, Font::OutS, Font::OutB];
impl Font {
    /// The preview's font key (preview-types.ts): Helvetica r/b/i/bi, Courier m, Outfit or/om/os/ob.
    pub fn key(self) -> &'static str { ["r", "b", "i", "bi", "m", "or", "om", "os", "ob"][self as usize] }
    fn outfit(self) -> Option<usize> { (self as usize).checked_sub(5) }
    fn std(self) -> (&'static str, &'static [u16; 256], &'static [(u8, u8, i16)]) {
        match self {
            Font::Helv => ("Helvetica", &pm::HELVETICA_W, &pm::HELVETICA_K),
            Font::HelvB => ("Helvetica-Bold", &pm::HELVETICA_BOLD_W, &pm::HELVETICA_BOLD_K),
            Font::HelvI => ("Helvetica-Oblique", &pm::HELVETICA_OBLIQUE_W, &pm::HELVETICA_OBLIQUE_K),
            Font::HelvBI => ("Helvetica-BoldOblique", &pm::HELVETICA_BOLD_OBLIQUE_W, &pm::HELVETICA_BOLD_OBLIQUE_K),
            _ => ("Courier", &pm::COURIER_W, &pm::COURIER_K),
        }
    }
}

const OUTFIT: [(&str, &[u8]); 4] = [
    ("Outfit-Regular", include_bytes!("../assets/outfit/Outfit-Regular.ttf")),
    ("Outfit-Medium", include_bytes!("../assets/outfit/Outfit-Medium.ttf")),
    ("Outfit-SemiBold", include_bytes!("../assets/outfit/Outfit-SemiBold.ttf")),
    ("Outfit-Bold", include_bytes!("../assets/outfit/Outfit-Bold.ttf")),
];
/// The supplied Omnexiar lockup (light-background version), drawn on the certificate of completion.
pub const LOCKUP_PNG: &[u8] = include_bytes!("../assets/omnexiar-lockup-ink.png");

/// winAnsi(): standard PDF fonts only draw WinAnsi, so everything else is normalised (accents dropped) or "?".
pub fn win_ansi(s: &str) -> String {
    let pre: String = s.chars().map(|c| match c {
        '‘' | '’' | '‚' => "'".to_string(), '“' | '”' | '„' => "\"".into(), '–' | '—' => "-".into(), '…' => "...".into(),
        '\u{a0}' => " ".into(), '\t' => "    ".into(), c => c.to_string(),
    }).collect();
    let mut out = String::new();
    for c in pre.nfkd() {
        if ('\u{300}'..='\u{36f}').contains(&c) { continue; }
        if ('\x20'..='\x7e').contains(&c) || "\n£€©®™°±×÷·".contains(c) { out.push(c) } else { for _ in 0..c.len_utf16() { out.push('?') } }
    }
    out
}
fn win_byte(c: char) -> u8 {
    match c {
        '\x20'..='\x7e' => c as u8, '£' => 0xa3, '€' => 0x80, '©' => 0xa9, '®' => 0xae, '™' => 0x99, '°' => 0xb0, '±' => 0xb1,
        '×' => 0xd7, '÷' => 0xf7, '·' => 0xb7, '•' => 0x95, '…' => 0x85, '–' => 0x96, '—' => 0x97, _ => b'?',
    }
}

/// Numbers in content streams: up to 4 decimals, no trailing zeros.
fn n(v: f64) -> String {
    let s = format!("{:.4}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}
/// Rounded like the preview recorder (Math.round(n * 100) / 100).
fn r2(v: f64) -> f64 { (v * 100.0).round() / 100.0 }

struct Outfit { face: ttf_parser::Face<'static>, upem: f64, used: BTreeMap<u16, char> }

#[derive(Clone)]
pub struct Img { id: ObjectId, name: String, pub width: f64, pub height: f64, src: Option<String> }
#[derive(Clone)]
pub struct Form { id: ObjectId, name: String, bbox: [f64; 4] }
impl Form {
    /// Width and height of the page it came from.
    pub fn size(&self) -> (f64, f64) { ((self.bbox[2] - self.bbox[0]).abs().max(1.0), (self.bbox[3] - self.bbox[1]).abs().max(1.0)) }
}

pub struct RecPage { pub ops: Vec<Value>, pub letterhead: bool }

pub struct Pdf {
    doc: Document,
    pages: Vec<Vec<u8>>,
    pub rec: Option<Vec<RecPage>>,
    used: [bool; 9],
    outfit: Vec<Option<Outfit>>,
    images: Vec<(String, ObjectId)>,
    forms: Vec<(String, ObjectId)>,
}

pub struct Info { pub title: String, pub author: String, pub subject: String, pub created: chrono::NaiveDateTime }

impl Pdf {
    pub fn new(record: bool) -> Pdf {
        Pdf { doc: Document::with_version("1.7"), pages: vec![], rec: record.then(Vec::new), used: [false; 9], outfit: (0..4).map(|_| None).collect(), images: vec![], forms: vec![] }
    }
    pub fn add_page(&mut self, letterhead: bool) -> usize {
        self.pages.push(Vec::new());
        if let Some(r) = &mut self.rec { r.push(RecPage { ops: vec![], letterhead }); }
        self.pages.len() - 1
    }
    pub fn page_count(&self) -> usize { self.pages.len() }
    fn op(&mut self, page: usize, s: &str) { let p = &mut self.pages[page]; p.extend_from_slice(s.as_bytes()); p.push(b'\n'); }
    fn record(&mut self, page: usize, v: Value) { if let Some(r) = &mut self.rec { r[page].ops.push(v); } }
    pub fn recording(&self) -> bool { self.rec.is_some() }

    fn outfit_face(&mut self, i: usize) -> &mut Outfit {
        if self.outfit[i].is_none() {
            let face = ttf_parser::Face::parse(OUTFIT[i].1, 0).expect("Outfit font");
            let upem = face.units_per_em() as f64;
            self.outfit[i] = Some(Outfit { face, upem, used: BTreeMap::new() });
        }
        self.outfit[i].as_mut().unwrap()
    }
    fn glyph(o: &Outfit, c: char) -> u16 { o.face.glyph_index(c).map(|g| g.0).unwrap_or(0) }

    /// widthOfTextAtSize(): standard fonts include pdf-lib's kerning pairs; Outfit uses the glyph advances.
    pub fn width(&mut self, font: Font, text: &str, size: f64) -> f64 {
        if let Some(i) = font.outfit() {
            let o = self.outfit_face(i);
            let total: f64 = text.chars().map(|c| o.face.glyph_hor_advance(ttf_parser::GlyphId(Self::glyph(o, c))).unwrap_or(0) as f64).sum();
            return total * 1000.0 / o.upem * size / 1000.0;
        }
        let (_, w, k) = font.std();
        let bytes: Vec<u8> = text.chars().map(win_byte).collect();
        let mut total = 0f64;
        for (i, b) in bytes.iter().enumerate() {
            total += w[*b as usize] as f64;
            if let Some(nx) = bytes.get(i + 1) {
                if let Ok(j) = k.binary_search_by(|p| (p.0, p.1).cmp(&(*b, *nx))) { total += k[j].2 as f64; }
            }
        }
        total * size / 1000.0
    }

    pub fn text(&mut self, page: usize, text: &str, x: f64, y: f64, size: f64, font: Font, color: Rgb) {
        self.used[font as usize] = true;
        let mut hex = String::new();
        if let Some(i) = font.outfit() {
            let o = self.outfit_face(i);
            for c in text.chars() { let g = Self::glyph(o, c); o.used.entry(g).or_insert(c); let _ = write!(hex, "{g:04X}"); }
        } else {
            for c in text.chars() { let _ = write!(hex, "{:02X}", win_byte(c)); }
        }
        let s = format!("BT /F{} {} Tf {} {} {} rg 1 0 0 1 {} {} Tm <{hex}> Tj ET", font as usize + 1, n(size), n(color.0), n(color.1), n(color.2), n(x), n(y));
        self.op(page, &s);
        self.record(page, json!({ "k": "t", "x": r2(x), "y": r2(y), "s": size, "f": font.key(), "c": color.to_hex(), "v": text }));
    }

    pub fn line(&mut self, page: usize, x1: f64, y1: f64, x2: f64, y2: f64, w: f64, color: Rgb) {
        let s = format!("q {} {} {} RG {} w {} {} m {} {} l S Q", n(color.0), n(color.1), n(color.2), n(w), n(x1), n(y1), n(x2), n(y2));
        self.op(page, &s);
        self.record(page, json!({ "k": "l", "x1": r2(x1), "y1": r2(y1), "x2": r2(x2), "y2": r2(y2), "w": w, "c": color.to_hex() }));
    }

    pub fn rect(&mut self, page: usize, x: f64, y: f64, w: f64, h: f64, fill: Rgb) {
        let s = format!("q {} {} {} rg {} {} {} {} re f Q", n(fill.0), n(fill.1), n(fill.2), n(x), n(y), n(w), n(h));
        self.op(page, &s);
        self.record(page, json!({ "k": "r", "x": r2(x), "y": r2(y), "w": r2(w), "h": r2(h), "fill": fill.to_hex() }));
    }

    /// A rounded panel (simple-pdf.ts soft()): radius 6, filled, no border. Recorded as a plain rectangle.
    pub fn round_rect(&mut self, page: usize, x: f64, y: f64, w: f64, h: f64, fill: Rgb) {
        let r = 6f64.min(w / 2.0).min(h / 2.0);
        let k = r * (1.0 - 0.552_284_75);
        let (x2, y2) = (x + w, y + h);
        let s = format!(
            "q {} {} {} rg {} {} m {} {} l {} {} {} {} {} {} c {} {} l {} {} {} {} {} {} c {} {} l {} {} {} {} {} {} c {} {} l {} {} {} {} {} {} c h f Q",
            n(fill.0), n(fill.1), n(fill.2),
            n(x + r), n(y), n(x2 - r), n(y), n(x2 - k), n(y), n(x2), n(y + k), n(x2), n(y + r),
            n(x2), n(y2 - r), n(x2), n(y2 - k), n(x2 - k), n(y2), n(x2 - r), n(y2),
            n(x + r), n(y2), n(x + k), n(y2), n(x), n(y2 - k), n(x), n(y2 - r),
            n(x), n(y + r), n(x), n(y + k), n(x + k), n(y), n(x + r), n(y),
        );
        self.op(page, &s);
        self.record(page, json!({ "k": "r", "x": r2(x), "y": r2(y), "w": r2(w), "h": r2(h), "fill": fill.to_hex() }));
    }

    pub fn image(&mut self, page: usize, img: &Img, x: f64, y: f64, w: f64, h: f64) {
        let s = format!("q {} 0 0 {} {} {} cm /{} Do Q", n(w), n(h), n(x), n(y), img.name);
        self.op(page, &s);
        if let Some(src) = &img.src { self.record(page, json!({ "k": "i", "x": r2(x), "y": r2(y), "w": r2(w), "h": r2(h), "src": src })); }
    }

    /// A page of the page template (letterhead) stretched over the page, behind what's drawn after it.
    pub fn form(&mut self, page: usize, f: &Form, x: f64, y: f64, w: f64, h: f64) {
        let [llx, lly, urx, ury] = f.bbox;
        let (sx, sy) = (w / (urx - llx).max(1.0), h / (ury - lly).max(1.0));
        let s = format!("q {} 0 0 {} {} {} cm /{} Do Q", n(sx), n(sy), n(x - llx * sx), n(y - lly * sy), f.name);
        self.op(page, &s);
    }

    /// embedPng(): 8-bit RGB or grey, with a soft mask for transparency. `src` is the data URL the preview shows.
    pub fn embed_png(&mut self, bytes: &[u8], src: Option<String>) -> Result<Img, String> {
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = dec.read_info().map_err(|e| e.to_string())?;
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
        let data = &buf[..info.buffer_size()];
        let (w, h) = (info.width, info.height);
        let (cs, ch, alpha) = match info.color_type {
            png::ColorType::Grayscale => ("DeviceGray", 1, false),
            png::ColorType::GrayscaleAlpha => ("DeviceGray", 1, true),
            png::ColorType::Rgb => ("DeviceRGB", 3, false),
            png::ColorType::Rgba => ("DeviceRGB", 3, true),
            png::ColorType::Indexed => return Err("Unsupported PNG".into()),
        };
        let (color, mask) = if alpha {
            let mut c = Vec::with_capacity(data.len());
            let mut a = Vec::with_capacity(data.len() / (ch + 1));
            for px in data.chunks(ch + 1) { c.extend_from_slice(&px[..ch]); a.push(px[ch]); }
            (c, Some(a))
        } else { (data.to_vec(), None) };
        let mut dict = dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64, "ColorSpace" => cs, "BitsPerComponent" => 8 };
        if let Some(a) = mask {
            let mut s = Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 }, a);
            let _ = s.compress();
            let sid = self.doc.add_object(s);
            dict.set("SMask", sid);
        }
        let mut s = Stream::new(dict, color);
        let _ = s.compress();
        let id = self.doc.add_object(s);
        let name = format!("Im{}", self.images.len() + 1);
        self.images.push((name.clone(), id));
        Ok(Img { id, name, width: w as f64, height: h as f64, src })
    }

    /// embedPdf(): the first one or two pages of an uploaded page template, as form XObjects.
    pub fn embed_pdf_pages(&mut self, bytes: &[u8]) -> Result<Vec<Form>, String> {
        let mut src = Document::load_mem(bytes).map_err(|e| e.to_string())?;
        if src.is_encrypted() { return Err("encrypted PDF".into()); }
        src.renumber_objects_with(self.doc.max_id + 1);
        let page_ids: Vec<ObjectId> = src.get_pages().values().take(2).copied().collect();
        if page_ids.is_empty() { return Err("no pages".into()); }
        let mut made = vec![];
        for pid in page_ids {
            let content = src.get_page_content(pid).map_err(|e| e.to_string())?;
            let (inline, ids) = src.get_page_resources(pid).map_err(|e| e.to_string())?;
            let res: Object = match (inline, ids.first()) { (Some(d), _) => Object::Dictionary(d.clone()), (None, Some(id)) => Object::Reference(*id), _ => Object::Dictionary(Dictionary::new()) };
            let bbox = page_box(&src, pid);
            made.push((content, res, bbox));
        }
        let max = src.max_id;
        for (k, v) in std::mem::take(&mut src.objects) { self.doc.objects.insert(k, v); }
        self.doc.max_id = self.doc.max_id.max(max);
        let mut out = vec![];
        for (content, res, bbox) in made {
            let mut s = Stream::new(dictionary! {
                "Type" => "XObject", "Subtype" => "Form",
                "BBox" => bbox.iter().map(|v| Object::Real(*v as f32)).collect::<Vec<_>>(),
                "Resources" => res,
            }, content);
            let _ = s.compress();
            let id = self.doc.add_object(s);
            let name = format!("Lh{}", self.forms.len() + 1);
            self.forms.push((name.clone(), id));
            out.push(Form { id, name, bbox });
        }
        Ok(out)
    }

    /// Writes the fonts, resources, pages and catalog. Returns the document and its page objects.
    pub fn finish(mut self, info: Info) -> (Document, Vec<ObjectId>) {
        let mut fonts = Dictionary::new();
        for f in FONTS {
            if !self.used[f as usize] { continue; }
            let id = match f.outfit() {
                None => self.doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => f.std().0, "Encoding" => "WinAnsiEncoding" }),
                Some(i) => self.outfit_font(i),
            };
            fonts.set(format!("F{}", f as usize + 1), id);
        }
        let mut xo = Dictionary::new();
        for (name, id) in self.images.iter().chain(self.forms.iter()) { xo.set(name.as_str(), *id); }
        let resources = self.doc.add_object(dictionary! {
            "Font" => fonts, "XObject" => xo, "ProcSet" => vec!["PDF".into(), "Text".into(), "ImageB".into(), "ImageC".into()] as Vec<Object>,
        });
        let pages_id = self.doc.new_object_id();
        let mut kids = vec![];
        for content in std::mem::take(&mut self.pages) {
            let mut s = Stream::new(Dictionary::new(), content);
            let _ = s.compress();
            let cid = self.doc.add_object(s);
            let pid = self.doc.add_object(dictionary! {
                "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), Object::Real(W as f32), Object::Real(H as f32)],
                "Contents" => cid, "Resources" => resources,
            });
            kids.push(pid);
        }
        self.doc.objects.insert(pages_id, Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => kids.iter().map(|k| Object::Reference(*k)).collect::<Vec<_>>(), "Count" => kids.len() as i64,
        }));
        let catalog = self.doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        let date = format!("D:{}Z", info.created.format("%Y%m%d%H%M%S"));
        let info_id = self.doc.add_object(dictionary! {
            "Title" => text_string(&info.title), "Author" => text_string(&info.author), "Subject" => text_string(&info.subject),
            "Producer" => text_string("Omnexiar e-signature"), "Creator" => text_string("Omnexiar"),
            "CreationDate" => Object::string_literal(date.clone()), "ModDate" => Object::string_literal(date),
        });
        self.doc.trailer.set("Root", catalog);
        self.doc.trailer.set("Info", info_id);
        self.doc.prune_objects();
        (self.doc, kids)
    }

    /// Outfit as a Type0 font: Identity-H glyph ids, widths of the glyphs used, ToUnicode for copy and search.
    fn outfit_font(&mut self, i: usize) -> ObjectId {
        let (name, data) = OUTFIT[i];
        let o = self.outfit[i].take().expect("font used");
        let scale = 1000.0 / o.upem;
        let mut file = Stream::new(dictionary! { "Length1" => data.len() as i64 }, data.to_vec());
        let _ = file.compress();
        let file_id = self.doc.add_object(file);
        let bb = o.face.global_bounding_box();
        let desc = self.doc.add_object(dictionary! {
            "Type" => "FontDescriptor", "FontName" => name, "Flags" => 32,
            "FontBBox" => vec![(bb.x_min as f64 * scale).round() as i64, (bb.y_min as f64 * scale).round() as i64, (bb.x_max as f64 * scale).round() as i64, (bb.y_max as f64 * scale).round() as i64].into_iter().map(Object::from).collect::<Vec<_>>(),
            "ItalicAngle" => 0, "Ascent" => (o.face.ascender() as f64 * scale).round() as i64, "Descent" => (o.face.descender() as f64 * scale).round() as i64,
            "CapHeight" => (o.face.capital_height().unwrap_or(700) as f64 * scale).round() as i64, "StemV" => 80, "FontFile2" => file_id,
        });
        let mut w: Vec<Object> = vec![];
        for g in o.used.keys() {
            let adv = o.face.glyph_hor_advance(ttf_parser::GlyphId(*g)).unwrap_or(0) as f64 * scale;
            w.push((*g as i64).into());
            w.push(vec![Object::Real(adv as f32)].into());
        }
        let cid = self.doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => name,
            "CIDSystemInfo" => dictionary! { "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"), "Supplement" => 0 },
            "FontDescriptor" => desc, "W" => w, "CIDToGIDMap" => "Identity",
        });
        let mut cmap = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
        let pairs: Vec<(&u16, &char)> = o.used.iter().collect();
        for chunk in pairs.chunks(100) {
            let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
            for (g, c) in chunk {
                let mut u = [0u16; 2];
                let hex: String = c.encode_utf16(&mut u).iter().map(|x| format!("{x:04X}")).collect();
                let _ = writeln!(cmap, "<{:04X}> <{hex}>", g);
            }
            cmap.push_str("endbfchar\n");
        }
        cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        let mut tu = Stream::new(Dictionary::new(), cmap.into_bytes());
        let _ = tu.compress();
        let tu_id = self.doc.add_object(tu);
        self.doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type0", "BaseFont" => name, "Encoding" => "Identity-H",
            "DescendantFonts" => vec![Object::Reference(cid)], "ToUnicode" => tu_id,
        })
    }
}

/// The page's CropBox, else MediaBox (inherited from the page tree when needed).
fn page_box(doc: &Document, pid: ObjectId) -> [f64; 4] {
    let num = |o: &Object| -> Option<f64> { match o { Object::Integer(i) => Some(*i as f64), Object::Real(r) => Some(*r as f64), _ => None } };
    let mut cur = Some(pid);
    let mut depth = 0;
    while let (Some(id), true) = (cur, depth < 20) {
        let Ok(d) = doc.get_dictionary(id) else { break };
        for key in [b"CropBox".as_slice(), b"MediaBox".as_slice()] {
            if let Ok(o) = d.get(key) {
                let o = doc.dereference(o).map(|x| x.1).unwrap_or(o);
                if let Ok(a) = o.as_array() {
                    let v: Vec<f64> = a.iter().filter_map(|x| num(doc.dereference(x).map(|y| y.1).unwrap_or(x))).collect();
                    if v.len() == 4 { return [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])]; }
                }
            }
        }
        cur = d.get(b"Parent").and_then(Object::as_reference).ok();
        depth += 1;
    }
    [0.0, 0.0, W, H]
}

/// Document info strings: UTF-16BE with a byte order mark, as pdf-lib writes them.
pub fn text_string(s: &str) -> Object {
    let mut b = vec![0xfe, 0xff];
    for u in s.encode_utf16() { b.extend_from_slice(&u.to_be_bytes()); }
    Object::String(b, StringFormat::Hexadecimal)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn widths_and_text() {
        let mut p = Pdf::new(false);
        // pdf-lib: Helvetica "AV" at 10pt = (667 + 667 - 70) / 100
        assert!((p.width(Font::Helv, "AV", 10.0) - 12.64).abs() < 1e-9);
        assert_eq!(win_ansi("Café “quoted” – ok\u{1F600}"), "Cafe \"quoted\" - ok??");
        assert_eq!(win_ansi("Fintech Den™ £5"), "Fintech DenTM £5");
        assert!(p.width(Font::OutR, "Hello", 10.0) > 10.0);
        let pg = p.add_page(false);
        p.text(pg, "Hi", 10.0, 10.0, 10.0, Font::OutB, Rgb::b(0, 0, 0));
        let (doc, pages) = p.finish(Info { title: "T".into(), author: "A".into(), subject: "S".into(), created: chrono::NaiveDate::from_ymd_opt(2026, 1, 2).unwrap().and_hms_opt(3, 4, 5).unwrap() });
        assert_eq!(pages.len(), 1);
        assert_eq!(doc.get_pages().len(), 1);
    }
}
