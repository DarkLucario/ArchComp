//! Original vector icons drawn with the egui painter.
use eframe::egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

fn st(c: Color32, w: f32) -> Stroke {
    Stroke::new(w, c)
}
fn line(p: &Painter, pts: Vec<Pos2>, c: Color32, w: f32) {
    p.add(Shape::line(pts, st(c, w)));
}

// ------------------------------------------------------------- file-type icons (list)

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FileIcon {
    Folder,
    Up,
    Archive,
    Image,
    Audio,
    Video,
    Apk,
    Text,
    Doc,
    Pdf,
    Code,
    Other,
}

pub fn classify(name: &str, is_dir: bool, is_archive: bool) -> FileIcon {
    if is_dir {
        return FileIcon::Folder;
    }
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    if ext == "apk" || ext == "apks" || ext == "xapk" || ext == "apkm" {
        return FileIcon::Apk;
    }
    if is_archive {
        return FileIcon::Archive;
    }
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "heic" | "svg" => FileIcon::Image,
        "mp3" | "flac" | "ogg" | "wav" | "m4a" | "aac" | "opus" => FileIcon::Audio,
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "3gp" => FileIcon::Video,
        "txt" | "log" | "md" | "ini" | "cfg" | "conf" => FileIcon::Text,
        "doc" | "docx" | "odt" | "rtf" | "xls" | "xlsx" | "ppt" | "pptx" => FileIcon::Doc,
        "pdf" => FileIcon::Pdf,
        "rs" | "c" | "h" | "cpp" | "java" | "kt" | "py" | "js" | "ts" | "json" | "xml" | "html" | "css" | "sh" | "toml" | "yaml" | "yml" => FileIcon::Code,
        _ => FileIcon::Other,
    }
}

/// Draw a list icon centered in `r` (square).
pub fn file_icon(p: &Painter, r: Rect, kind: FileIcon, name: &str, folder: Color32, dark: bool) {
    if !VECTOR_ONLY.load(std::sync::atomic::Ordering::Relaxed) && draw_file_bitmap(p, r, kind) { return; }
    let s = r.width();
    let c = r.center();
    match kind {
        FileIcon::Folder | FileIcon::Up => {
            let body = Rect::from_center_size(c + vec2(0.0, s * 0.06), vec2(s * 0.86, s * 0.62));
            let tab = Rect::from_min_size(pos2(body.left(), body.top() - s * 0.1), vec2(s * 0.36, s * 0.16));
            let darker = Color32::from_rgb((folder.r() as f32 * 0.82) as u8, (folder.g() as f32 * 0.82) as u8, (folder.b() as f32 * 0.82) as u8);
            p.rect_filled(tab, 2.0, darker);
            p.rect_filled(body.translate(vec2(0.0, -s * 0.03)), 3.0, darker);
            p.rect_filled(Rect::from_min_max(pos2(body.left(), body.top() + s * 0.05), body.max), 3.0, folder);
            if kind == FileIcon::Up {
                let a = c + vec2(0.0, s * 0.22);
                let b = c + vec2(0.0, -s * 0.06);
                line(p, vec![a, b], Color32::WHITE, s * 0.07);
                line(p, vec![b + vec2(-s * 0.12, s * 0.12), b, b + vec2(s * 0.12, s * 0.12)], Color32::WHITE, s * 0.07);
            } else {
                let g = folder_kind(name);
                if g != FolderKind::Plain {
                    folder_glyph(p, c + vec2(0.0, s * 0.1), s * 0.36, g, darker);
                }
            }
        }
        FileIcon::Archive if !VECTOR_ONLY.load(std::sync::atomic::Ordering::Relaxed) && draw_arc_bitmap(p,r,arc_bitmap(name).unwrap_or(0)) => {}
        _ => {
            let (col, label) = match kind {
                FileIcon::Archive => (rgb_of(&ARCHIVE_RGB), ""),
                FileIcon::Apk => (Color32::from_rgb(0x2E, 0x9E, 0x5B), "APK"),
                FileIcon::Image => (Color32::from_rgb(0x2F, 0x8F, 0xD8), ""),
                FileIcon::Audio => (Color32::from_rgb(0xE0, 0x4E, 0x8A), ""),
                FileIcon::Video => (Color32::from_rgb(0xD8, 0x43, 0x3B), ""),
                FileIcon::Text => (Color32::from_rgb(0x78, 0x86, 0x90), "TXT"),
                FileIcon::Doc => (Color32::from_rgb(0x3D, 0x6F, 0xC8), "DOC"),
                FileIcon::Pdf => (Color32::from_rgb(0xC6, 0x32, 0x32), "PDF"),
                FileIcon::Code => (Color32::from_rgb(0x7B, 0x5C, 0xC4), "</>"),
                _ => (if dark { Color32::from_gray(0x8A) } else { Color32::from_gray(0x9A) }, ""),
            };
            // page with folded corner
            let page = Rect::from_center_size(c, vec2(s * 0.68, s * 0.86));
            let fold = s * 0.2;
            let pts = vec![
                page.left_top(),
                pos2(page.right() - fold, page.top()),
                pos2(page.right(), page.top() + fold),
                page.right_bottom(),
                page.left_bottom(),
            ];
            p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
            p.add(Shape::convex_polygon(
                vec![pos2(page.right() - fold, page.top()), pos2(page.right(), page.top() + fold), pos2(page.right() - fold, page.top() + fold)],
                Color32::from_white_alpha(110),
                Stroke::NONE,
            ));
            let w = Color32::WHITE;
            let ic = c + vec2(0.0, s * 0.06);
            match kind {
                FileIcon::Archive => {
                    // zipper stripe
                    let x = page.left() + s * 0.2;
                    for k in 0..5 {
                        let y = page.top() + s * 0.08 + k as f32 * s * 0.08;
                        let dx = if k % 2 == 0 { 0.0 } else { s * 0.07 };
                        p.rect_filled(Rect::from_min_size(pos2(x + dx - s * 0.035, y), vec2(s * 0.07, s * 0.05)), 0.0, w);
                    }
                    p.rect_filled(Rect::from_center_size(pos2(x + s * 0.035, page.top() + s * 0.56), vec2(s * 0.13, s * 0.15)), 2.0, w);
                    let ext = name.rsplit('.').next().unwrap_or("").to_uppercase();
                    if ext.len() <= 4 && !ext.is_empty() {
                        p.text(pos2(page.center().x + s * 0.1, page.bottom() - s * 0.16), Align2::CENTER_CENTER, ext, FontId::proportional(s * 0.17), w);
                    }
                }
                FileIcon::Image => {
                    p.circle_filled(ic + vec2(s * 0.1, -s * 0.12), s * 0.06, w);
                    p.add(Shape::convex_polygon(vec![ic + vec2(-s * 0.2, s * 0.18), ic + vec2(-s * 0.04, -s * 0.04), ic + vec2(s * 0.08, s * 0.1), ic + vec2(s * 0.2, s * 0.18)], w, Stroke::NONE));
                }
                FileIcon::Audio => {
                    p.circle_filled(ic + vec2(-s * 0.08, s * 0.14), s * 0.07, w);
                    line(p, vec![ic + vec2(-s * 0.02, s * 0.14), ic + vec2(-s * 0.02, -s * 0.18), ic + vec2(s * 0.14, -s * 0.12)], w, s * 0.045);
                }
                FileIcon::Video => {
                    p.add(Shape::convex_polygon(vec![ic + vec2(-s * 0.1, -s * 0.15), ic + vec2(s * 0.16, 0.0), ic + vec2(-s * 0.1, s * 0.15)], w, Stroke::NONE));
                }
                _ if !label.is_empty() => {
                    p.text(ic, Align2::CENTER_CENTER, label, FontId::proportional(s * 0.2), w);
                }
                _ => {
                    for k in 0..3 {
                        let y = page.top() + s * (0.3 + 0.13 * k as f32);
                        line(p, vec![pos2(page.left() + s * 0.12, y), pos2(page.right() - s * 0.12, y)], Color32::from_white_alpha(200), s * 0.045);
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------- toolbar / menu glyphs

pub type Glyph = fn(&Painter, Pos2, f32, Color32);

/// User-chosen colours (0xRRGGBB): archive file icons and the storage icons in the side panel.
pub static ARCHIVE_RGB: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x36900A);
pub static PROVIDER_RGB: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x36900A);
pub static SD_RGB: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x36900A);
pub static PLACE_RGB: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x36900A);

/// Bitmap storage icons: [internal colour layer, internal white layer, SD colour layer, SD white layer].
pub static PLACE_TEX: std::sync::OnceLock<[eframe::egui::TextureId; 4]> = std::sync::OnceLock::new();

/// Bitmap archive icons, (shade layer, white layer) for zip, rar and 7z.
pub static ARC_TEX: std::sync::OnceLock<[eframe::egui::TextureId; 6]> = std::sync::OnceLock::new();

/// Which bitmap archive icon a file name gets: 0 zip, 1 rar, 2 7z.
fn arc_bitmap(name: &str) -> Option<usize> {
    let n = name.to_lowercase();
    let n = match n.rsplit_once('.') {
        Some((stem, ext)) if ext.len() == 3 && ext.chars().all(|c| c.is_ascii_digit()) => stem.to_string(),
        _ => n,
    };
    let ext = n.rsplit('.').next().unwrap_or("");
    if ext == "zip" || ext == "zipx" {
        Some(0)
    } else if ext == "rar" || ext == "cbr" || (ext.len() == 3 && ext.starts_with('r') && ext[1..].chars().all(|c| c.is_ascii_digit())) {
        Some(1)
    } else if ext == "7z" {
        Some(2)
    } else {
        None
    }
}

/// Draw the shade layer tinted with the archive colour (brightened so the body matches it) and the white layer.
fn draw_arc_bitmap(p: &Painter, r: Rect, k: usize) -> bool {
    if draw_custom_art(p,Rect::from_center_size(r.center(),r.size()*0.9),k,rgb_of(&ARCHIVE_RGB)){return true;}
    let Some(t) = ARC_TEX.get() else { return false };
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let c = rgb_of(&ARCHIVE_RGB);
    let up = |v: u8| ((v as f32 / 0.8).min(255.0)) as u8;
    let r = Rect::from_center_size(r.center(), r.size() * 0.9);
    p.image(t[2 * k], r, uv, Color32::from_rgb(up(c.r()), up(c.g()), up(c.b())));
    p.image(t[2 * k + 1], r, uv, Color32::WHITE);
    true
}

fn place_bitmap(p: &Painter, r: Rect, k: usize, color: Color32) -> bool {
    if draw_custom_art(p,r,if k==2{4}else{3},color){return true;}
    let Some(t) = PLACE_TEX.get() else { return false };
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let r = r.expand(r.width() * 0.08);
    p.image(t[k], r, uv, color);
    p.image(t[k + 1], r, uv, Color32::WHITE);
    true
}

fn rgb_of(a: &std::sync::atomic::AtomicU32) -> Color32 {
    let c = a.load(std::sync::atomic::Ordering::Relaxed);
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

pub fn more(p: &Painter, c: Pos2, s: f32, col: Color32) {
    for dy in [-1.0, 0.0, 1.0] {
        p.circle_filled(c + vec2(0.0, dy * s * 0.27), s * 0.085, col);
    }
}
pub fn back(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.09;
    let l = c + vec2(-s * 0.32, 0.0);
    line(p, vec![l, c + vec2(s * 0.32, 0.0)], col, w);
    line(p, vec![l + vec2(s * 0.28, -s * 0.28), l, l + vec2(s * 0.28, s * 0.28)], col, w);
}
pub fn forward(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.09;
    let r = c + vec2(s * 0.32, 0.0);
    line(p, vec![c + vec2(-s * 0.32, 0.0), r], col, w);
    line(p, vec![r + vec2(-s * 0.28, -s * 0.28), r, r + vec2(-s * 0.28, s * 0.28)], col, w);
}
pub fn close(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let d = s * 0.27;
    line(p, vec![c + vec2(-d, -d), c + vec2(d, d)], col, s * 0.09);
    line(p, vec![c + vec2(d, -d), c + vec2(-d, d)], col, s * 0.09);
}
pub fn check(p: &Painter, c: Pos2, s: f32, col: Color32) {
    line(p, vec![c + vec2(-s * 0.3, 0.0), c + vec2(-s * 0.08, s * 0.24), c + vec2(s * 0.32, -s * 0.22)], col, s * 0.1);
}
pub fn plus(p: &Painter, c: Pos2, s: f32, col: Color32) {
    line(p, vec![c + vec2(-s * 0.3, 0.0), c + vec2(s * 0.3, 0.0)], col, s * 0.1);
    line(p, vec![c + vec2(0.0, -s * 0.3), c + vec2(0.0, s * 0.3)], col, s * 0.1);
}
/// Toolbox (tools menu)
pub fn tools(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.08;
    let b = Rect::from_center_size(c + vec2(0.0, s * 0.08), vec2(s * 0.76, s * 0.48));
    p.rect_stroke(b, 3.0, st(col, w), StrokeKind::Middle);
    let h = Rect::from_center_size(pos2(c.x, b.top() - s * 0.08), vec2(s * 0.3, s * 0.16));
    line(p, vec![h.left_bottom(), h.left_top(), h.right_top(), h.right_bottom()], col, w);
    line(p, vec![pos2(b.left(), b.center().y - s * 0.02), pos2(b.right(), b.center().y - s * 0.02)], col, w);
    p.rect_filled(Rect::from_center_size(pos2(c.x, b.center().y - s * 0.02), vec2(s * 0.14, s * 0.12)), 1.0, col);
}
/// Four squares (view mode)
pub fn view(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let q = s * 0.3;
    for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        p.rect_filled(Rect::from_center_size(c + vec2(dx * s * 0.19, dy * s * 0.19), vec2(q, q)), 2.0, col);
    }
}
/// Checklist (multi-select)
pub fn multi(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    for k in 0..3 {
        let y = c.y + (k as f32 - 1.0) * s * 0.26;
        let b = Rect::from_center_size(pos2(c.x - s * 0.24, y), vec2(s * 0.16, s * 0.16));
        if k == 1 {
            p.rect_filled(b, 1.5, col);
        } else {
            p.rect_stroke(b, 1.5, st(col, w * 0.8), StrokeKind::Middle);
        }
        line(p, vec![pos2(c.x - s * 0.06, y), pos2(c.x + s * 0.36, y)], col, w);
    }
}
/// Box with arrow down into it (compress)
pub fn compress(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.08;
    let b = Rect::from_min_max(c + vec2(-s * 0.36, s * 0.0), c + vec2(s * 0.36, s * 0.38));
    line(p, vec![b.left_top(), b.left_bottom(), b.right_bottom(), b.right_top()], col, w);
    line(p, vec![c + vec2(0.0, -s * 0.38), c + vec2(0.0, s * 0.2)], col, w);
    line(p, vec![c + vec2(-s * 0.16, s * 0.04), c + vec2(0.0, s * 0.2), c + vec2(s * 0.16, s * 0.04)], col, w);
}
/// Box with arrow up out of it (extract)
pub fn extract(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.08;
    let b = Rect::from_min_max(c + vec2(-s * 0.36, s * 0.0), c + vec2(s * 0.36, s * 0.38));
    line(p, vec![b.left_top(), b.left_bottom(), b.right_bottom(), b.right_top()], col, w);
    line(p, vec![c + vec2(0.0, s * 0.22), c + vec2(0.0, -s * 0.38)], col, w);
    line(p, vec![c + vec2(-s * 0.16, -s * 0.22), c + vec2(0.0, -s * 0.38), c + vec2(s * 0.16, -s * 0.22)], col, w);
}
pub fn test(p: &Painter, c: Pos2, s: f32, col: Color32) {
    p.circle_stroke(c, s * 0.36, st(col, s * 0.08));
    check(p, c, s * 0.7, col);
}
pub fn copy(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    p.rect_stroke(Rect::from_center_size(c + vec2(s * 0.08, s * 0.08), vec2(s * 0.5, s * 0.6)), 2.0, st(col, w), StrokeKind::Middle);
    line(p, vec![c + vec2(-s * 0.3, s * 0.22), c + vec2(-s * 0.3, -s * 0.36), c + vec2(s * 0.16, -s * 0.36)], col, w);
}
pub fn cut(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    p.circle_stroke(c + vec2(-s * 0.18, s * 0.24), s * 0.11, st(col, w));
    p.circle_stroke(c + vec2(s * 0.18, s * 0.24), s * 0.11, st(col, w));
    line(p, vec![c + vec2(-s * 0.1, s * 0.14), c + vec2(s * 0.2, -s * 0.38)], col, w);
    line(p, vec![c + vec2(s * 0.1, s * 0.14), c + vec2(-s * 0.2, -s * 0.38)], col, w);
}
pub fn paste(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    let b = Rect::from_center_size(c + vec2(0.0, s * 0.04), vec2(s * 0.6, s * 0.7));
    p.rect_stroke(b, 3.0, st(col, w), StrokeKind::Middle);
    p.rect_filled(Rect::from_center_size(pos2(c.x, b.top()), vec2(s * 0.3, s * 0.14)), 2.0, col);
    for k in 0..2 {
        let y = b.top() + s * (0.26 + 0.16 * k as f32);
        line(p, vec![pos2(b.left() + s * 0.12, y), pos2(b.right() - s * 0.12, y)], col, w * 0.8);
    }
}
pub fn delete(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    line(p, vec![c + vec2(-s * 0.34, -s * 0.24), c + vec2(s * 0.34, -s * 0.24)], col, w);
    line(p, vec![c + vec2(-s * 0.1, -s * 0.24), c + vec2(-s * 0.08, -s * 0.36), c + vec2(s * 0.08, -s * 0.36), c + vec2(s * 0.1, -s * 0.24)], col, w);
    line(p, vec![c + vec2(-s * 0.26, -s * 0.24), c + vec2(-s * 0.2, s * 0.38), c + vec2(s * 0.2, s * 0.38), c + vec2(s * 0.26, -s * 0.24)], col, w);
    for dx in [-0.08, 0.08] {
        line(p, vec![c + vec2(dx * s, -s * 0.1), c + vec2(dx * s, s * 0.24)], col, w * 0.8);
    }
}
pub fn rename(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    let a = c + vec2(-s * 0.28, s * 0.28);
    let b = c + vec2(s * 0.22, -s * 0.22);
    line(p, vec![a, b], col, s * 0.16);
    line(p, vec![a + vec2(-s * 0.06, s * 0.06), a], col, w);
    line(p, vec![c + vec2(-s * 0.36, s * 0.38), c + vec2(s * 0.36, s * 0.38)], col, w);
}
pub fn info(p: &Painter, c: Pos2, s: f32, col: Color32) {
    p.circle_stroke(c, s * 0.38, st(col, s * 0.08));
    line(p, vec![c + vec2(0.0, -s * 0.04), c + vec2(0.0, s * 0.2)], col, s * 0.09);
    p.circle_filled(c + vec2(0.0, -s * 0.17), s * 0.05, col);
}
pub fn share(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let a = c + vec2(s * 0.24, -s * 0.28);
    let b = c + vec2(-s * 0.24, 0.0);
    let d = c + vec2(s * 0.24, s * 0.28);
    line(p, vec![a, b, d], col, s * 0.07);
    for q in [a, b, d] {
        p.circle_filled(q, s * 0.11, col);
    }
}
pub fn open(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    line(p, vec![c + vec2(-s * 0.04, -s * 0.34), c + vec2(-s * 0.34, -s * 0.34), c + vec2(-s * 0.34, s * 0.34), c + vec2(s * 0.34, s * 0.34), c + vec2(s * 0.34, s * 0.04)], col, w);
    line(p, vec![c + vec2(-s * 0.02, s * 0.02), c + vec2(s * 0.36, -s * 0.36)], col, w);
    line(p, vec![c + vec2(s * 0.1, -s * 0.36), c + vec2(s * 0.36, -s * 0.36), c + vec2(s * 0.36, -s * 0.1)], col, w);
}
pub fn star(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let mut pts = vec![];
    for k in 0..10 {
        let a = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
        let r = if k % 2 == 0 { s * 0.4 } else { s * 0.17 };
        pts.push(c + vec2(a.cos() * r, a.sin() * r));
    }
    p.add(Shape::closed_line(pts, st(col, s * 0.07)));
}
pub fn home(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    line(p, vec![c + vec2(-s * 0.38, -s * 0.02), c + vec2(0.0, -s * 0.36), c + vec2(s * 0.38, -s * 0.02)], col, w);
    line(p, vec![c + vec2(-s * 0.26, -s * 0.12), c + vec2(-s * 0.26, s * 0.34), c + vec2(s * 0.26, s * 0.34), c + vec2(s * 0.26, -s * 0.12)], col, w);
}
pub fn sdcard(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    p.add(Shape::closed_line(
        vec![c + vec2(-s * 0.12, -s * 0.36), c + vec2(s * 0.28, -s * 0.36), c + vec2(s * 0.28, s * 0.36), c + vec2(-s * 0.28, s * 0.36), c + vec2(-s * 0.28, -s * 0.2)],
        st(col, w),
    ));
    for k in 0..3 {
        let x = c.x - s * 0.06 + k as f32 * s * 0.11;
        line(p, vec![pos2(x, c.y - s * 0.26), pos2(x, c.y - s * 0.12)], col, w * 0.8);
    }
}
pub fn root(p: &Painter, c: Pos2, s: f32, col: Color32) {
    p.text(c, Align2::CENTER_CENTER, "/", FontId::proportional(s * 0.9), col);
}
pub fn new_folder(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    p.add(Shape::closed_line(
        vec![c + vec2(-s * 0.38, -s * 0.28), c + vec2(-s * 0.12, -s * 0.28), c + vec2(-s * 0.04, -s * 0.18), c + vec2(s * 0.38, -s * 0.18), c + vec2(s * 0.38, s * 0.3), c + vec2(-s * 0.38, s * 0.3)],
        st(col, w),
    ));
    plus(p, c + vec2(0.0, s * 0.06), s * 0.45, col);
}
pub fn new_file(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    p.add(Shape::closed_line(
        vec![c + vec2(-s * 0.28, -s * 0.38), c + vec2(s * 0.1, -s * 0.38), c + vec2(s * 0.28, -s * 0.2), c + vec2(s * 0.28, s * 0.38), c + vec2(-s * 0.28, s * 0.38)],
        st(col, w),
    ));
    plus(p, c + vec2(0.0, s * 0.06), s * 0.4, col);
}
pub fn settings(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let n = 8;
    let mut pts = vec![];
    for k in 0..n * 2 {
        let a = k as f32 * std::f32::consts::PI / n as f32;
        let r = if k % 2 == 0 { s * 0.4 } else { s * 0.31 };
        pts.push(c + vec2(a.cos() * r, a.sin() * r));
    }
    p.add(Shape::closed_line(pts, st(col, s * 0.07)));
    p.circle_stroke(c, s * 0.12, st(col, s * 0.07));
}
pub fn exit(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    line(p, vec![c + vec2(s * 0.04, -s * 0.36), c + vec2(-s * 0.34, -s * 0.36), c + vec2(-s * 0.34, s * 0.36), c + vec2(s * 0.04, s * 0.36)], col, w);
    line(p, vec![c + vec2(-s * 0.1, 0.0), c + vec2(s * 0.38, 0.0)], col, w);
    line(p, vec![c + vec2(s * 0.22, -s * 0.16), c + vec2(s * 0.38, 0.0), c + vec2(s * 0.22, s * 0.16)], col, w);
}
pub fn view_archive(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    p.rect_stroke(Rect::from_center_size(c, vec2(s * 0.7, s * 0.6)), 3.0, st(col, w), StrokeKind::Middle);
    p.circle_stroke(c, s * 0.14, st(col, w));
    p.circle_filled(c, s * 0.05, col);
}
pub fn sort(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    for k in 0..3 {
        let y = c.y + (k as f32 - 1.0) * s * 0.24;
        line(p, vec![pos2(c.x - s * 0.36, y), pos2(c.x - s * 0.36 + s * (0.72 - 0.2 * k as f32), y)], col, w);
    }
}
pub fn dropdown(p: &Painter, c: Pos2, s: f32, col: Color32) {
    p.add(Shape::convex_polygon(vec![c + vec2(-s * 0.3, -s * 0.15), c + vec2(s * 0.3, -s * 0.15), c + vec2(0.0, s * 0.2)], col, Stroke::NONE));
}
pub fn key(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.075;
    p.circle_stroke(c + vec2(-s * 0.18, 0.0), s * 0.16, st(col, w));
    line(p, vec![c + vec2(-s * 0.02, 0.0), c + vec2(s * 0.38, 0.0), c + vec2(s * 0.38, s * 0.14)], col, w);
    line(p, vec![c + vec2(s * 0.22, 0.0), c + vec2(s * 0.22, s * 0.12)], col, w);
}

// ------------------------------------------------------------- folders with an identifying glyph

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FolderKind {
    Plain,
    Home,
    ProviderStorage,
    Sd,
    Download,
    Music,
    Documents,
    Pictures,
    Video,
    Android,
}

/// Pick a glyph from a folder's name (case-insensitive).
pub fn folder_kind(name: &str) -> FolderKind {
    match name.to_lowercase().as_str() {
        "download" | "downloads" => FolderKind::Download,
        "music" | "audio" | "podcasts" | "ringtones" | "notifications" | "alarms" | "recordings" => FolderKind::Music,
        "documents" | "docs" | "books" => FolderKind::Documents,
        "pictures" | "dcim" | "camera" | "screenshots" | "photos" => FolderKind::Pictures,
        "movies" | "videos" | "video" => FolderKind::Video,
        "android" => FolderKind::Android,
        _ => FolderKind::Plain,
    }
}

/// Folder icon with a glyph, for the side panel (internal storage / SD card / favorites).
pub fn place_icon(p: &Painter, r: Rect, kind: FolderKind, folder: Color32) {
    let s = r.width();
    let c = r.center();
    match kind {
        FolderKind::Sd => return sd_card(p, r),
        FolderKind::Home => return device_storage(p, r),
        FolderKind::ProviderStorage => return provider_storage(p, r),
        _ => {}
    }
    let body = Rect::from_center_size(c + vec2(0.0, s * 0.06), vec2(s * 0.86, s * 0.62));
    let tab = Rect::from_min_size(pos2(body.left(), body.top() - s * 0.1), vec2(s * 0.36, s * 0.16));
    let darker = Color32::from_rgb((folder.r() as f32 * 0.78) as u8, (folder.g() as f32 * 0.78) as u8, (folder.b() as f32 * 0.78) as u8);
    p.rect_filled(tab, 2.0, darker);
    p.rect_filled(body.translate(vec2(0.0, -s * 0.03)), 3.0, darker);
    p.rect_filled(Rect::from_min_max(pos2(body.left(), body.top() + s * 0.05), body.max), 3.0, folder);
    if kind != FolderKind::Plain {
        folder_glyph(p, c + vec2(0.0, s * 0.1), s * 0.36, kind, darker);
    }
}

pub fn folder_glyph(p: &Painter, c: Pos2, s: f32, kind: FolderKind, col: Color32) {
    let w = (s * 0.14).max(1.2);
    match kind {
        FolderKind::Plain => {}
        FolderKind::Home | FolderKind::ProviderStorage => {
            line(p, vec![c + vec2(-s * 0.48, -s * 0.02), c + vec2(0.0, -s * 0.44), c + vec2(s * 0.48, -s * 0.02)], col, w);
            p.rect_filled(Rect::from_min_max(c + vec2(-s * 0.32, -s * 0.06), c + vec2(s * 0.32, s * 0.42)), 1.0, col);
        }
        FolderKind::Sd => {
            p.add(Shape::convex_polygon(
                vec![c + vec2(-s * 0.14, -s * 0.46), c + vec2(s * 0.34, -s * 0.46), c + vec2(s * 0.34, s * 0.46), c + vec2(-s * 0.34, s * 0.46), c + vec2(-s * 0.34, -s * 0.26)],
                col,
                Stroke::NONE,
            ));
        }
        FolderKind::Download => {
            line(p, vec![c + vec2(0.0, -s * 0.46), c + vec2(0.0, s * 0.18)], col, w * 1.2);
            line(p, vec![c + vec2(-s * 0.28, -s * 0.06), c + vec2(0.0, s * 0.22), c + vec2(s * 0.28, -s * 0.06)], col, w * 1.2);
            line(p, vec![c + vec2(-s * 0.4, s * 0.44), c + vec2(s * 0.4, s * 0.44)], col, w * 1.2);
        }
        FolderKind::Music => {
            p.circle_filled(c + vec2(-s * 0.18, s * 0.28), s * 0.17, col);
            line(p, vec![c + vec2(-s * 0.03, s * 0.28), c + vec2(-s * 0.03, -s * 0.44), c + vec2(s * 0.3, -s * 0.3)], col, w * 1.1);
        }
        FolderKind::Documents => {
            let r = Rect::from_center_size(c, vec2(s * 0.62, s * 0.84));
            p.rect_filled(r, 1.0, col);
            let bg = Color32::from_white_alpha(170);
            for k in 0..3 {
                let y = r.top() + s * (0.22 + 0.2 * k as f32);
                line(p, vec![pos2(r.left() + s * 0.12, y), pos2(r.right() - s * 0.12, y)], bg, w * 0.8);
            }
        }
        FolderKind::Pictures => {
            let r = Rect::from_center_size(c, vec2(s * 0.86, s * 0.7));
            p.rect_filled(r, 1.5, col);
            let bg = Color32::from_white_alpha(170);
            p.add(Shape::convex_polygon(vec![r.left_bottom() + vec2(s * 0.08, -s * 0.06), c + vec2(-s * 0.08, -s * 0.06), c + vec2(s * 0.06, s * 0.12), r.right_bottom() + vec2(-s * 0.08, -s * 0.06)], bg, Stroke::NONE));
        }
        FolderKind::Video => {
            p.add(Shape::convex_polygon(vec![c + vec2(-s * 0.3, -s * 0.38), c + vec2(s * 0.4, 0.0), c + vec2(-s * 0.3, s * 0.38)], col, Stroke::NONE));
        }
        FolderKind::Android => {
            let head = Rect::from_center_size(c + vec2(0.0, s * 0.12), vec2(s * 0.8, s * 0.5));
            p.rect_filled(head, s * 0.24, col);
            line(p, vec![c + vec2(-s * 0.24, -s * 0.16), c + vec2(-s * 0.36, -s * 0.36)], col, w);
            line(p, vec![c + vec2(s * 0.24, -s * 0.16), c + vec2(s * 0.36, -s * 0.36)], col, w);
        }
    }
}

// ------------------------------------------------------------- more toolbar glyphs

/// Two overlapping check marks (multi-select).
pub fn double_check(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.085;
    line(p, vec![c + vec2(-s * 0.46, s * 0.02), c + vec2(-s * 0.26, s * 0.22), c + vec2(s * 0.12, -s * 0.2)], col, w);
    line(p, vec![c + vec2(-s * 0.12, s * 0.06), c + vec2(0.04, s * 0.22), c + vec2(s * 0.46, -s * 0.22)], col, w);
}

/// Plus inside a circle (create).
pub fn plus_circle(p: &Painter, c: Pos2, s: f32, col: Color32) {
    p.circle_stroke(c, s * 0.4, Stroke::new(s * 0.08, col));
    line(p, vec![c + vec2(-s * 0.2, 0.0), c + vec2(s * 0.2, 0.0)], col, s * 0.085);
    line(p, vec![c + vec2(0.0, -s * 0.2), c + vec2(0.0, s * 0.2)], col, s * 0.085);
}

pub fn search(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let r = s * 0.27;
    let cc = c + vec2(-s * 0.08, -s * 0.08);
    p.circle_stroke(cc, r, Stroke::new(s * 0.085, col));
    let a = cc + vec2(r * 0.72, r * 0.72);
    line(p, vec![a, a + vec2(s * 0.26, s * 0.26)], col, s * 0.1);
}

// ------------------------------------------------------------- search filter chip glyphs (filled, colored)

pub fn chip_glyph(p: &Painter, c: Pos2, s: f32, which: usize, col: Color32) {
    match which {
        0 => {
            // folder
            let body = Rect::from_center_size(c + vec2(0.0, s * 0.06), vec2(s * 0.9, s * 0.62));
            p.rect_filled(Rect::from_min_size(pos2(body.left(), body.top() - s * 0.1), vec2(s * 0.38, s * 0.16)), 2.0, col);
            p.rect_filled(body, 3.0, col);
        }
        1 => {
            // APK: phone outline
            let r = Rect::from_center_size(c, vec2(s * 0.56, s * 0.86));
            p.rect_stroke(r, 3.0, Stroke::new(s * 0.09, col), StrokeKind::Middle);
            line(p, vec![pos2(r.left(), r.top() + s * 0.14), pos2(r.right(), r.top() + s * 0.14)], col, s * 0.07);
        }
        2 => {
            // archive: box with down arrow
            let r = Rect::from_center_size(c + vec2(0.0, s * 0.06), vec2(s * 0.84, s * 0.66));
            p.rect_filled(r, 2.0, col);
            let w = Color32::WHITE;
            line(p, vec![c + vec2(0.0, -s * 0.1), c + vec2(0.0, s * 0.22)], w, s * 0.08);
            line(p, vec![c + vec2(-s * 0.14, s * 0.08), c + vec2(0.0, s * 0.22), c + vec2(s * 0.14, s * 0.08)], w, s * 0.08);
        }
        3 => {
            // audio: headphones
            let r = s * 0.34;
            let pts: Vec<Pos2> = (0..=16).map(|k| { let a = std::f32::consts::PI * (1.0 + k as f32 / 16.0); c + vec2(a.cos() * r, a.sin() * r + s * 0.08) }).collect();
            p.add(Shape::line(pts, Stroke::new(s * 0.09, col)));
            p.rect_filled(Rect::from_center_size(c + vec2(-r, s * 0.26), vec2(s * 0.16, s * 0.32)), 2.0, col);
            p.rect_filled(Rect::from_center_size(c + vec2(r, s * 0.26), vec2(s * 0.16, s * 0.32)), 2.0, col);
        }
        4 => {
            // document
            let r = Rect::from_center_size(c, vec2(s * 0.66, s * 0.86));
            p.rect_filled(r, 2.0, col);
            for k in 0..3 {
                let y = r.top() + s * (0.24 + 0.18 * k as f32);
                line(p, vec![pos2(r.left() + s * 0.12, y), pos2(r.right() - s * 0.12, y)], Color32::WHITE, s * 0.07);
            }
        }
        5 => {
            // PDF
            let r = Rect::from_center_size(c, vec2(s * 0.7, s * 0.86));
            p.rect_filled(r, 2.0, col);
            p.text(c, Align2::CENTER_CENTER, "PDF", FontId::proportional(s * 0.26), Color32::WHITE);
        }
        6 => {
            // image
            let r = Rect::from_center_size(c, vec2(s * 0.86, s * 0.7));
            p.rect_filled(r, 2.0, col);
            p.add(Shape::convex_polygon(vec![r.left_bottom() + vec2(s * 0.08, -s * 0.08), c + vec2(-s * 0.08, -s * 0.06), c + vec2(s * 0.08, s * 0.1), r.right_bottom() + vec2(-s * 0.08, -s * 0.08)], Color32::WHITE, Stroke::NONE));
        }
        _ => {
            // video: clapperboard
            let r = Rect::from_center_size(c + vec2(0.0, s * 0.08), vec2(s * 0.86, s * 0.6));
            p.rect_filled(r, 2.0, col);
            p.rect_filled(Rect::from_min_size(pos2(r.left(), r.top() - s * 0.18), vec2(s * 0.86, s * 0.14)), 1.0, col);
        }
    }
}

/// Internal storage: a device (rounded body with a light screen).
pub fn device_storage(p: &Painter, r: Rect) {
    draw_storage(p, r, rgb_of(&PLACE_RGB));
}

pub fn provider_storage(p: &Painter, r: Rect) {
    draw_storage(p, r, rgb_of(&PROVIDER_RGB));
}

fn draw_storage(p: &Painter, r: Rect, col: Color32) {
    if place_bitmap(p, r, 0, col) {
        return;
    }
    let s = r.width();
    let c = r.center();
    let body = Rect::from_center_size(c, vec2(s * 0.70, s * 0.88));
    p.rect_filled(body, s * 0.11, col);
    let screen = Rect::from_min_max(pos2(body.left() + s * 0.1, body.top() + s * 0.14), pos2(body.right() - s * 0.1, body.bottom() - s * 0.2));
    p.rect_filled(screen, s * 0.04, Color32::from_white_alpha(235));
    p.rect_filled(Rect::from_center_size(pos2(c.x, body.bottom() - s * 0.1), vec2(s * 0.2, s * 0.045)), s * 0.02, Color32::from_white_alpha(235));
}

/// SD card: card silhouette with a clipped corner, contacts and a light label.
pub fn sd_card(p: &Painter, r: Rect) {
    if place_bitmap(p, r, 2, rgb_of(&SD_RGB)) {
        return;
    }
    let s = r.width();
    let c = r.center();
    let col = rgb_of(&SD_RGB);
    let (l, rt, t, b) = (c.x - s * 0.34, c.x + s * 0.34, c.y - s * 0.44, c.y + s * 0.44);
    let body = vec![pos2(l + s * 0.22, t), pos2(rt - s * 0.06, t), pos2(rt, t + s * 0.06), pos2(rt, b - s * 0.06), pos2(rt - s * 0.06, b), pos2(l + s * 0.06, b), pos2(l, b - s * 0.06), pos2(l, t + s * 0.22)];
    p.add(Shape::convex_polygon(body, col, Stroke::NONE));
    let w = Color32::from_white_alpha(235);
    for k in 0..4 {
        let x = l + s * 0.25 + k as f32 * s * 0.1;
        p.rect_filled(Rect::from_min_size(pos2(x, t + s * 0.08), vec2(s * 0.055, s * 0.16)), 0.5, w);
    }
    p.rect_stroke(Rect::from_min_max(pos2(l + s * 0.12, c.y - s * 0.02), pos2(rt - s * 0.12, b - s * 0.12)), s * 0.04, Stroke::new((s * 0.07).max(1.2), w), StrokeKind::Inside);
}

/// Three horizontal lines (view / sort menu).
pub fn hamburger(p: &Painter, c: Pos2, s: f32, col: Color32) {
    for k in [-1.0, 0.0, 1.0] {
        line(p, vec![c + vec2(-s * 0.34, k * s * 0.24), c + vec2(s * 0.34, k * s * 0.24)], col, s * 0.09);
    }
}

// ------------------------------------------------------------- view / sort box tiles

pub fn tile_icon(p: &Painter, c: Pos2, s: f32, which: &str, col: Color32) {
    let w = s * 0.08;
    match which {
        "detailed" => {
            for k in 0..3 {
                let y = c.y + (k as f32 - 1.0) * s * 0.3;
                p.rect_filled(Rect::from_center_size(pos2(c.x - s * 0.32, y), vec2(s * 0.2, s * 0.2)), 1.0, col);
                p.rect_filled(Rect::from_min_max(pos2(c.x - s * 0.16, y - s * 0.1), pos2(c.x + s * 0.44, y + s * 0.1)), 1.0, col);
            }
        }
        "compact" => {
            for k in 0..4 {
                let y = c.y + (k as f32 - 1.5) * s * 0.22;
                p.circle_filled(pos2(c.x - s * 0.36, y), s * 0.055, col);
                line(p, vec![pos2(c.x - s * 0.2, y), pos2(c.x + s * 0.44, y)], col, w);
            }
        }
        "grid" => {
            for i in 0..3 {
                for j in 0..3 {
                    let q = c + vec2((i as f32 - 1.0) * s * 0.3, (j as f32 - 1.0) * s * 0.3);
                    p.rect_filled(Rect::from_center_size(q, vec2(s * 0.22, s * 0.22)), 1.0, col);
                }
            }
        }
        "hidden" => {
            // half-shown page: solid left half, dashed right half
            let r = Rect::from_center_size(c, vec2(s * 0.62, s * 0.84));
            p.rect_filled(Rect::from_min_max(r.min, pos2(c.x, r.bottom())), 2.0, col);
            for k in 0..4 {
                let y = r.top() + k as f32 * s * 0.22;
                line(p, vec![pos2(r.right(), y), pos2(r.right(), y + s * 0.12)], col, w);
                line(p, vec![pos2(c.x + s * 0.06, if k % 2 == 0 { r.top() } else { r.bottom() }), pos2(c.x + s * 0.2, if k % 2 == 0 { r.top() } else { r.bottom() })], col, w);
            }
        }
        "name" => {
            p.text(c + vec2(0.0, s * 0.04), Align2::CENTER_CENTER, "AZ", FontId::proportional(s * 0.62), col);
            line(p, vec![c + vec2(-s * 0.14, -s * 0.36), c + vec2(0.0, -s * 0.46), c + vec2(s * 0.14, -s * 0.36)], col, w);
        }
        "size" => {
            for (k, len) in [0.8f32, 0.56, 0.32].iter().enumerate() {
                let y = c.y + (k as f32 - 1.0) * s * 0.26;
                line(p, vec![pos2(c.x - s * 0.4, y), pos2(c.x - s * 0.4 + s * len, y)], col, w * 1.2);
            }
        }
        "date" => {
            let r = Rect::from_center_size(c + vec2(0.0, s * 0.04), vec2(s * 0.78, s * 0.74));
            p.rect_filled(r, 3.0, col);
            let inner = Rect::from_min_max(pos2(r.left() + s * 0.1, r.top() + s * 0.2), pos2(r.right() - s * 0.1, r.bottom() - s * 0.1));
            p.rect_filled(inner, 1.0, Color32::from_black_alpha(140));
            p.rect_filled(Rect::from_min_size(inner.min + vec2(s * 0.06, s * 0.06), vec2(s * 0.18, s * 0.16)), 1.0, col);
            for dx in [-0.2, 0.2] {
                line(p, vec![c + vec2(dx * s, -s * 0.44), c + vec2(dx * s, -s * 0.3)], col, w * 1.2);
            }
        }
        "type" => {
            let r = Rect::from_center_size(c, vec2(s * 0.62, s * 0.84));
            let fold = s * 0.22;
            p.add(Shape::convex_polygon(vec![r.left_top(), pos2(r.right() - fold, r.top()), pos2(r.right(), r.top() + fold), r.right_bottom(), r.left_bottom()], col, Stroke::NONE));
        }
        _ => {
            // desc / asc: up and down arrows
            line(p, vec![c + vec2(-s * 0.16, s * 0.4), c + vec2(-s * 0.16, -s * 0.4)], col, w);
            line(p, vec![c + vec2(-s * 0.3, -s * 0.26), c + vec2(-s * 0.16, -s * 0.4), c + vec2(-s * 0.02, -s * 0.26)], col, w);
            line(p, vec![c + vec2(s * 0.16, -s * 0.4), c + vec2(s * 0.16, s * 0.4)], col, w);
            line(p, vec![c + vec2(s * 0.02, s * 0.26), c + vec2(s * 0.16, s * 0.4), c + vec2(s * 0.3, s * 0.26)], col, w);
        }
    }
}

/// Arrow down onto a tray with a small phone outline (install).
pub fn install(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = s * 0.08;
    let r = Rect::from_center_size(c + vec2(0.0, s * 0.02), vec2(s * 0.52, s * 0.8));
    p.rect_stroke(r, 3.0, Stroke::new(w, col), StrokeKind::Middle);
    line(p, vec![c + vec2(0.0, -s * 0.22), c + vec2(0.0, s * 0.14)], col, w);
    line(p, vec![c + vec2(-s * 0.13, s * 0.01), c + vec2(0.0, s * 0.14), c + vec2(s * 0.13, s * 0.01)], col, w);
    line(p, vec![c + vec2(-s * 0.07, s * 0.3), c + vec2(s * 0.07, s * 0.3)], col, w);
}

pub static FILE_TEX: std::sync::Mutex<Vec<eframe::egui::TextureHandle>> = std::sync::Mutex::new(Vec::new());
pub static FILE_COLORS: std::sync::Mutex<[u32; 6]> = std::sync::Mutex::new([0x1000000; 6]);
fn draw_file_bitmap(p: &Painter, r: Rect, kind: FileIcon) -> bool {
    let k = match kind { FileIcon::Pdf => 0, FileIcon::Audio => 1, FileIcon::Video => 2, FileIcon::Doc => 3, FileIcon::Text => 4, FileIcon::Other => 5, _ => return false };
    let r = Rect::from_center_size(r.center(), r.size() * 0.9);
    let textures = FILE_TEX.lock().unwrap();
    let Some(tex) = textures.get(3*k) else { return false };
    let rgb = FILE_COLORS.lock().unwrap()[k];
    let tint = Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
    let uv = Rect::from_min_max(pos2(0.,0.),pos2(1.,1.));
    if rgb == 0x1000000 { p.image(tex.id(), r, uv, Color32::WHITE); }
    else { p.image(textures[3*k+1].id(), r, uv, tint); p.image(textures[3*k+2].id(), r, uv, Color32::WHITE); }
    true
}

pub static VECTOR_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Bulleted list glyph matching the View / Sort control.
pub fn list_menu(p: &Painter, c: Pos2, size: f32, color: Color32) {
    for y in [-0.28, 0.0, 0.28] {
        let cy = c.y + y * size;
        p.rect_filled(Rect::from_center_size(pos2(c.x - size * 0.38, cy), vec2(size * 0.10, size * 0.10)), 0.0, color);
        p.line_segment([pos2(c.x - size * 0.16, cy), pos2(c.x + size * 0.43, cy)], Stroke::new(size * 0.09, color));
    }
}

// Optional user artwork: ZIP, RAR, 7z, internal storage and SD card.
pub static CUSTOM_ART: std::sync::Mutex<Vec<Option<[eframe::egui::TextureHandle;2]>>> = std::sync::Mutex::new(Vec::new());
fn draw_custom_art(p:&Painter,r:Rect,index:usize,color:Color32)->bool{
    let art=CUSTOM_ART.lock().unwrap();
    let Some(Some(layers))=art.get(index) else{return false;};
    let uv=Rect::from_min_max(pos2(0.0,0.0),pos2(1.0,1.0));
    p.image(layers[0].id(),r,uv,color);p.image(layers[1].id(),r,uv,Color32::WHITE);true
}
