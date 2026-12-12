//! Built-in text editor, image viewer and image thumbnails.
use super::*;
use std::io::Read;

pub const TEXT_EXTS: [&str; 40] = [
    "txt", "log", "md", "markdown", "json", "xml", "ini", "cfg", "conf", "csv", "tsv", "sh", "bat", "cmd", "ps1", "py", "rs", "java", "kt", "c", "h", "cpp", "hpp", "cs", "js", "ts", "html", "htm", "css", "yml", "yaml", "toml", "properties", "prop", "nfo", "srt", "lua", "gradle", "sql", "diz",
];
pub const IMAGE_EXTS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"];
const TEXT_LIMIT: u64 = 4 << 20;

pub fn is_text(name: &str) -> bool {
    TEXT_EXTS.contains(&ext_of(name).as_str())
}
pub fn is_image(name: &str) -> bool {
    IMAGE_EXTS.contains(&ext_of(name).as_str())
}

pub enum Viewer {
    Text { path: PathBuf, text: String, orig: String, read_only: bool, note: String, discard_armed: bool },
    Image { list: Vec<PathBuf>, idx: usize, tex: Option<egui::TextureHandle>, size: Vec2, zoom: f32, pan: Vec2, err: Option<String>, gen: u64 },
}

/// Decode an image file, scaled down so its longer side is at most `max` pixels.
pub fn decode(path: &Path, max: u32) -> Result<egui::ColorImage, String> {
    let r = image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    let img = r.decode().map_err(|e| e.to_string())?;
    let img = if img.width() > max || img.height() > max { img.thumbnail(max, max) } else { img };
    let rgba = img.to_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

impl ArcBox {
    pub(crate) fn open_text(&mut self, path: PathBuf, read_only: bool) {
        let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let mut buf = vec![];
        if let Ok(f) = std::fs::File::open(&path) {
            let _ = f.take(TEXT_LIMIT).read_to_end(&mut buf);
        }
        let binary = buf.iter().take(8192).any(|&b| b == 0);
        let text = String::from_utf8_lossy(&buf).to_string();
        let mut note = String::new();
        let mut ro = read_only;
        if len > TEXT_LIMIT {
            note = "Only the first 4 MB are shown (read-only)".into();
            ro = true;
        } else if binary {
            note = "Binary file (read-only)".into();
            ro = true;
        } else if std::str::from_utf8(&buf).is_err() {
            note = "Not UTF-8 text (read-only)".into();
            ro = true;
        }
        self.viewer = Some(Viewer::Text { path, orig: text.clone(), text, read_only: ro, note, discard_armed: false });
        self.screen = Screen::Viewer;
        self.editor_focus=false;self.editor_moves.clear();
        nav_set_active(true);
    }

    pub(crate) fn open_image(&mut self, path: PathBuf) {
        let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let mut list: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file() && is_image(&p.file_name().unwrap_or_default().to_string_lossy())).collect())
            .unwrap_or_default();
        list.sort_by(|a, b| natural(&a.to_string_lossy(), &b.to_string_lossy()));
        let idx = list.iter().position(|p| *p == path).unwrap_or_else(|| {
            list.insert(0, path.clone());
            0
        });
        self.viewer = Some(Viewer::Image { list, idx, tex: None, size: Vec2::ZERO, zoom: 1.0, pan: Vec2::ZERO, err: None, gen: 0 });
        self.screen = Screen::Viewer;
        self.load_image();
    }

    fn load_image(&mut self) {
        let Some(Viewer::Image { list, idx, tex, err, gen, zoom, pan, .. }) = &mut self.viewer else { return };
        if list.len() == 1 && !list[0].exists() && tex.is_some() { return; }
        *tex = None;
        *err = None;
        *zoom = 1.0;
        *pan = Vec2::ZERO;
        *gen += 1;
        let (path, g) = (list[*idx].clone(), *gen);
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let r = decode(&path, 4096);
            let _ = tx.send(Msg::Image { gen: g, img: r });
            ctx.request_repaint();
        });
    }

    pub(crate) fn image_loaded(&mut self, g: u64, img: Result<egui::ColorImage, String>) {
        let ctx = self.ctx.clone();
        if let Some(Viewer::Image { tex, size, err, gen, .. }) = &mut self.viewer {
            if *gen != g {
                return;
            }
            match img {
                Ok(i) => {
                    *size = vec2(i.size[0] as f32, i.size[1] as f32);
                    *tex = Some(ctx.load_texture("viewer", i, egui::TextureOptions::LINEAR));
                }
                Err(e) => *err = Some(e),
            }
        }
    }

    /// Back from a viewer. Returns false if a dialog/arming swallowed it.
    pub(crate) fn close_viewer(&mut self) {
        if let Some(Viewer::Text { text, orig, discard_armed, .. }) = &mut self.viewer {
            if text != orig && !*discard_armed {
                *discard_armed = true;
                self.toast("Unsaved changes — press Back again to discard".into());
                return;
            }
        }
        self.viewer = None;
        self.screen = Screen::Browser;
        self.refresh();
    }

    fn save_text(&mut self) {
        let Some(Viewer::Text { path, text, orig, read_only: false, .. }) = &mut self.viewer else { return };
        match std::fs::write(&*path, text.as_bytes()) {
            Ok(()) => {
                *orig = text.clone();
                self.toast("Saved".into());
            }
            Err(e) => self.dialog = Dialog::Message { title: "Save failed".into(), text: e.to_string() },
        }
    }

    pub(crate) fn viewer_pad(&mut self, p: Pad) {
        if matches!(self.viewer,Some(Viewer::Text{..})) {
            if matches!(p,Pad::SUp|Pad::SDown|Pad::SLeft|Pad::SRight){self.editor_moves.push(p);self.ctx.request_repaint();return;}
            if matches!(p,Pad::A){self.editor_focus=true;self.ctx.request_repaint();return;}
        }
        let p = dpad_of(p);
        match &mut self.viewer {
            Some(Viewer::Image { list, idx, zoom, pan, .. }) => {
                let n = list.len();
                match p {
                    Pad::Left | Pad::L1 if *zoom <= 1.0 && n > 1 => {
                        *idx = (*idx + n - 1) % n.max(1);
                        self.load_image();
                    }
                    Pad::Right | Pad::R1 if *zoom <= 1.0 && n > 1 => {
                        *idx = (*idx + 1) % n.max(1);
                        self.load_image();
                    }
                    Pad::Left => pan.x += 80.0,
                    Pad::Right => pan.x -= 80.0,
                    Pad::Up if *zoom > 1.0 => pan.y += 80.0,
                    Pad::Down if *zoom > 1.0 => pan.y -= 80.0,
                    Pad::R2 | Pad::A | Pad::X => *zoom = (*zoom * 1.5).min(16.0),
                    Pad::L2 | Pad::Y => {
                        *zoom = (*zoom / 1.5).max(1.0);
                        if *zoom <= 1.0 {
                            *pan = Vec2::ZERO;
                        }
                    }
                    _ => {}
                }
            }
            Some(Viewer::Text { .. }) => match p {
                Pad::Up => self.text_scroll -= 60.0,
                Pad::Down => self.text_scroll += 60.0,
                Pad::L1 => self.text_scroll -= 600.0,
                Pad::R1 => self.text_scroll += 600.0,
                Pad::L2 => self.text_scroll = f32::NEG_INFINITY,
                Pad::R2 => self.text_scroll = f32::INFINITY,
                Pad::Start => self.save_text(),
                _ => {}
            },
            None => {}
        }
    }

    pub(crate) fn viewer_screen(&mut self, ui: &mut Ui, t: &Theme) {
        let mut back = false;
        let mut save = false;
        let mut nav: i32 = 0;
        let (title, sub, can_save) = match &self.viewer {
            Some(Viewer::Text { path, text, orig, read_only, note, .. }) => {
                let n = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                let dirty = text != orig;
                (if dirty { format!("{n} *") } else { n }, if note.is_empty() { path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default() } else { note.clone() }, !*read_only && dirty)
            }
            Some(Viewer::Image { list, idx, zoom, .. }) => (
                list[*idx].file_name().unwrap_or_default().to_string_lossy().to_string(),
                format!("{} / {}{}", idx + 1, list.len(), if *zoom > 1.0 { format!("   {:.0}%", zoom * 100.0) } else { String::new() }),
                false,
            ),
            None => return,
        };
        let is_image = matches!(self.viewer, Some(Viewer::Image { .. }));
        egui::Panel::bottom("vbar").exact_size(if ui.ctx().content_rect().height() > ui.ctx().content_rect().width() { 56.0 } else { 48.0 }).resizable(false).frame(egui::Frame::new().fill(t.bar)).show(ui, |ui| {
            let r = ui.max_rect();
            let cy = r.center().y;
            if icon_btn(ui, Rect::from_center_size(pos2(r.left() + 28.0, cy), vec2(48.0, 48.0)), "vback", icons::back, t.bar_fg).clicked() {
                back = true;
            }
            let mut x = r.right() - 4.0;
            if is_image {
                for (id, g, d) in [("vnext", icons::forward as Glyph, 1), ("vprev", icons::back as Glyph, -1)] {
                    if icon_btn(ui, Rect::from_center_size(pos2(x - 22.0, cy), vec2(44.0, 48.0)), id, g, t.bar_fg).clicked() {
                        nav = d;
                    }
                    x -= 44.0;
                }
            } else if can_save {
                if icon_btn(ui, Rect::from_center_size(pos2(x - 22.0, cy), vec2(44.0, 48.0)), "vsave", icons::check, t.bar_fg).clicked() {
                    save = true;
                }
                x -= 44.0;
            }
            text(ui.painter(), pos2(r.left() + 64.0, cy - 19.0), &title, 17.0, t.bar_fg, x - r.left() - 70.0, true);
            text_tail(ui.painter(), pos2(r.left() + 64.0, cy + 1.0), &sub, 14.0, t.bar_fg, x - r.left() - 70.0);
        });
        let scroll_req = std::mem::replace(&mut self.text_scroll, 0.0);
        let focus=std::mem::take(&mut self.editor_focus);
        let moves=std::mem::take(&mut self.editor_moves);
        match &mut self.viewer {
            Some(Viewer::Text { text, read_only, .. }) => {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(t.bg).inner_margin(6.0)).show(ui, |ui| {
                    let mut sa = egui::ScrollArea::both().auto_shrink(false).id_salt("textview");
                    if scroll_req != 0.0 {
                        let cur = ui.ctx().data(|d| d.get_temp::<f32>(Id::new("textview_off"))).unwrap_or(0.0);
                        let to = if scroll_req.is_infinite() { if scroll_req > 0.0 { 1e9 } else { 0.0 } } else { (cur + scroll_req).max(0.0) };
                        sa = sa.vertical_scroll_offset(to);
                    }
                    let out = sa.show(ui, |ui| {
                        let mut te = egui::TextEdit::multiline(&mut *text).id_salt("editor_text").font(FontId::monospace(14.0 * self.s.fs())).text_color(t.text).frame(egui::Frame::NONE).desired_width(f32::INFINITY).lock_focus(true);
                        if *read_only {
                            te = te.interactive(false);
                        }
                        let mut output=te.show(ui);
                        if !*read_only && (focus || output.response.clicked()) {output.response.request_focus();platform::show_keyboard();}
                        if !moves.is_empty() && !*read_only {
                            let mut cursor=output.state.cursor.char_range().map(|r|r.primary).unwrap_or(egui::text::CCursor::new(0));
                            for movement in &moves {
                                cursor=match movement {
                                    Pad::SLeft=>egui::text::CCursor::new(cursor.index.saturating_sub(1)),
                                    Pad::SRight=>egui::text::CCursor::new((cursor.index+1).min(egui::text::CharIndex(text.chars().count()))),
                                    Pad::SUp=>output.galley.cursor_up_one_row(&cursor,None).0,
                                    Pad::SDown=>output.galley.cursor_down_one_row(&cursor,None).0,
                                    _=>cursor,
                                };
                            }
                            output.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(cursor)));
                            output.state.store(ui.ctx(),output.response.id);
                            output.response.request_focus();
                            let caret=output.galley.pos_from_cursor(cursor).translate(output.galley_pos.to_vec2());
                            ui.scroll_to_rect(caret,Some(egui::Align::Center));
                        }
                        if nav_active() && !output.response.has_focus() {focus_fill(ui.painter(),output.response.rect.intersect(ui.clip_rect()));}

                    });
                    ui.ctx().data_mut(|d| d.insert_temp(Id::new("textview_off"), out.state.offset().y));
                });
            }
            Some(Viewer::Image { tex, size, zoom, pan, err, .. }) => {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK)).show(ui, |ui| {
                    let area = ui.max_rect();
                    let resp = ui.interact(area, Id::new("imgview"), Sense::click_and_drag());
                    let zd = ui.input(|i| i.zoom_delta());
                    if zd != 1.0 {
                        *zoom = (*zoom * zd).clamp(1.0, 16.0);
                    }
                    if resp.double_clicked() {
                        *zoom = if *zoom > 1.0 { 1.0 } else { 2.5 };
                        *pan = Vec2::ZERO;
                    }
                    if *zoom > 1.0 {
                        *pan += resp.drag_delta();
                    } else {
                        if resp.drag_stopped() {
                            let dx = resp.drag_motion().x;
                            let _ = dx;
                        }
                        let total = ui.input(|i| i.pointer.press_origin().zip(i.pointer.interact_pos()).map(|(a, b)| b.x - a.x));
                        if resp.drag_stopped() {
                            if let Some(d) = total {
                                if d < -80.0 {
                                    nav = 1;
                                } else if d > 80.0 {
                                    nav = -1;
                                }
                            }
                        }
                        *pan = Vec2::ZERO;
                    }
                    match (&tex, &err) {
                        (Some(tx), _) => {
                            let fit = (area.width() / size.x).min(area.height() / size.y).min(1.0_f32.max(area.width() / size.x).min(area.height() / size.y));
                            let sz = *size * fit * *zoom;
                            let r = Rect::from_center_size(area.center() + *pan, sz);
                            ui.painter().with_clip_rect(area).image(tx.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                        (None, Some(e)) => {
                            ui.painter().text(area.center(), Align2::CENTER_CENTER, format!("Can't show this image:\n{e}"), FontId::proportional(16.0), Color32::WHITE);
                        }
                        _ => spinner(ui, area.center(), 18.0, Color32::WHITE),
                    }
                });
            }
            None => {}
        }
        if save {
            self.save_text();
        }
        if nav != 0 {
            if let Some(Viewer::Image { list, idx, .. }) = &mut self.viewer {
                let n = list.len().max(1);
                *idx = ((*idx as i32 + nav).rem_euclid(n as i32)) as usize;
            }
            self.load_image();
        }
        if back {
            self.close_viewer();
        }
        let ctx = ui.ctx().clone();
        self.dialogs(&ctx, t);
    }

    // ------------------------------------------------------------ thumbnails

    pub(crate) fn request_thumbs(&mut self, need: &[String]) {
        for p in need {
            if !self.thumbs.contains_key(p) && self.thumb_req.insert(p.clone()) {
                let _ = self.thumb_tx.send(p.clone());
            }
        }
    }

    pub(crate) fn start_thumb_worker(&mut self) {
        let (ttx, trx) = channel::<String>();
        self.thumb_tx = ttx;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let px = (48.0 * ctx.pixels_per_point()).ceil().clamp(64.0, 192.0) as u32;
        std::thread::spawn(move || {
            while let Ok(path) = trx.recv() {
                let original_path = path.clone();
                let mut temp = None;
                let path = if path.starts_with("arc\0") {
                    let parts: Vec<&str> = path.split('\0').collect();
                    if parts.len() == 4 {
                        let result = archive::detect_name(parts[1]).and_then(|kind| archive::read_small_entry(Path::new(parts[1]), kind, parts[2], parts[3], 10 << 20).ok());
                        let cache = data_dir().join("thumbnail-cache"); let _ = std::fs::create_dir_all(&cache);
                        let output = cache.join(format!("preview.{}",ext_of(parts[2])));
                        if let Some(bytes) = result { if std::fs::write(&output, bytes).is_ok() { temp = Some(output.clone()); output.to_string_lossy().into_owned() } else { String::new() } } else { String::new() }
                    } else { String::new() }
                } else { path };
                let small = std::fs::metadata(&path).map(|m| m.len() < 40 << 20).unwrap_or(false);
                let img = if is_image(&path) { if small { decode(Path::new(&path), px).ok() } else { None } } else { platform::media_thumbnail(&path, px) };
                if let Some(temp) = temp { let _ = std::fs::remove_file(temp); }
                if tx.send(Msg::Thumb { path: original_path, img }).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
    }
}
