//! ArchComp — ad-free archive manager written in Rust.
#![allow(deprecated)]
pub mod archive;
mod backups;
pub mod splitzip;
pub mod formats;
pub mod bundle;
pub mod edit;
mod viewers;
mod saf;
mod i18n;
mod rootfs;
use viewers::Viewer;
mod undo;
mod icons;
mod ui;
mod ops;
mod autocomp;
#[cfg(target_os = "android")]
#[path = "platform_android.rs"]
mod platform;
#[cfg(not(target_os = "android"))]
#[path = "platform_mock.rs"]
mod platform;

use archive::{ArcError, Entry, Format, Kind, Overwrite, Progress};
use eframe::egui::{
    self, pos2, text::LayoutJob, vec2, Align2, Color32, CornerRadius, FontFamily, FontId, Id, Key, Pos2, Rect, Sense, Shape, Stroke, TextFormat, Ui,
    Vec2,
};
use icons::{FileIcon, Glyph};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(target_os = "android")]
static APP: std::sync::RwLock<Option<winit::platform::android::activity::AndroidApp>> = std::sync::RwLock::new(None);
#[cfg(target_os="android")]
fn android_app()->Option<winit::platform::android::activity::AndroidApp>{APP.read().ok()?.clone()}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("arcbox"));
    *APP.write().expect("Android app reference")=Some(app.clone());
    let opts = eframe::NativeOptions { android_app: Some(app), ..Default::default() };
    let _ = eframe::run_native("ArchComp", opts, Box::new(|cc| Ok(Box::new(ArcBox::new(&cc.egui_ctx)))));
}

fn data_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        if let Some(p) = android_app().and_then(|a| a.internal_data_path()) {
            return p;
        }
    }
    std::env::temp_dir().join("arcbox-data")
}

/// System bar sizes in pixels from the NativeActivity content rect (the part of the
/// window not covered by the status / navigation bars).
fn content_insets() -> Option<(f32, f32, f32, f32)> {
    #[cfg(target_os = "android")]
    {
        let app = android_app()?;
        let r = app.content_rect();
        let w = app.native_window()?;
        let (ww, wh) = (w.width(), w.height());
        if r.right <= r.left || r.bottom <= r.top || ww <= 0 {
            return None;
        }
        return Some((r.left.max(0) as f32, r.top.max(0) as f32, (ww - r.right).max(0) as f32, (wh - r.bottom).max(0) as f32));
    }
    #[allow(unreachable_code)]
    None
}

/// Saved archive passwords; legacy cleartext is migrated only after encryption succeeds.
mod pwstore {
    use super::{data_dir,platform};
    use crate::archive::{self,Kind};
    use std::{path::Path,sync::Mutex};
    pub static ENABLED: std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(true);
    static LOCK: Mutex<()>=Mutex::new(());
    static ERROR: Mutex<Option<String>>=Mutex::new(None);
    fn load() -> Result<Vec<String>,String> {
        let path=data_dir().join("passwords.vault");
        let legacy=data_dir().join("passwords.txt");
        let data=if path.exists() {
            platform::open_secret(&std::fs::read(path).map_err(|e|e.to_string())?)?
        } else if legacy.exists() {
            let plain=std::fs::read(&legacy).map_err(|e|e.to_string())?;
            let values:Vec<String>=String::from_utf8(plain).map_err(|e|e.to_string())?.lines().filter(|l|!l.is_empty()).map(str::to_owned).collect();
            store(&values)?;
            std::fs::remove_file(legacy).map_err(|e|format!("Encrypted passwords, but could not remove legacy file: {e}"))?;
            return Ok(values);
        } else {return Ok(vec![])};
        let mut values:Vec<String>=String::from_utf8(data).map_err(|e|e.to_string())?.lines().filter(|l|!l.is_empty()).map(str::to_owned).collect();
        if legacy.exists(){
            let old=std::fs::read_to_string(&legacy).map_err(|e|e.to_string())?;
            for value in old.lines().filter(|l|!l.is_empty()){if !values.iter().any(|p|p==value){values.push(value.into());}}
            store(&values)?;std::fs::remove_file(legacy).map_err(|e|format!("Could not remove legacy password file: {e}"))?;
        }
        Ok(values)
    }
    fn store(values:&[String])->Result<(),String> {
        let bytes=platform::seal_secret(values.join("\n").as_bytes())?;
        // Verify the ciphertext before replacing the vault or removing legacy data.
        let check=platform::open_secret(&bytes)?;
        if check!=values.join("\n").as_bytes(){return Err("Password encryption verification failed".into());}
        std::fs::create_dir_all(data_dir()).map_err(|e|e.to_string())?;
        let temp=data_dir().join("passwords.vault.tmp");
        std::fs::write(&temp,bytes).map_err(|e|e.to_string())?;
        std::fs::rename(temp,data_dir().join("passwords.vault")).map_err(|e|e.to_string())
    }
    fn error(e:String){let mut message=ERROR.lock().unwrap();if message.is_none(){*message=Some(format!("Saved passwords unavailable: {e}"));}}
    pub fn has_saved()->bool{data_dir().join("passwords.vault").exists()||data_dir().join("passwords.txt").exists()}
    pub fn migrate_legacy(){if data_dir().join("passwords.txt").exists(){let _guard=LOCK.lock().unwrap();if let Err(e)=load(){error(e);}}}
    pub fn take_error()->Option<String>{ERROR.lock().unwrap().take()}
    pub fn list()->Vec<String>{
        if !ENABLED.load(std::sync::atomic::Ordering::Relaxed){return vec![];}
        let _guard=LOCK.lock().unwrap();match load(){Ok(v)=>v,Err(e)=>{error(e);vec![]}}
    }
    pub fn remember(password:&str){
        if password.is_empty()||password.contains('\n')||!ENABLED.load(std::sync::atomic::Ordering::Relaxed){return;}
        let _guard=LOCK.lock().unwrap();
        match load(){Ok(mut v)=>{v.retain(|p|p!=password);v.insert(0,password.into());v.truncate(100);if let Err(e)=store(&v){error(e);}},Err(e)=>error(e)}
    }
    pub fn clear(){let _guard=LOCK.lock().unwrap();for name in ["passwords.vault","passwords.txt","passwords.vault.tmp"]{let p=data_dir().join(name);if p.exists(){if let Err(e)=std::fs::remove_file(p){error(e.to_string());}}}}
    pub fn find_for(path:&Path,kind:Kind)->Option<String>{let saved=list();match archive::list(path,kind,""){Ok(v) if v.iter().any(|e|e.encrypted)=>saved.into_iter().find(|p|archive::check_password(path,kind,&v,p)),Ok(_)=>None,Err(_)=>saved.into_iter().find(|p|archive::list(path,kind,p).is_ok())}}
}

/// Find the launcher icon PNG inside an APK (highest density, square) and return it as
/// premultiplied RGBA of `px` x `px`.
fn apk_icon_from_zip(path: &Path, px: u32) -> Option<Vec<u8>> {
    let f = std::fs::File::open(path).ok()?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).ok()?;
    let rank = |n: &str| -> i32 {
        let n = n.to_lowercase();
        if !n.starts_with("res/") || !n.ends_with(".png") {
            return -1;
        }
        let file = n.rsplit('/').next().unwrap_or("");
        let named = file.starts_with("ic_launcher") || file.starts_with("icon") || file.starts_with("app_icon") || file.starts_with("logo");
        if !named || file.contains("foreground") || file.contains("background") {
            return -1;
        }
        let dens = ["xxxhdpi", "xxhdpi", "xhdpi", "hdpi", "mdpi", "ldpi"].iter().position(|d| n.contains(d)).map(|k| 6 - k as i32).unwrap_or(0);
        dens * 10 + if file.contains("round") { 0 } else { 5 } + if n.contains("mipmap") { 2 } else { 0 }
    };
    let best = (0..z.len()).filter_map(|i| z.by_index_raw(i).ok().map(|e| (e.name().unwrap_or_default().to_string(), i))).map(|(n, i)| (rank(&n), i)).filter(|r| r.0 >= 0).max_by_key(|r| r.0)?;
    let mut data = vec![];
    std::io::Read::read_to_end(&mut z.by_index(best.1).ok()?, &mut data).ok()?;
    let img = image::load_from_memory(&data).ok()?.resize_exact(px, px, image::imageops::FilterType::Triangle).to_rgba8();
    let mut v = img.into_raw();
    for c in v.chunks_mut(4) {
        let a = c[3] as u16;
        for k in 0..3 {
            c[k] = ((c[k] as u16 * a + 127) / 255) as u8;
        }
    }
    Some(v)
}

/// Load an embedded RGBA PNG as a texture.
fn png_texture(ctx: &egui::Context, name: &str, bytes: &[u8]) -> egui::TextureHandle {
    let mut img = egui::ColorImage::new([1, 1], vec![Color32::TRANSPARENT]);
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND);
    if let Ok(mut r) = dec.read_info() {
        let mut buf = vec![0; r.output_buffer_size()];
        if let Ok(info) = r.next_frame(&mut buf) {
            if info.color_type == png::ColorType::Rgba {
                img = egui::ColorImage::from_rgba_unmultiplied([info.width as usize, info.height as usize], &buf[..info.buffer_size()]);
            }
        }
    }
    ctx.load_texture(name, img, egui::TextureOptions::LINEAR)
}

fn keep_screen_on(_on: bool) {
    #[cfg(target_os = "android")]
    if let Some(a) = android_app() {
        use winit::platform::android::activity::WindowManagerFlags as F;
        if _on {
            a.set_window_flags(F::KEEP_SCREEN_ON, F::empty());
        } else {
            a.set_window_flags(F::empty(), F::KEEP_SCREEN_ON);
        }
    }
}

const STORAGE: &str = "/storage/emulated/0";

// ================================================================ theme

#[derive(Clone, Copy)]
struct Theme {
    dark: bool,
    bar: Color32,
    bar_fg: Color32,
    bg: Color32,
    dialog: Color32,
    text: Color32,
    sub: Color32,
    divider: Color32,
    accent: Color32,
    select: Color32,
    folder: Color32,
    side: Color32,
    sub2: Color32,
    sysnav: Color32,
    pressc: Color32,
}

pub const THEME_NAMES: [&str; 14] = ["Dark", "Light", "AMOLED black", "ZArchive", "Nord", "Ocean", "Forest", "Grape", "Sunset", "Light Blue", "Sepia", "Black", "White", "Windows"];

fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

impl Theme {
    /// dark, bar, bar_fg, bg, dialog, text, sub, divider, accent, folder, side, sub2, sysnav, pressc
    #[allow(clippy::too_many_arguments)]
    fn mk(dark: bool, bar: u32, bar_fg: u32, bg: u32, dialog: u32, text: u32, sub: u32, divider: u32, accent: u32, folder: u32, side: u32, sub2: u32, sysnav: u32, pressc: u32) -> Self {
        let a = rgb(accent);
        Theme {
            dark,
            bar: rgb(bar),
            bar_fg: rgb(bar_fg),
            bg: rgb(bg),
            dialog: rgb(dialog),
            text: rgb(text),
            sub: rgb(sub),
            divider: rgb(divider),
            accent: a,
            select: Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), if dark { 60 } else { 70 }),
            folder: rgb(folder),
            side: rgb(side),
            sub2: rgb(sub2),
            sysnav: rgb(sysnav),
            pressc: rgb(pressc),
        }
    }
    fn new(kind: u8) -> Self {
        match kind {
            1 => Self::mk(false, 0xEEEEEE, 0x303030, 0xF3F3F3, 0xFFFFFF, 0x212121, 0x757575, 0xDCDCDC, 0x7E8FC3, 0xF2AB47, 0xE8E8EC, 0x606068, 0xE0E0E4, 0xC8CBD6),
            2 => Self::mk(true, 0x000000, 0xEEEEEE, 0x000000, 0x000000, 0xEEEEEE, 0x9A9A9A, 0x1E1E1E, 0x7E8FC3, 0xF2AB47, 0x000000, 0xA0A0A8, 0x000000, 0x404048),
            // ZArchiver's own dark colour set, sheets and dialogs included
            3 => Self::mk(true, 0x2B3041, 0xF1F0F3, 0x18181B, 0x1B1B1F, 0xFFFFFF, 0xBBBBBB, 0x2E2E32, 0x7E8FC3, 0xF2AB47, 0x1B1B1F, 0xC5C6CF, 0x131315, 0x535765),
            4 => Self::mk(true, 0x3B4252, 0xECEFF4, 0x2E3440, 0x3B4252, 0xECEFF4, 0xA3ABBA, 0x434C5E, 0x88C0D0, 0xEBCB8B, 0x2B303B, 0xD8DEE9, 0x242933, 0x4C566A),
            5 => Self::mk(true, 0x0F3B5F, 0xE8F4FF, 0x0B1E2D, 0x123049, 0xEAF4FC, 0x9FB8CC, 0x1B3A52, 0x4FC3F7, 0xF2AB47, 0x0D2537, 0xB5CDE0, 0x07141F, 0x245273),
            6 => Self::mk(true, 0x234030, 0xE9F5EC, 0x141C17, 0x1F3328, 0xEEF6F0, 0xA5BBAC, 0x26352C, 0x81C784, 0xF2AB47, 0x18231C, 0xBFD3C5, 0x0E140F, 0x35573F),
            7 => Self::mk(true, 0x3A2A55, 0xF3EEFA, 0x17131E, 0x2A2140, 0xF6F2FC, 0xB7AECB, 0x2C2438, 0xB39DDB, 0xF2AB47, 0x1D1726, 0xCFC6E0, 0x100D15, 0x52407A),
            8 => Self::mk(true, 0x4A2C24, 0xFFF1EA, 0x1C1513, 0x3A241E, 0xFFF4EE, 0xC9AFA5, 0x3A2A25, 0xFF8A65, 0xFFB74D, 0x231A17, 0xE0C9C0, 0x140E0C, 0x6B4035),
            9 => Self::mk(false, 0x2F6DB5, 0xFFFFFF, 0xF4F8FC, 0xFFFFFF, 0x1B2733, 0x5E6E80, 0xD5E1EC, 0x2F6DB5, 0xF2AB47, 0xE6EEF6, 0x4A5A6B, 0xDCE6F0, 0xBCD2EA),
            10 => Self::mk(false, 0xE8DCC4, 0x3E3226, 0xF6EFE1, 0xFBF6EC, 0x3B2F24, 0x7A6A58, 0xE0D3BA, 0x9C6B3C, 0xD9963A, 0xEFE5D0, 0x6A5A48, 0xE6DAC2, 0xD8C6A2),
            13 => Self::mk(false,0x000080,0xFFFFFF,0xC0C0C0,0xD4D0C8,0x000000,0x404040,0x808080,0x000080,0xE7B94F,0xD4D0C8,0x404040,0xC0C0C0,0xA0A0A0),
            12 => Self::mk(false, 0xFFFFFF, 0x212121, 0xFFFFFF, 0xFFFFFF, 0x212121, 0x757575, 0xDDDDDD, 0x2F6DB5, 0xF2AB47, 0xFFFFFF, 0x606068, 0xFFFFFF, 0xD8D8D8),
            11 => Self::mk(true, 0x0E0E10, 0xEEEEEE, 0x0E0E10, 0x0E0E10, 0xEEEEEE, 0x9A9A9A, 0x282828, 0x7E8FC3, 0xF2AB47, 0x0E0E10, 0xA0A0A8, 0x0E0E10, 0x404048),
            _ => Self::mk(true, 0x2B3041, 0xF1F0F3, 0x18181B, 0x2B3041, 0xFFFFFF, 0xBBBBBB, 0x2E2E32, 0x7E8FC3, 0xF2AB47, 0x1B1B1F, 0xC5C6CF, 0x131315, 0x535765),
        }
    }
}

/// Toolbar colours (0 = the theme's own).
pub const BAR_NAMES: [&str; 13] = ["Theme default", "Navy", "Black", "Graphite", "Blue", "Teal", "Green", "Purple", "Red", "Orange", "Brown", "AMOLED black", "White"];
pub const BAR_VALUES: [u32; 13] = [0, 0x2B3041, 0x0E0E10, 0x37383C, 0x1E5AA8, 0x0F6B6B, 0x2E6B2E, 0x5B3A8C, 0x9C2E2E, 0xB4581B, 0x5D4037, 0x000000, 0xFFFFFF];

fn themed(s: &Settings) -> Theme {
    let mut t = Theme::new(s.theme);
    if s.bar_color > 0 {
        let c = rgb(BAR_VALUES[s.bar_color as usize]);
        t.bar = c;
        let lum = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
        t.bar_fg = if lum > 150.0 { Color32::from_rgb(0x20, 0x20, 0x24) } else { Color32::from_rgb(0xF1, 0xF0, 0xF3) };
    }
    if s.folder_color != 9 { t.folder = rgb(COLOR_VALUES[if s.folder_color>9{s.folder_color as usize-1}else{s.folder_color as usize}]); }
    t
}

fn window_theme(mut theme: Theme, color: u8, storage: bool) -> Theme {
    if color == 0 {
        return theme;
    }
    let background = rgb(BAR_VALUES[color as usize]);
    let light = 299 * background.r() as u32 + 587 * background.g() as u32
        + 114 * background.b() as u32 > 150_000;
    theme.dark = !light;
    theme.bg = background;
    theme.side = background;
    theme.text = if light { rgb(0x202024) } else { rgb(0xF1F0F3) };
    theme.sub = if light { rgb(0x404048) } else { rgb(0xCAC8CF) };
    theme.sub2 = theme.sub;
    if storage {
        theme.bar_fg = theme.text;
    }
    theme
}

/// Colours offered for archive icons and the storage icons in the side panel.
pub const COLOR_NAMES: [&str; 12] = ["Blue", "Orange", "Green", "Red", "Purple", "Teal", "Yellow", "Pink", "Gray", "Black", "AMOLED black", "White"];
pub const COLOR_VALUES: [u32; 12] = [0x1E7BE0, 0xE79436, 0x36900A, 0xD8433B, 0x8E5CD8, 0x139C9C, 0xE0B020, 0xE0559A, 0x8A8F98, 0x0E0E10, 0x000000, 0xFFFFFF];

// ================================================================ settings

#[derive(Clone)]
struct Settings {
    app_backups: bool,
    backup_dir: String,
    touch_expand_places:bool,
    collapse_places: bool,
    bindings: Vec<u8>,
    toolbar_size: u8,
    places_width: u8,
    places_height: u8,
    pane_split: u8,
    sd_color: u8,
    provider_color: u8,
    art_icons: [String;5],
    toolbar_edge: u8,
    storage_edge: u8,
    show_time: bool,
    pdf_thumbs: bool,
    video_thumbs: bool,
    album_art: bool,
    apk_icons: bool,
    archive_thumbs: bool,
    square_thumbs: bool,
    semi_fab: bool,
    animations: bool,
    fast_scroll: bool,
    root_data: bool,
    fix_context: bool,
    direct_open: bool,
    force_levels: bool,
    combine_pipe: bool,
    folder_color: u8,
    icon_style: u8,
    item_size: u8,
    background: u8,
    language: u8,
    parallelism: u8,
    method_7z: u8,
    root_type: u8,
    background_path: String,
    shizuku_dex: String,

    file_colors: [u8; 6],
    file_icons: [String; 6],
    theme: u8,
    view: u8, // 0 detailed, 1 compact, 2 grid
    font: u8, // 0 small 1 normal 2 large
    hidden: bool,
    updir: bool,
    show_size: bool,
    show_date: bool,
    sort: u8, // 0 name 1 type 2 size 3 date
    desc: bool,
    overwrite: u8, // 0 replace 1 skip 2 keep both
    fab: bool,
    del_after: bool,
    confirm_cancel: bool,
    solid: bool,
    level_7z: usize,
    level_zip: usize,
    home: String,
    arc_dir: String,
    favorites: Vec<String>,
    side_panel: bool,
    two_panes: bool,
    undo_delete: bool,
    zip_encryption: u8,
    encrypt_names: bool,
    zip_cs: u8,
    thumbs: bool,
    root: bool,
    remember_pwd: bool,
    ext_open: u8,    // archive opened from another app: 0 view, 1 extract here, 2 extract to ./name/, 3 menu
    arc_open: u8,    // tapping an archive: 0 menu, 1 view, 2 extract here, 3 extract to ./name/
    file_open: u8,   // tapping a file: 0 menu, 1 other app, 2 built-in viewer
    overwrite_ask: bool,
    back_action: u8, // 0 parent folder, 1 parent folder + current dir in centre, 2 exit
    interactive_paste: bool,
    use_arc_dir: bool,
    bar_color: u8,
    storage_window_color: u8,
    explorer_window_color: u8,
    sbar: u8, // 0 = keep the app below the status bar, 1 = hide the gap
    arc_color: u8,
    place_color: u8, // status bar spacing: 0 auto, 1 off, 2/3/4 = 24/32/40 dp
}

const EDGE_NAMES: [&str; 4] = ["Top", "Bottom", "Left", "Right"];
fn edge_panel(edge: u8, id: &'static str) -> egui::Panel {
    match edge { 0 => egui::Panel::top(id), 2 => egui::Panel::left(id), 3 => egui::Panel::right(id), _ => egui::Panel::bottom(id) }
}
fn direction_edge(p: Pad) -> Option<u8> {
    match dpad_of(p) { Pad::Up => Some(0), Pad::Down => Some(1), Pad::Left => Some(2), Pad::Right => Some(3), _ => None }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            app_backups: false,
            backup_dir: format!("{STORAGE}/Backups/ArchBox"),
            touch_expand_places:true,
            collapse_places: false,
            bindings: (0..PAD_ACTIONS.len() as u8).collect(),
            toolbar_size:56,places_width:30,places_height:30,pane_split:50,sd_color:2,provider_color:2,art_icons:Default::default(),
            toolbar_edge: 0,
            storage_edge: 2,
            show_time: false,
            pdf_thumbs: false,
            video_thumbs: false,
            album_art: true,
            apk_icons: true,
            archive_thumbs: false,
            square_thumbs: false,
            semi_fab: false,
            animations: true,
            fast_scroll: true,
            root_data: false,
            fix_context: false,
            direct_open: true,
            force_levels: false,
            combine_pipe: true,
            folder_color: 9,
            icon_style: 0,
            item_size: 1,
            background: 0,
            language: 0,
            parallelism: 0,
            method_7z: 2,
            root_type: 0,
            background_path: String::new(),
            shizuku_dex: String::new(),

            file_colors: [9; 6],
            file_icons: Default::default(),
            theme: 3,
            view: 0,
            font: 1,
            hidden: false,
            updir: true,
            show_size: true,
            show_date: true,
            sort: 0,
            desc: false,
            overwrite: 2,
            fab: true,
            del_after: false,
            confirm_cancel: true,
            solid: true,
            level_7z: 3,
            level_zip: 3,
            home: STORAGE.into(),
            arc_dir: "/storage/emulated/0/archives".into(),
            favorites: vec![format!("{STORAGE}/Download")],
            side_panel: true,
            two_panes: false,
            undo_delete: true,
            zip_encryption: 0,
            encrypt_names: true,
            zip_cs: 0,
            thumbs: true,
            root: false,
            remember_pwd: true,
            ext_open: 0,
            arc_open: 0,
            file_open: 0,
            overwrite_ask: true,
            back_action: 0,
            interactive_paste: true,
            use_arc_dir: false,
            bar_color: 0,
            storage_window_color: 0,
            explorer_window_color: 0,
            sbar: 0,
            arc_color: 2,
            place_color: 2,
        }
    }
}

impl Settings {
    fn reset_layout(&mut self){let defaults=Self::default();self.toolbar_edge=defaults.toolbar_edge;self.storage_edge=defaults.storage_edge;self.toolbar_size=defaults.toolbar_size;self.places_width=defaults.places_width;self.places_height=defaults.places_height;self.pane_split=defaults.pane_split;self.side_panel=true;}
    fn path() -> PathBuf {
        data_dir().join("settings.txt")
    }
    fn load() -> Self {
        let t = std::fs::read_to_string(Self::path()).unwrap_or_default();
        Self::parse(&t)
    }
    fn parse(t: &str) -> Self {
        let mut s = Settings::default();
        let mut favs = vec![];
        for l in t.lines() {
            let Some((k, v)) = l.split_once('=') else { continue };
            let b = v == "1";
            let n = v.parse::<u8>().unwrap_or(0);
            match k {
                "app_backups" => s.app_backups=b,
                "backup_dir" => s.backup_dir=v.to_owned(),
                "touch_expand_places"=>s.touch_expand_places=b,
                "collapse_places" => s.collapse_places=b,
                "bindings" => { let v: Vec<u8>=v.split(',').filter_map(|x|x.parse().ok()).collect(); if v.len()==20 {s.bindings=v.into_iter().map(|x|if x==20 {24}else{x.min(24)}).chain(20..24).collect();}else if v.len()==PAD_ACTIONS.len() {s.bindings=v.into_iter().map(|x|x.min(PAD_ACTIONS.len() as u8)).collect();} },
                "toolbar_size"=>s.toolbar_size=n.clamp(40,96),
                "places_width"=>s.places_width=n.clamp(15,65),
                "places_height"=>s.places_height=n.clamp(15,65),
                "pane_split"=>s.pane_split=n.clamp(25,75),
                "provider_color" => s.provider_color = n.min(COLOR_NAMES.len() as u8 - 1),
                "sd_color"=>s.sd_color=n.min(COLOR_NAMES.len() as u8-1),
                "zip_art"=>s.art_icons[0]=v.into(),
                "rar_art"=>s.art_icons[1]=v.into(),
                "7z_art"=>s.art_icons[2]=v.into(),
                "storage_art"=>s.art_icons[3]=v.into(),
                "sd_art"=>s.art_icons[4]=v.into(),
                "toolbar_edge" => s.toolbar_edge = n.min(3),
                "storage_edge" => s.storage_edge = n.min(3),
                "theme" => s.theme = n.min(THEME_NAMES.len() as u8 - 1),
                "view" => s.view = n.min(2),
                "font" => s.font = n.min(2),
                "hidden" => s.hidden = b,
                "updir" => s.updir = b,
                "show_size" => s.show_size = b,
                "show_date" => s.show_date = b,
                "sort" => s.sort = n.min(3),
                "desc" => s.desc = b,
                "overwrite" => s.overwrite = n.min(2),
                "fab" => s.fab = b,
                "del_after" => s.del_after = b,
                "confirm_cancel" => s.confirm_cancel = b,
                "solid" => s.solid = b,
                "level_7z" => s.level_7z = (n as usize).min(5),
                "level_zip" => s.level_zip = (n as usize).min(5),
                "home" => s.home = v.to_string(),
                "arc_dir" => s.arc_dir = v.to_string(),
                "fav" => favs.push(v.to_string()),
                "side_panel" => s.side_panel = b,
                "two_panes" => s.two_panes = b,
                "undo_delete" => s.undo_delete = b,
                "pdf_color" => s.file_colors[0] = n.min(12),
                "audio_color" => s.file_colors[1] = n.min(12),
                "video_color" => s.file_colors[2] = n.min(12),
                "doc_color" => s.file_colors[3] = n.min(12),
                "pdf_icon" => s.file_icons[0] = v.to_string(),
                "audio_icon" => s.file_icons[1] = v.to_string(),
                "video_icon" => s.file_icons[2] = v.to_string(),
                "doc_icon" => s.file_icons[3] = v.to_string(),
                "txt_color" => s.file_colors[4] = n.min(12),
                "generic_color" => s.file_colors[5] = n.min(12),
                "txt_icon" => s.file_icons[4] = v.to_string(),
                "generic_icon" => s.file_icons[5] = v.to_string(),
                "show_time" => s.show_time = b,
                "pdf_thumbs" => s.pdf_thumbs = b,
                "video_thumbs" => s.video_thumbs = b,
                "album_art" => s.album_art = b,
                "apk_icons" => s.apk_icons = b,
                "archive_thumbs" => s.archive_thumbs = b,
                "square_thumbs" => s.square_thumbs = b,
                "semi_fab" => s.semi_fab = b,
                "animations" => s.animations = b,
                "fast_scroll" => s.fast_scroll = b,
                "root_data" => s.root_data = b,
                "fix_context" => s.fix_context = b,
                "direct_open" => s.direct_open = b,
                "force_levels" => s.force_levels = b,
                "combine_pipe" => s.combine_pipe = b,
                "folder_color" => s.folder_color = n.min(12),
                "icon_style" => s.icon_style = n.min(1),
                "item_size" => s.item_size = n.min(2),
                "background" => s.background = n.min(2),
                "language" => s.language = n.min(i18n::count() as u8),
                "parallelism" => s.parallelism = [0u8,1,2,4,6,8,16].into_iter().min_by_key(|v|v.abs_diff(n)).unwrap_or(0),
                "method_7z" => s.method_7z = if n==1 {0}else{1},
                "method_7z_v2" => s.method_7z = n.min(5),
                "root_type" => s.root_type = n.min(1),
                "background_path" => s.background_path = v.to_string(),
                "shizuku_dex" => s.shizuku_dex = v.to_string(),
                "sbar" => s.sbar = (n == 1) as u8,
                "arc_color2" => s.arc_color = n.min(COLOR_NAMES.len() as u8 - 1),
                "place_color" => s.place_color = n.min(COLOR_NAMES.len() as u8 - 1),
                "thumbs" => s.thumbs = b,
                "root" => s.root = b,
                "ext_open" => s.ext_open = n.min(3),
                "arc_open" => s.arc_open = n.min(3),
                "file_open" => s.file_open = n.min(2),
                "overwrite_ask" => s.overwrite_ask = b,
                "back_action" => s.back_action = n.min(2),
                "interactive_paste" => s.interactive_paste = b,
                "use_arc_dir" => s.use_arc_dir = b,
                "bar_color" => s.bar_color = n.min(BAR_NAMES.len() as u8 - 1),
                "storage_window_color" => s.storage_window_color = n.min(BAR_NAMES.len() as u8 - 1),
                "explorer_window_color" => s.explorer_window_color = n.min(BAR_NAMES.len() as u8 - 1),
                "remember_pwd" => s.remember_pwd = b,
                "zip_encryption" => s.zip_encryption = n.min(1),
                "encrypt_names" => s.encrypt_names = b,
                "zip_cs" => s.zip_cs = n.min(archive::CHARSETS.len() as u8 - 1),
                _ => {}
            }
        }
        if !t.lines().any(|l| l.starts_with("provider_color=")) { s.provider_color = s.place_color; }
        if !t.lines().any(|l|l.starts_with("sd_color=")){s.sd_color=s.place_color;}
        if s.file_icons[3].is_empty() && !s.file_icons[5].is_empty(){s.file_icons[3]=s.file_icons[5].clone();}
        s.file_icons[5]=s.file_icons[3].clone();
        s.file_colors[5]=s.file_colors[3];
        s.favorites = favs;
        s.apply_globals();
        s
    }
    fn apply_globals(&self) {
        i18n::set_language(self.language);
        rootfs::ENABLED.store(self.root, Ordering::Relaxed);
        rootfs::DATA_ENABLED.store(self.root_data, Ordering::Relaxed);
        rootfs::FIX_CONTEXT.store(self.fix_context, Ordering::Relaxed);
        rootfs::BACKEND.store(self.root_type, Ordering::Relaxed);
        *rootfs::SHIZUKU_DEX.lock().unwrap() = self.shizuku_dex.clone();
        archive::METHOD_7Z.store(self.method_7z, Ordering::Relaxed);
        archive::PARALLELISM.store(self.parallelism, Ordering::Relaxed);
        archive::FORCE_LEVELS.store(self.force_levels, Ordering::Relaxed);
        pwstore::ENABLED.store(self.remember_pwd, Ordering::Relaxed);
        archive::ZIP_CHARSET.store(self.zip_cs, Ordering::Relaxed);
        icons::ARCHIVE_RGB.store(COLOR_VALUES[self.arc_color as usize], Ordering::Relaxed);
        icons::PROVIDER_RGB.store(COLOR_VALUES[self.provider_color as usize], Ordering::Relaxed);
        icons::SD_RGB.store(COLOR_VALUES[self.sd_color as usize],Ordering::Relaxed);
        icons::PLACE_RGB.store(COLOR_VALUES[self.place_color as usize], Ordering::Relaxed);
    }
    fn encode(&self) -> String {
        let b = |x: bool| if x { "1" } else { "0" };
        let mut t = format!(
            "theme={}\nview={}\nfont={}\nhidden={}\nupdir={}\nshow_size={}\nshow_date={}\nsort={}\ndesc={}\noverwrite={}\nfab={}\ndel_after={}\nconfirm_cancel={}\nsolid={}\nlevel_7z={}\nlevel_zip={}\nhome={}\narc_dir={}\n",
            self.theme,
            self.view,
            self.font,
            b(self.hidden),
            b(self.updir),
            b(self.show_size),
            b(self.show_date),
            self.sort,
            b(self.desc),
            self.overwrite,
            b(self.fab),
            b(self.del_after),
            b(self.confirm_cancel),
            b(self.solid),
            self.level_7z,
            self.level_zip,
            self.home,
            self.arc_dir
        );
        t.push_str(&format!("provider_color={}\n", self.provider_color));
        t.push_str(&format!("toolbar_size={}\nplaces_width={}\nplaces_height={}\npane_split={}\nsd_color={}\n",self.toolbar_size,self.places_width,self.places_height,self.pane_split,self.sd_color));
        for (k,key) in ["zip_art","rar_art","7z_art","storage_art","sd_art"].iter().enumerate(){t.push_str(&format!("{key}={}\n",self.art_icons[k]));}
        t.push_str(&format!("toolbar_edge={}\nstorage_edge={}\nstorage_window_color={}\nexplorer_window_color={}\n", self.toolbar_edge, self.storage_edge, self.storage_window_color, self.explorer_window_color));
        t.push_str(&format!("touch_expand_places={}\n",b(self.touch_expand_places)));
        t.push_str(&format!("collapse_places={}\nbindings={}\n",b(self.collapse_places),self.bindings.iter().map(|v|v.to_string()).collect::<Vec<_>>().join(",")));
        t.push_str(&format!("app_backups={}\nbackup_dir={}\n",b(self.app_backups),self.backup_dir));
        for f in &self.favorites {
            t.push_str(&format!("fav={f}\n"));
        }
        t.push_str(&format!("zip_encryption={}\nencrypt_names={}\n",self.zip_encryption,b(self.encrypt_names)));
        t.push_str(&format!("show_time={}\n", b(self.show_time)));
        t.push_str(&format!("pdf_thumbs={}\n", b(self.pdf_thumbs)));
        t.push_str(&format!("video_thumbs={}\n", b(self.video_thumbs)));
        t.push_str(&format!("album_art={}\n", b(self.album_art)));
        t.push_str(&format!("apk_icons={}\n", b(self.apk_icons)));
        t.push_str(&format!("archive_thumbs={}\n", b(self.archive_thumbs)));
        t.push_str(&format!("square_thumbs={}\n", b(self.square_thumbs)));
        t.push_str(&format!("semi_fab={}\n", b(self.semi_fab)));
        t.push_str(&format!("animations={}\n", b(self.animations)));
        t.push_str(&format!("fast_scroll={}\n", b(self.fast_scroll)));
        t.push_str(&format!("root_data={}\n", b(self.root_data)));
        t.push_str(&format!("fix_context={}\n", b(self.fix_context)));
        t.push_str(&format!("direct_open={}\n", b(self.direct_open)));
        t.push_str(&format!("force_levels={}\n", b(self.force_levels)));
        t.push_str(&format!("combine_pipe={}\n", b(self.combine_pipe)));
        t.push_str(&format!("folder_color={}\n", self.folder_color));
        t.push_str(&format!("icon_style={}\n", self.icon_style));
        t.push_str(&format!("item_size={}\n", self.item_size));
        t.push_str(&format!("background={}\n", self.background));
        t.push_str(&format!("language={}\n", self.language));
        t.push_str(&format!("parallelism={}\n", self.parallelism));
        t.push_str(&format!("method_7z_v2={}\n", self.method_7z));
        t.push_str(&format!("root_type={}\n", self.root_type));
        t.push_str(&format!("background_path={}\n", self.background_path));
        t.push_str(&format!("shizuku_dex={}\n", self.shizuku_dex));
        for (k, key) in ["pdf", "audio", "video", "doc", "txt", "generic"].iter().enumerate() {
            t.push_str(&format!("{key}_color={}\n{key}_icon={}\n", self.file_colors[if k==5{3}else{k}], self.file_icons[if k==5{3}else{k}]));
        }
        t.push_str(&format!("side_panel={}\ntwo_panes={}\nundo_delete={}\nsbar={}\nzip_cs={}\narc_color2={}\nplace_color={}\nthumbs={}\nroot={}\nremember_pwd={}\next_open={}\narc_open={}\nfile_open={}\noverwrite_ask={}\nback_action={}\ninteractive_paste={}\nuse_arc_dir={}\nbar_color={}\n", b(self.side_panel), b(self.two_panes), b(self.undo_delete), self.sbar, self.zip_cs, self.arc_color, self.place_color, b(self.thumbs), b(self.root), b(self.remember_pwd), self.ext_open, self.arc_open, self.file_open, b(self.overwrite_ask), self.back_action, b(self.interactive_paste), b(self.use_arc_dir), self.bar_color));
        t
    }
    fn save(&self) {
        self.apply_globals();
        let t = self.encode();
        let p = Self::path();
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let _ = std::fs::write(p, t);
    }
    fn fs(&self) -> f32 {
        [0.88, 1.0, 1.15][self.font as usize]
    }
    fn overwrite_mode(&self) -> Overwrite {
        [Overwrite::Replace, Overwrite::Skip, Overwrite::Rename][self.overwrite as usize]
    }
}

const EXT_OPEN: [&str; 4] = ["View contents", "Extract here", "Extract to ./<archive name>/", "Show menu with available actions"];
const ARC_OPEN: [&str; 4] = ["Show menu with available actions", "View contents", "Extract here", "Extract to ./<archive name>/"];
const FILE_OPEN: [&str; 3] = ["Show menu with available actions", "Open with another app", "Built-in viewer when possible"];
const BACK_ACTION: [&str; 3] = ["Go to parent folder", "Go to parent folder and show current dir in center", "Exit"];

const OVERWRITE_LABELS: [&str; 3] = ["Replace existing files", "Skip existing files", "Keep both (rename new)"];

// ================================================================ model

#[derive(Clone, Debug)]
struct Item {
    name: String,
    is_dir: bool,
    size: u64,
    mtime: Option<i64>,
    kind: Option<Kind>,
    up: bool,
    icon: FileIcon,
    /// search results: folder shown under the name
    sub: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
enum Loc {
    Fs(PathBuf),
    Arc { file: PathBuf, kind: Kind, inner: String },
}

impl Loc {
    fn key(&self) -> String {
        match self {
            Loc::Fs(p) => p.to_string_lossy().to_string(),
            Loc::Arc { file, inner, .. } => format!("{}#{}", file.display(), inner),
        }
    }
}

struct ArcCache {
    file: PathBuf,
    kind: Kind,
    entries: Arc<Vec<Entry>>,
    pwd: String,
}

#[derive(Clone)]
enum Clip {
    Fs { paths: Vec<PathBuf>, cut: bool },
    Arc { file: PathBuf, kind: Kind, pwd: String, items: Vec<String>, strip: String },
    Drive(saf::DriveClipboard),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    BackupPage,
    RestoreSettings,
    ResetSettings,
    EditText,
    ViewImage,
    Undo,
    Redo,
    Open,
    ViewArc,
    ExtractDlg,
    ExtractHere,
    ExtractNamed,
    Test,
    CompressDlg,
    Copy,
    Cut,
    Paste,
    Delete,
    Rename,
    Info,
    Share,
    AddFav,
    RemoveFav,
    NewFolder,
    NewFile,
    NewArchive,
    Refresh,
    SelectAll,
    SelectInvert,
    SelectNone,
    MultiSelect,
    ViewMode(u8),
    Sort(u8),
    SortDesc,
    ToggleHidden,
    Settings,
    About,
    Exit,
    Nav(usize),
    CopyOther,
    MoveOther,
    ExtractOther,
    Header(u8),
    SortAsc,
    SortDescending,
    FavItem,
    UnfavItem,
    Search,
    Install,
    Uninstall,
    CompressZip,
    Compress7z,
}

fn act_label(a: Act, s: &Settings) -> String {
    let label:String=match a {
        Act::Open => "Open".into(),
        Act::Undo => "Undo".into(),
        Act::BackupPage => "Back up".into(),
        Act::RestoreSettings => "Restore settings".into(),
        Act::ResetSettings => "Reset settings".into(),
        Act::EditText => "Text editor".into(),
        Act::ViewImage => "Image viewer".into(),
        Act::Redo => "Redo".into(),
        Act::ViewArc => "View".into(),
        Act::ExtractDlg => "Extract…".into(),
        Act::ExtractHere => "Extract here".into(),
        Act::ExtractNamed => "Extract to ./<name>/".into(),
        Act::Test => "Test".into(),
        Act::CompressDlg => "Compress…".into(),
        Act::Copy => "Copy".into(),
        Act::Refresh => "Refresh".into(),
        Act::Cut => "Cut".into(),
        Act::Paste => "Paste".into(),
        Act::Delete => "Delete".into(),
        Act::Rename => "Rename".into(),
        Act::Info => "Properties".into(),
        Act::Share => "Share".into(),
        Act::AddFav => "Add to Favorites".into(),
        Act::RemoveFav => "Remove from Favorites".into(),
        Act::NewFolder => "New folder".into(),
        Act::NewFile => "New file".into(),
        Act::NewArchive => "New archive".into(),
        Act::SelectAll => "Select all".into(),
        Act::SelectInvert => "Invert selection".into(),
        Act::SelectNone => "Clear selection".into(),
        Act::MultiSelect => "Multi-select".into(),
        Act::ViewMode(0) => "Detailed".into(),
        Act::ViewMode(1) => "Compact".into(),
        Act::ViewMode(_) => "Grid".into(),
        Act::Sort(k) => ["Name", "Type", "Size", "Date"][k as usize % 4].into(),
        Act::SortDesc => "Descending order".into(),
        Act::ToggleHidden => "Hidden".into(),
        Act::Settings => "Settings".into(),
        Act::About => "About".into(),
        Act::Exit => "Exit".into(),
        Act::CopyOther => "Copy to other panel".into(),
        Act::MoveOther => "Move to other panel".into(),
        Act::ExtractOther => "Extract to other panel".into(),
        Act::Header(0) => "VIEW".into(),
        Act::Header(_) => "SORT".into(),
        Act::SortAsc => "Ascending".into(),
        Act::SortDescending => "Descending".into(),
        Act::FavItem => "Add to Favorites".into(),
        Act::UnfavItem => "Remove from Favorites".into(),
        Act::Search => "Search".into(),
        Act::Install => "Install".into(),
        Act::Uninstall => "Uninstall".into(),
        Act::CompressZip => "Compress to .zip".into(),
        Act::Compress7z => "Compress to .7z".into(),
        Act::Nav(i) => {
            let _ = s;
            format!("{i}")
        }
    };
    i18n::title(&label).into_owned()
}

fn act_icon(a: Act) -> Option<Glyph> {
    Some(match a {
        Act::Open => icons::open,
        Act::ViewArc => icons::view_archive,
        Act::ExtractDlg | Act::ExtractHere | Act::ExtractNamed => icons::extract,
        Act::Test => icons::test,
        Act::CompressDlg | Act::NewArchive => icons::compress,
        Act::Copy => icons::copy,
        Act::Refresh => icons::search,
        Act::Cut => icons::cut,
        Act::Paste => icons::paste,
        Act::Delete => icons::delete,
        Act::Rename => icons::rename,
        Act::Info => icons::info,
        Act::Share => icons::share,
        Act::AddFav | Act::RemoveFav => icons::star,
        Act::NewFolder => icons::new_folder,
        Act::NewFile => icons::new_file,
        Act::SelectAll | Act::SelectInvert | Act::SelectNone | Act::MultiSelect => icons::multi,
        Act::Settings => icons::settings,
        Act::About => icons::info,
        Act::Exit => icons::exit,
        Act::CopyOther => icons::copy,
        Act::MoveOther => icons::cut,
        Act::ExtractOther => icons::extract,
        Act::FavItem | Act::UnfavItem => icons::star,
        Act::Search => icons::search,
        Act::Install => icons::install,
        Act::Uninstall => icons::delete,
        Act::CompressZip | Act::Compress7z => icons::compress,
        _ => return None,
    })
}

// ---------------------------------------------------------------- dialogs

#[derive(Clone)]
struct CompressDlg {
    sources: Vec<PathBuf>,
    name: String,
    dir: String,
    fmt: usize,
    level: usize,
    pwd: String,
    show_pwd: bool,
    del: bool,
    separate: bool,
    solid: bool,
    split: usize,
    zip_legacy: bool,
    encrypt_names: bool,
}

/// Volume sizes offered in the Compress dialog (bytes; 0 = one file).
const SPLIT_SIZES: [(&str, u64); 9] = [
    ("No split", 0),
    ("10 MB", 10_000_000),
    ("100 MB", 100_000_000),
    ("650 MB (CD)", 650 << 20),
    ("700 MB (CD)", 700 << 20),
    ("1 GB", 1 << 30),
    ("2 GB", 2 << 30),
    ("4 GB (FAT32)", 4_294_967_295),
    ("4.7 GB (DVD)", 4_700_000_000),
];

#[derive(Clone)]
struct ExtractDlg {
    file: PathBuf,
    kind: Kind,
    dest: String,
    pwd: String,
    show_pwd: bool,
    only: Option<Vec<String>>,
    strip: String,
    overwrite: u8,
    /// the overwrite policy was chosen by the user (no conflict question)
    asked: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum InputFor {
    NewFolder,
    NewFile,
    Rename,
    Home,
    AppFilter,
    ArcDir,
}

#[derive(Clone)]
enum PwdThen {
    List { file: PathBuf, kind: Kind },
}

#[derive(Clone)]
struct InfoDlg {
    name: String,
    rows: Vec<(String, String)>,
    extra: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Clone)]
enum PickFor {
    RestoreSettings,
    BackupDirectory,
    ArchiveDirectory,
    FileIcon(usize),
    Background,
    ShizukuDex,
    Extract(Box<ExtractDlg>),
    Compress(Box<CompressDlg>),
}

#[derive(Clone)]
struct FolderPick {
    cur: PathBuf,
    then: PickFor,
}

#[derive(Clone, Copy, PartialEq)]
enum ChoiceFor {
    Theme,
    View,
    Font,
    Sort,
    Overwrite,
    Level7z,
    LevelZip,
    ZipCharset,
    ArcColor,
    PlaceColor,
    ExtOpen,
    ArcOpen,
    FileOpen,
    BackAction,
    BarColor,
    ExtractConflict,
}

#[derive(Clone)]
enum Dialog {
    None,
    Sheet { title: String, targets: Vec<String>, acts: Vec<Act> },
    Menu { anchor: Pos2, acts: Vec<(Act, bool)>, nav: Vec<(String, String, icons::FolderKind)> },
    Compress(Box<CompressDlg>),
    Extract(Box<ExtractDlg>),
    Password { text: String, then: PwdThen, wrong: bool },
    Input { title: String, text: String, purpose: InputFor, target: String },
    ConfirmDelete { targets: Vec<String> },
    Info(Box<InfoDlg>),
    About,
    Message { title: String, text: String },
    Pick(Box<FolderPick>),
    Choice { title: String, options: Vec<String>, sel: usize, purpose: ChoiceFor },
    ViewBox,
    ConfirmCancel,
}

struct Running {
    title: String,
    caption: String,
    prog: Arc<Progress>,
    hidden: bool,
    keep_on: bool,
}

enum Msg {
    DriveSizes(Vec<(String,(u64,u64))>),
    GeneralInfo(usize,bool),
    InstalledApps(Result<Vec<backups::App>,String>),
    SafListed { request: u64, result: Result<Vec<platform::SafEntry>,String> },
    SafChanged,
    SafLocalChanged,
    #[cfg(all(target_os = "android", feature = "drive"))]
    DriveChanges(u64, Result<Vec<String>, String>),
    #[cfg(all(target_os = "android", feature = "drive"))]
    DriveListed(u64, String, u64, Result<Vec<platform::SafEntry>, String>),
    #[cfg(all(target_os = "android", feature = "drive"))]
    DriveUploaded(u64),
    DriveArchive(PathBuf, Kind),
    ArchivePreview { path: PathBuf, bytes: Result<Vec<u8>, String> },
    Listed { file: PathBuf, kind: Kind, pwd: String, res: Result<Vec<Entry>, ArcError>, enter: String, right: bool },
    Done { ok: Result<String, String>, refresh: bool, open: Option<PathBuf> },
    Apk { path: String, info: Option<platform::ApkInfo> },
    Image { gen: u64, img: Result<egui::ColorImage, String> },
    Thumb { path: String, img: Option<egui::ColorImage> },
    AskOverwrite(Box<ExtractDlg>),
}

#[derive(PartialEq, Clone, Copy)]
enum Screen {
    Saf,
    Browser,
    Settings,
    Viewer,
}

pub struct ArcBox {
    drive_sizes: std::collections::HashMap<String,(u64,u64)>,
    drive_sizes_pending: bool,
    drive_sizes_at: Option<Instant>,
    general_info: Option<(usize,bool)>,
    general_pending: bool,
    provider_roots: Vec<(String, String)>,
    #[cfg(all(target_os = "android", feature = "drive"))]
    drive_connected: bool,
    #[cfg(all(target_os = "android", feature = "drive"))]
    drive_connecting: bool,
    drive_cache: saf::DriveCache,
    #[cfg(all(target_os = "android", feature = "drive"))]
    drive_upload: Option<saf::Upload>,
    #[cfg(all(target_os = "android", feature = "drive"))]
    drive_mutation: Option<saf::DriveMutation>,
    backups: backups::State,
    saf: Option<saf::State>,
    s: Settings,
    screen: Screen,
    loc: Loc,
    items: Vec<Item>,
    list_error: Option<String>,
    arc: Option<ArcCache>,
    loading: Option<String>,
    multi: bool,
    sel: HashSet<String>,
    clip: Option<Clip>,
    dialog: Dialog,
    running: Option<Running>,
    toast: Option<(String, Instant)>,
    back_armed: Option<Instant>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: egui::Context,
    perm_ok: bool,
    perm_checked: Instant,
    tz: i64,
    version: String,
    menu_open_time: f64,
    new_archive_mode: bool,
    // two-pane + controller state
    other: Option<Pane>,
    active_right: bool,
    cursor: usize,
    list_offset: f32,
    list_view_h: f32,
    scroll_pending: bool,
    places_pinned:bool,
    places_opening:bool,
    focus_side: bool,
    side_cursor: usize,
    layout_side: bool,
    layout_two: bool,
    last_cols: usize,
    pads: Vec<Pad>,
    held: Option<(Pad, Instant, Instant)>,
    search: Option<Search>,
    a_down: Option<Instant>,
    a_fired: bool,
    apk_cache: std::collections::HashMap<String, ApkMeta>,
    apk_req: HashSet<String>,
    apk_tx: Sender<String>,
    focus_bar: bool,
    bar_idx: usize,
    bar_count: usize,
    bar_act: bool,
    insets: (f32, f32, f32, f32),
    insets_at: Option<Instant>,
    bar_rect: Rect,
    undo_stack: Vec<undo::Rec>,
    redo_stack: Vec<undo::Rec>,
    undo_busy: bool,
    stick_acc: f32,
    settings_page: u8,
    top_inset: f32,
    y_held: bool,
    keys_seen: std::collections::HashMap<Key, Instant>,
    pop_anim: (String, f64),
    logo_tex: Option<egui::TextureHandle>,
    icon_tex: Vec<egui::TextureHandle>,
    viewer: Option<Viewer>,
    editor_focus: bool,
    editor_moves: Vec<Pad>,
    style_key: Option<(u8,u8,bool,bool)>,
    text_scroll: f32,
    thumbs: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    thumb_req: HashSet<String>,
    last_scene: (Screen, u8),
    background_tex: Option<egui::TextureHandle>,
    thumb_tx: Sender<String>,
    /// after "Opening" a file from an archive: 1 = text editor, 2 = image viewer
    view_after: u8,
    pending_extract: Option<Box<ExtractDlg>>,
    focus_chips: bool,
    chip_idx: usize,
    vb_pos: (usize, usize),
    center_pending: bool,
}

struct ApkMeta {
    tex: Option<egui::TextureHandle>,
    version: String,
    pkg: String,
}

/// State of the inactive file pane (swapped with the active one on focus change).
struct Pane {
    loc: Loc,
    items: Vec<Item>,
    list_error: Option<String>,
    arc: Option<ArcCache>,
    loading: Option<String>,
    multi: bool,
    sel: HashSet<String>,
    new_archive_mode: bool,
    cursor: usize,
    list_offset: f32,
    list_view_h: f32,
    search: Option<Search>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pad {
    Back,
    Up,
    Down,
    Left,
    Right,
    A,
    X,
    Y,
    L1,
    R1,
    L2,
    R2,
    Start,
    Select,
    AHold,
    L3,
    R3,
    // thumbsticks (either stick)
    SUp,
    SDown,
    SLeft,
    SRight,
    LUp,LDown,LLeft,LRight,
}

fn pad_for(k: Key) -> Option<Pad> {
    Some(match k {
        Key::Escape => Pad::Back,
        Key::ArrowUp => Pad::Up,
        Key::ArrowDown => Pad::Down,
        Key::ArrowLeft => Pad::Left,
        Key::ArrowRight => Pad::Right,
        Key::Enter | Key::Space => Pad::A,
        Key::F2 => Pad::X,
        Key::F3 => Pad::Y,
        Key::PageUp => Pad::L1,
        Key::PageDown => Pad::R1,
        Key::Home => Pad::L2,
        Key::End => Pad::R2,
        Key::F10 => Pad::Start,
        Key::F1 => Pad::Select,
        Key::F4 => Pad::L3,
        Key::F5 => Pad::R3,
        Key::F13=>Pad::LUp,Key::F14=>Pad::LDown,Key::F15=>Pad::LLeft,Key::F16=>Pad::LRight,
        Key::F6 => Pad::SUp,
        Key::F7 => Pad::SDown,
        Key::F8 => Pad::SLeft,
        Key::F9 => Pad::SRight,
        _ => return None,
    })
}

const PAD_ACTIONS: [Pad;24]=[Pad::Up,Pad::Down,Pad::Left,Pad::Right,Pad::A,Pad::Back,Pad::X,Pad::Y,Pad::L1,Pad::R1,Pad::L2,Pad::R2,Pad::Start,Pad::Select,Pad::L3,Pad::R3,Pad::SUp,Pad::SDown,Pad::SLeft,Pad::SRight,Pad::LUp,Pad::LDown,Pad::LLeft,Pad::LRight];
const PAD_NAMES: [&str;25]=["Up","Down","Left","Right","Open / activate","Back","Item menu / paste","Select item","Page up","Page down","First item","Last item","Settings / About / Exit","New file / folder / archive","Undo","Redo","Right stick up","Right stick down","Right stick left","Right stick right","Left stick up","Left stick down","Left stick left","Left stick right","Disabled"];
const CONTROL_NAMES: [&str;24]=["D-pad up","D-pad down","D-pad left","D-pad right","A","B","X","Y","L1","R1","L2","R2","Start","Select","L3","R3","Right stick up","Right stick down","Right stick left","Right stick right","Left stick up","Left stick down","Left stick left","Left stick right"];

/// Holding A this long opens the full item menu (same as X).
const A_HOLD_MS: u64 = 1000;

// ---------------------------------------------------------------- controller focus (dialogs, menus, settings)

#[derive(Default)]
struct Nav {
    suspend: bool,
    active: bool,
    idx: usize,
    count: usize,
    prev: usize,
    activate: bool,
    lr: i32,
    moved: bool,
    scope: String,
}

thread_local! {
    static NAV: std::cell::RefCell<Nav> = std::cell::RefCell::new(Nav::default());
}

#[derive(Default, Clone, Copy)]
struct Hit {
    focused: bool,
    activate: bool,
    lr: i32,
}

/// Register a focusable widget for controller navigation. Draws the focus ring.
fn nav_item(ui: &Ui, rect: Rect) -> Hit {
    NAV.with(|n| {
        let mut n = n.borrow_mut();
        if n.suspend {
            return Hit::default();
        }
        let me = n.count;
        n.count += 1;
        if !(n.active && me == n.idx) {
            return Hit::default();
        }
        focus_fill(ui.painter(), rect);
        if n.moved {
            ui.scroll_to_rect(rect, None);
        }
        let h = Hit { focused: true, activate: n.activate, lr: n.lr };
        n.activate = false;
        n.lr = 0;
        h
    })
}

/// While a dialog is open over a page, the page's rows must not take controller focus.
fn nav_suspend(on: bool) {
    NAV.with(|n| n.borrow_mut().suspend = on);
}

fn nav_active() -> bool {
    NAV.with(|n| n.borrow().active)
}

fn nav_set_active(on: bool) {
    NAV.with(|n| n.borrow_mut().active = on);
}

fn nav_begin(scope: &str) {
    NAV.with(|n| {
        let mut n = n.borrow_mut();
        if n.scope != scope {
            n.scope = scope.to_string();
            n.idx = 0;
            n.prev = 0;
        }
        n.count = 0;
    });
}

fn nav_end() {
    NAV.with(|n| {
        let mut n = n.borrow_mut();
        n.prev = n.count;
        if n.prev > 0 && n.idx >= n.prev {
            n.idx = n.prev - 1;
        }
        n.activate = false;
        n.lr = 0;
        n.moved = false;
    });
}

/// Geometry of a pop-up that slides up from behind the bottom bar.
#[derive(Clone, Copy)]
struct Pop {
    pos: Pos2,
    h: f32,
    clip: Rect,
    anim: f32,
    /// changes every time a pop-up opens (fresh scroll position)
    key: u64,
}

/// Inside a bar pop-up: clip to the area above the bar and paint the background.
fn pop_begin(ui: &mut Ui, pop: &Pop, w: f32, fill: Color32, rounded_top: bool) {
    ui.set_clip_rect(pop.clip);
    let r = Rect::from_min_size(ui.max_rect().min, vec2(w, pop.h));
    let cr = if rounded_top { CornerRadius { nw: 10, ne: 10, sw: 0, se: 0 } } else { CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 } };
    ui.painter().rect_filled(r, cr, fill);
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    ui.set_width(w);
    ui.set_height(pop.h);
}

/// Thumbstick directions act like the D-pad outside the file list.
fn dpad_of(p: Pad) -> Pad {
    match p {
        Pad::LUp=>Pad::Up,Pad::LDown=>Pad::Down,Pad::LLeft=>Pad::Left,Pad::LRight=>Pad::Right,
        Pad::SUp => Pad::Up,
        Pad::SDown => Pad::Down,
        Pad::SLeft => Pad::Left,
        Pad::SRight => Pad::Right,
        o => o,
    }
}

/// How far a thumbstick is pushed, 0..1.
fn stick_mag() -> f32 {
    #[cfg(target_os = "android")]
    {
        winit::ARCBOX_STICK.load(Ordering::Relaxed) as f32 / 1000.0
    }
    #[cfg(not(target_os = "android"))]
    {
        1.0
    }
}

fn nav_pad(p: Pad) {
    let p = dpad_of(p);
    NAV.with(|n| {
        let mut n = n.borrow_mut();
        n.active = true;
        let cnt = n.prev.max(1);
        match p {
            Pad::Up => {
                n.idx = (n.idx + cnt - 1) % cnt;
                n.moved = true;
            }
            Pad::Down => {
                n.idx = (n.idx + 1) % cnt;
                n.moved = true;
            }
            Pad::L1 => {
                n.idx = n.idx.saturating_sub(5);
                n.moved = true;
            }
            Pad::R1 => {
                n.idx = (n.idx + 5).min(cnt - 1);
                n.moved = true;
            }
            Pad::Left => n.lr = -1,
            Pad::Right => n.lr = 1,
            Pad::A => n.activate = true,
            _ => {}
        }
    });
}

// ---------------------------------------------------------------- search

const CHIP_LABELS: [&str; 8] = ["", "APK", "Archive", "Audio", "Document", "PDF", "Image", "Video"];
const CHIP_COLORS: [u32; 8] = [0xE5533D, 0xE08A2E, 0xE0A030, 0xB24BD8, 0x3B7BE8, 0xD8453A, 0x47A855, 0x6A4BE8];

struct Search {
    text: String,
    chips: u8,
    root: PathBuf,
    started: Option<(String, u8)>,
    last_edit: Instant,
    gen: Arc<std::sync::atomic::AtomicU64>,
    results: Arc<std::sync::Mutex<(u64, Vec<Item>, bool)>>,
    shown: (u64, usize),
    focus: bool,
}

fn chip_of(name: &str, is_dir: bool) -> usize {
    if is_dir {
        return 0;
    }
    let e = ext_of(name);
    match e.as_str() {
        "apk" | "apks" | "xapk" | "apkm" => 1,
        "pdf" => 5,
        _ if archive::detect_name(name).is_some() => 2,
        "mp3" | "flac" | "ogg" | "wav" | "m4a" | "aac" | "opus" | "wma" | "mid" | "amr" => 3,
        "doc" | "docx" | "odt" | "rtf" | "txt" | "md" | "xls" | "xlsx" | "ods" | "csv" | "ppt" | "pptx" | "odp" | "epub" | "fb2" | "mobi" | "html" | "htm" | "xml" | "json" | "log" => 4,
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "heic" | "heif" | "svg" | "tif" | "tiff" => 6,
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "3gp" | "m4v" | "wmv" | "flv" | "ts" => 7,
        _ => 99,
    }
}

/// Recursive name/type search under `root`, streaming results into `out` while `gen` is current.
fn run_search(root: PathBuf, query: String, chips: u8, hidden: bool, my: u64, gen: Arc<std::sync::atomic::AtomicU64>, out: Arc<std::sync::Mutex<(u64, Vec<Item>, bool)>>, ctx: egui::Context) {
    let q = query.to_lowercase();
    let mut stack = vec![root.clone()];
    let mut batch: Vec<Item> = vec![];
    let mut total = 0usize;
    let flush = |batch: &mut Vec<Item>| {
        if let Ok(mut o) = out.lock() {
            if o.0 == my {
                o.1.append(batch);
            }
        }
        ctx.request_repaint();
    };
    while let Some(dir) = stack.pop() {
        if gen.load(Ordering::Relaxed) != my {
            return;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut subdirs = vec![];
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !hidden && name.starts_with('.') {
                continue;
            }
            let path = e.path();
            let md = std::fs::metadata(&path).ok();
            let is_dir = md.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            if is_dir {
                let ps = path.to_string_lossy();
                if !(ps.ends_with("/Android/data") || ps.ends_with("/Android/obb")) {
                    subdirs.push(path.clone());
                }
            }
            let name_ok = q.is_empty() || name.to_lowercase().contains(&q);
            let chip_ok = chips == 0 || { let c = chip_of(&name, is_dir); c < 8 && chips & (1 << c) != 0 };
            if name_ok && chip_ok {
                let rel = path.strip_prefix(&root).map(|r| r.to_string_lossy().to_string()).unwrap_or(name.clone());
                let parent = path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
                let kind = if is_dir { None } else { archive::detect_name(&name) };
                batch.push(Item {
                    icon: icons::classify(&name, is_dir, kind.is_some()),
                    size: md.as_ref().map(|m| m.len()).unwrap_or(0),
                    mtime: md.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64),
                    name: rel,
                    is_dir,
                    kind,
                    up: false,
                    sub: Some(parent),
                });
                total += 1;
                if batch.len() >= 64 {
                    flush(&mut batch);
                }
                if total >= 5000 {
                    break;
                }
            }
        }
        if total >= 5000 {
            break;
        }
        subdirs.sort();
        stack.extend(subdirs.into_iter().rev());
    }
    flush(&mut batch);
    if let Ok(mut o) = out.lock() {
        if o.0 == my {
            o.2 = true;
        }
    }
    ctx.request_repaint();
}

struct ListDraw<'a> {
    items: &'a [Item],
    sel: &'a HashSet<String>,
    selection_keys: Option<&'a [String]>,
    multi: bool,
    key: String,
    loading: &'a Option<String>,
    list_error: &'a Option<String>,
    s: &'a Settings,
    tz: i64,
    cursor: Option<usize>,
    header: Option<(String, bool)>,
    ensure: Option<usize>,
    center: bool,
    prev_offset: f32,
    prev_view_h: f32,
    dir: Option<PathBuf>,
    archive: Option<&'a ArcCache>,
    archive_inner: String,
    apk: &'a std::collections::HashMap<String, ApkMeta>,
    thumbs: &'a std::collections::HashMap<String, Option<egui::TextureHandle>>,
}

#[derive(Default)]
struct ListOut {
    drag: Option<usize>,
    tapped: Option<usize>,
    long: Option<usize>,
    header_clicked: bool,
    offset: f32,
    view_h: f32,
    cols: usize,
    page: usize,
    need_apk: Vec<String>,
    need_thumb: Vec<String>,
}

fn local_offset() -> i64 {
    #[cfg(unix)]
    {
        #[repr(C)]
        struct Tm {
            sec: i32,
            min: i32,
            hour: i32,
            mday: i32,
            mon: i32,
            year: i32,
            wday: i32,
            yday: i32,
            isdst: i32,
            gmtoff: i64,
            zone: *const i8,
        }
        unsafe extern "C" {
            fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
            fn time(t: *mut i64) -> i64;
        }
        unsafe {
            let now = time(std::ptr::null_mut());
            let mut tm: Tm = std::mem::zeroed();
            if !localtime_r(&now, &mut tm).is_null() {
                return tm.gmtoff;
            }
        }
    }
    0
}

impl ArcBox {
    pub fn new(ctx: &egui::Context) -> Self {
        setup_fonts(ctx);
        let (tx, rx) = channel();
        let s = Settings::load();
        let home = if Path::new(&s.home).is_dir() { PathBuf::from(&s.home) } else { PathBuf::from(STORAGE) };
        let mut me = ArcBox {
            drive_sizes:std::collections::HashMap::new(),drive_sizes_pending:false,drive_sizes_at:None,
            s,
            general_info: None,
            general_pending: false,
            provider_roots: platform::saf_roots(),
            #[cfg(all(target_os = "android", feature = "drive"))]
            drive_connected: platform::drive_connected(),
            #[cfg(all(target_os = "android", feature = "drive"))]
            drive_connecting: false,
            drive_cache: saf::DriveCache::default(),
            #[cfg(all(target_os = "android", feature = "drive"))]
            drive_upload: None,
            #[cfg(all(target_os = "android", feature = "drive"))]
            drive_mutation: None,
            backups: backups::State::default(),
            saf: None,
            screen: Screen::Browser,
            loc: Loc::Fs(home),
            items: vec![],
            list_error: None,
            arc: None,
            loading: None,
            multi: false,
            sel: HashSet::new(),
            clip: None,
            dialog: Dialog::None,
            running: None,
            toast: None,
            back_armed: None,
            tx,
            rx,
            ctx: ctx.clone(),
            perm_ok: platform::has_storage_access(),
            perm_checked: Instant::now(),
            tz: local_offset(),
            version: platform::version_name(),
            menu_open_time: 0.0,
            new_archive_mode: false,
            other: None,
            active_right: false,
            cursor: 0,
            list_offset: 0.0,
            list_view_h: 600.0,
            scroll_pending: false,
            places_pinned:false,places_opening:false,
            focus_side: false,
            side_cursor: 0,
            layout_side: false,
            layout_two: false,
            last_cols: 1,
            pads: vec![],
            held: None,
            search: None,
            a_down: None,
            a_fired: false,
            apk_cache: std::collections::HashMap::new(),
            apk_req: HashSet::new(),
            apk_tx: channel().0,
            focus_bar: false,
            bar_idx: 0,
            bar_count: 0,
            bar_act: false,
            insets: (0.0, 0.0, 0.0, 0.0),
            insets_at: None,
            bar_rect: Rect::NOTHING,
            undo_stack: vec![],
            redo_stack: vec![],
            undo_busy: false,
            stick_acc: 0.0,
            settings_page: 0,
            top_inset: 0.0,
            y_held: false,
            keys_seen: std::collections::HashMap::new(),
            pop_anim: (String::new(), 0.0),
            logo_tex: None,
            icon_tex: vec![],
            viewer: None,
            editor_focus: false,
            editor_moves: vec![],
            style_key: None,
            text_scroll: 0.0,
            thumbs: std::collections::HashMap::new(),
            thumb_req: HashSet::new(),
            last_scene: (Screen::Browser, 0),
            background_tex: None,
            thumb_tx: channel().0,
            view_after: 0,
            pending_extract: None,
            focus_chips: false,
            chip_idx: 0,
            vb_pos: (0, 0),
            center_pending: false,
        };
        zstd::set_cache_dir(data_dir().join("codec-cache"));
        me.load_file_icons();
        std::thread::spawn(pwstore::migrate_legacy);
        me.start_thumb_worker();
        platform::init_drag_drop(&me.ctx);
        if !me.perm_ok {if let Some((uri,_))=me.provider_roots.first().cloned(){me.saf_enter(uri);}}
        // storage icons (internal storage, SD card): a tintable colour layer and a white layer each
        {
            let t = [
                png_texture(ctx, "int_tint", include_bytes!("../assets/int_tint.png")),
                png_texture(ctx, "int_white", include_bytes!("../assets/int_white.png")),
                png_texture(ctx, "sd_tint", include_bytes!("../assets/sd_tint.png")),
                png_texture(ctx, "sd_white", include_bytes!("../assets/sd_white.png")),
            ];
            let _ = icons::PLACE_TEX.set([t[0].id(), t[1].id(), t[2].id(), t[3].id()]);
            me.icon_tex = t.to_vec();
            let a = [
                png_texture(ctx, "zip_tint", include_bytes!("../assets/zip_tint.png")),
                png_texture(ctx, "zip_white", include_bytes!("../assets/zip_white.png")),
                png_texture(ctx, "rar_tint", include_bytes!("../assets/rar_tint.png")),
                png_texture(ctx, "rar_white", include_bytes!("../assets/rar_white.png")),
                png_texture(ctx, "7z_tint", include_bytes!("../assets/7z_tint.png")),
                png_texture(ctx, "7z_white", include_bytes!("../assets/7z_white.png")),
            ];
            let _ = icons::ARC_TEX.set([a[0].id(), a[1].id(), a[2].id(), a[3].id(), a[4].id(), a[5].id()]);
            me.icon_tex.extend(a);
        }
        // files kept for undo are only valid for one run of the app
        std::thread::spawn(undo::purge_all);
        // background APK icon/version reader
        {
            let (atx, arx) = channel::<String>();
            me.apk_tx = atx;
            let tx = me.tx.clone();
            let ctx = me.ctx.clone();
            let px = (40.0 * ctx.pixels_per_point()).ceil().clamp(48.0, 160.0) as i32;
            std::thread::spawn(move || {
                while let Ok(path) = arx.recv() {
                    let resources=if bundle::is_bundle(&path){bundle::icon_apks(Path::new(&path),&data_dir().join("apk-icons")).ok()}else{Some((PathBuf::from(&path),vec![]))};
                    let mut info=resources.as_ref().and_then(|(base,splits)|platform::apk_info_with_splits(&base.to_string_lossy(),px,splits));
                    // some APKs (e.g. ones without a density-specific icon config) come back blank
                    // from PackageManager; then read the launcher PNG from the APK itself
                    if let Some(i) = &mut info {
                        if i.rgba.is_empty() || i.rgba.chunks(4).all(|c| c[3] == 0) {
                            if let Some(rgba) = resources.as_ref().and_then(|(base,_)|apk_icon_from_zip(base,px as u32)) {
                                i.rgba = rgba;
                                i.px = px as usize;
                            }
                        }
                    }
                    if tx.send(Msg::Apk { path, info }).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        if !Path::new(STORAGE).exists() {
            // desktop preview / unusual devices
            if let Loc::Fs(p) = &me.loc {
                if !p.exists() {
                    me.loc = Loc::Fs(std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")));
                }
            }
        }
        if let Some(f) = platform::launch_file(&data_dir().join("incoming")) {
            let p = PathBuf::from(&f);
            if let Some(parent) = p.parent() {
                me.loc = Loc::Fs(parent.to_path_buf());
            }
            if let Some(k) = archive::detect(&p) {
                let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                match me.s.ext_open {
                    1 | 2 | 3 => {
                        me.refresh();
                        me.cursor = me.items.iter().position(|i| i.name == name).unwrap_or(0);
                        match me.s.ext_open {
                            1 => me.do_act(Act::ExtractHere, vec![name]),
                            2 => me.do_act(Act::ExtractNamed, vec![name]),
                            _ => me.simple_sheet(name),
                        }
                    }
                    _ => me.open_archive(p, k, String::new(), String::new()),
                }
            }
        }
        me.refresh();
        me
    }

    // ------------------------------------------------------------ listing

    fn refresh(&mut self) {
        if let Some(se) = &mut self.search {
            se.started = None; // re-run the search instead of listing the folder
            se.last_edit = Instant::now() - Duration::from_secs(1);
            return;
        }
        self.list_error = None;
        let mut items = vec![];
        match &self.loc {
            Loc::Fs(p) => {
                if self.s.updir && p.parent().is_some() {
                    items.push(Item { name: "..".into(), is_dir: true, size: 0, mtime: None, kind: None, up: true, icon: FileIcon::Up, sub: None });
                }
                // Android hides the contents of /storage/emulated (and sometimes /storage) from
                // apps; show the known storage folders there instead of an empty list.
                let ps = p.to_string_lossy().to_string();
                let synthetic: Vec<String> = match ps.as_str() {
                    "/storage/emulated" => vec!["0".into()],
                    "/storage" => {
                        let mut v = vec!["emulated".to_string()];
                        if let Ok(rd) = std::fs::read_dir("/storage") {
                            for e in rd.flatten() {
                                let n = e.file_name().to_string_lossy().to_string();
                                if n != "emulated" && n != "self" {
                                    v.push(n);
                                }
                            }
                        }
                        v
                    }
                    _ => vec![],
                };
                if !synthetic.is_empty() {
                    for n in synthetic {
                        if p.join(&n).is_dir() {
                            items.push(Item { name: n, is_dir: true, size: 0, mtime: None, kind: None, up: false, icon: FileIcon::Folder, sub: None });
                        }
                    }
                } else {
                match std::fs::read_dir(p) {
                    Ok(rd) => {
                        for e in rd.flatten() {
                            let name = e.file_name().to_string_lossy().to_string();
                            if !self.s.hidden && name.starts_with('.') {
                                continue;
                            }
                            let md = std::fs::metadata(e.path()).ok();
                            let is_dir = md.as_ref().map(|m| m.is_dir()).unwrap_or(false);
                            let kind = if is_dir { None } else { archive::detect_name(&name) };
                            let hidden = self.s.hidden;
                            let count = if is_dir {
                                std::fs::read_dir(e.path()).map(|r| r.flatten().filter(|c| hidden || !c.file_name().to_string_lossy().starts_with('.')).count() as u64).unwrap_or(u64::MAX)
                            } else {
                                0
                            };
                            items.push(Item {
                                icon: icons::classify(&name, is_dir, kind.is_some()),
                                size: if is_dir { count } else { md.as_ref().map(|m| m.len()).unwrap_or(0) },
                                mtime: md.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64),
                                name,
                                is_dir,
                                kind,
                                up: false,
                                sub: None,
                            });
                        }
                    }
                    Err(e) if rootfs::on() => match rootfs::list(p) {
                        Ok(v) => {
                            for r in v {
                                if !self.s.hidden && r.name.starts_with('.') {
                                    continue;
                                }
                                let kind = if r.is_dir { None } else { archive::detect_name(&r.name) };
                                items.push(Item { icon: icons::classify(&r.name, r.is_dir, kind.is_some()), size: if r.is_dir { u64::MAX } else { r.size }, mtime: r.mtime, name: r.name, is_dir: r.is_dir, kind, up: false, sub: None });
                            }
                        }
                        Err(re) => self.list_error = Some(format!("{e}\nRoot: {re}")),
                    },
                    Err(e) => {
                        self.list_error = Some(if e.kind() == std::io::ErrorKind::PermissionDenied {
                            "Android does not allow access to this folder (turn on Root mode in Settings → Root on a rooted device)".into()
                        } else {
                            e.to_string()
                        })
                    }
                }
                }
            }
            Loc::Arc { inner, .. } => {
                items.push(Item { name: "..".into(), is_dir: true, size: 0, mtime: None, kind: None, up: true, icon: FileIcon::Up, sub: None });
                if let Some(c) = &self.arc {
                    let prefix = if inner.is_empty() { String::new() } else { format!("{inner}/") };
                    for e in c.entries.iter() {
                        let Some(rest) = e.path.strip_prefix(&prefix) else { continue };
                        if rest.is_empty() || rest.contains('/') {
                            continue;
                        }
                        if !self.s.hidden && rest.starts_with('.') {
                            continue;
                        }
                        let kind = if e.is_dir { None } else { archive::detect_name(rest) };
                        items.push(Item {
                            icon: icons::classify(rest, e.is_dir, kind.is_some()),
                            name: rest.to_string(),
                            is_dir: e.is_dir,
                            size: e.size,
                            mtime: e.mtime,
                            kind,
                            up: false,
                            sub: None,
                        });
                    }
                }
            }
        }
        let s = &self.s;
        items.sort_by(|a, b| {
            use std::cmp::Ordering as O;
            if a.up != b.up {
                return if a.up { O::Less } else { O::Greater };
            }
            if a.is_dir != b.is_dir {
                return if a.is_dir { O::Less } else { O::Greater };
            }
            let ord = match s.sort {
                1 => ext_of(&a.name).cmp(&ext_of(&b.name)).then_with(|| natural(&a.name, &b.name)),
                2 => a.size.cmp(&b.size).then_with(|| natural(&a.name, &b.name)),
                3 => a.mtime.cmp(&b.mtime).then_with(|| natural(&a.name, &b.name)),
                _ => natural(&a.name, &b.name),
            };
            if s.desc {
                ord.reverse()
            } else {
                ord
            }
        });
        self.items = items;
        self.sel.retain(|n| self.items.iter().any(|i| &i.name == n));
        if self.cursor >= self.items.len() {
            self.cursor = self.items.len().saturating_sub(1);
        }
    }

    fn navigate(&mut self, loc: Loc) {
        // when going up, keep the cursor on the folder we came from
        let came_from = match (&self.loc, &loc) {
            (Loc::Fs(old), Loc::Fs(new)) if old.parent() == Some(new.as_path()) => old.file_name().map(|s| s.to_string_lossy().to_string()),
            (Loc::Arc { inner: old, .. }, Loc::Arc { inner: new, .. }) if old.starts_with(new.as_str()) && old != new => old.rsplit('/').next().map(|s| s.to_string()),
            (Loc::Arc { file, .. }, Loc::Fs(_)) => file.file_name().map(|s| s.to_string_lossy().to_string()),
            _ => None,
        };
        self.loc = loc;
        self.sel.clear();
        self.refresh();
        self.cursor = came_from.and_then(|n| self.items.iter().position(|i| i.name == n)).unwrap_or(0);
        self.scroll_pending = true;
    }

    // ------------------------------------------------------------ panes

    fn take_pane(&mut self) -> Pane {
        Pane {
            loc: std::mem::replace(&mut self.loc, Loc::Fs(PathBuf::from("/"))),
            items: std::mem::take(&mut self.items),
            list_error: self.list_error.take(),
            arc: self.arc.take(),
            loading: self.loading.take(),
            multi: std::mem::take(&mut self.multi),
            sel: std::mem::take(&mut self.sel),
            new_archive_mode: std::mem::take(&mut self.new_archive_mode),
            cursor: self.cursor,
            list_offset: self.list_offset,
            list_view_h: self.list_view_h,
            search: self.search.take(),
        }
    }

    fn put_pane(&mut self, p: Pane) {
        self.loc = p.loc;
        self.items = p.items;
        self.list_error = p.list_error;
        self.arc = p.arc;
        self.loading = p.loading;
        self.multi = p.multi;
        self.sel = p.sel;
        self.new_archive_mode = p.new_archive_mode;
        self.cursor = p.cursor;
        self.list_offset = p.list_offset;
        self.list_view_h = p.list_view_h;
        self.search = p.search;
    }

    fn swap_panes(&mut self) {
        if let Some(o) = self.other.take() {
            let cur = self.take_pane();
            self.put_pane(o);
            self.other = Some(cur);
            self.active_right = !self.active_right;
        }
    }

    fn ensure_other(&mut self) {
        if self.other.is_some() {
            return;
        }
        let cur = self.take_pane();
        let home = if Path::new(&self.s.home).is_dir() { PathBuf::from(&self.s.home) } else { cur_dir_of(&cur.loc) };
        self.loc = Loc::Fs(home);
        self.refresh();
        let o = self.take_pane();
        self.put_pane(cur);
        self.other = Some(o);
    }

    fn refresh_other(&mut self) {
        if self.other.is_some() {
            self.swap_panes();
            if let Loc::Fs(_) = self.loc {
                self.refresh();
            }
            self.swap_panes();
        }
    }

    /// Folder shown in the inactive pane, if both panes are visible and it is a real folder.
    fn other_dir(&self) -> Option<PathBuf> {
        if !self.layout_two {
            return None;
        }
        match self.other.as_ref().map(|o| &o.loc) {
            Some(Loc::Fs(p)) => Some(p.clone()),
            _ => None,
        }
    }

    /// Storage locations followed by favorites: (label, path, icon kind).
    fn places(&self) -> Vec<(String, String, icons::FolderKind)> {
        let mut nav = self.storages();
        for f in &self.s.favorites {
            let n = Path::new(f).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or(f.clone());
            nav.push((n.clone(), f.clone(), place_kind(f, &n)));
        }
        nav
    }

    fn storages(&self) -> Vec<(String, String, icons::FolderKind)> {
        let mut nav = vec![("Internal Storage".to_string(), STORAGE.to_string(), icons::FolderKind::Home)];
        if let Ok(rd) = std::fs::read_dir("/storage") {
            let mut sds: Vec<String> = rd
                .flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n != "emulated" && n != "self" && Path::new("/storage").join(n).is_dir())
                .collect();
            sds.sort();
            let many = sds.len() > 1;
            for (k, n) in sds.into_iter().enumerate() {
                let label = if many { format!("SD Card {}", k + 1) } else { "SD Card".into() };
                nav.push((label, format!("/storage/{n}"), icons::FolderKind::Sd));
            }
        }
        #[cfg(all(target_os = "android", feature = "drive"))]
        if self.drive_connected {
            nav.push(("Google Drive".into(), "saf:drive:root".into(), icons::FolderKind::ProviderStorage));
        }
        for (uri, name) in &self.provider_roots {
            nav.push((name.clone(), format!("saf:{uri}"), icons::FolderKind::ProviderStorage));
        }
        nav
    }

    fn fs_dir(&self) -> Option<PathBuf> {
        match &self.loc {
            Loc::Fs(p) => Some(p.clone()),
            _ => None,
        }
    }

    fn go_up(&mut self) -> bool {
        if self.in_drive() { self.saf_back(); return true; }
        match self.loc.clone() {
            Loc::Fs(p) => {
                if let Some(parent) = p.parent() {
                    self.navigate(Loc::Fs(parent.to_path_buf()));
                    true
                } else {
                    false
                }
            }
            Loc::Arc { file, kind, inner } => {
                if inner.is_empty() {
                    if file.starts_with(data_dir().join("drive-preview")) && self.browsing_drive() {
                        self.arc = None;
                        self.navigate(Loc::Fs(self.saf.as_ref().unwrap().local_dir.clone()));
                        if self.running.is_none() {
                            let _ = std::fs::remove_file(file);
                        }
                        self.screen = Screen::Saf;
                        return true;
                    }
                    let parent = file.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("/"));
                    self.arc = None;
                    self.navigate(Loc::Fs(parent));
                } else {
                    let up = inner.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
                    self.navigate(Loc::Arc { file, kind, inner: up });
                }
                true
            }
        }
    }

    fn open_archive(&mut self, file: PathBuf, kind: Kind, pwd: String, enter: String) {
        let kind = if self.s.combine_pipe { kind } else { match kind { Kind::TarGz => Kind::Gz, Kind::TarBz2 => Kind::Bz2, Kind::TarXz => Kind::Xz, Kind::TarZst => Kind::Zst, Kind::TarLz4 => Kind::Lz4, Kind::TarZ => Kind::Z, Kind::TarLz => Kind::Lz, Kind::TarLzma => Kind::Lzma, k => k } };
        self.loading = Some(file.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let right = self.active_right;
        let cache = data_dir().join("rootcache");
        std::thread::spawn(move || {
            let mut file = file;
            // archives in folders only root can read are copied to the app's cache first
            if rootfs::on() && std::fs::File::open(&file).is_err() {
                let _ = std::fs::create_dir_all(&cache);
                let copy = cache.join(file.file_name().unwrap_or_default());
                if rootfs::read_to(&file, &copy).is_ok() {
                    file = copy;
                }
            }
            let mut pwd = pwd;
            let mut res = archive::list(&file, kind, &pwd);
            if pwd.is_empty() && matches!(res, Err(ArcError::NeedPassword)) {
                for saved in pwstore::list() {
                    if let Ok(v) = archive::list(&file, kind, &saved) {
                        res = Ok(v);
                        pwd = saved;
                        break;
                    }
                }
            } else if !pwd.is_empty() && res.is_ok() {
                pwstore::remember(&pwd);
            }
            // archives whose names are readable but data is encrypted (zip): find a saved password now
            if pwd.is_empty() {
                if let Ok(v) = &res {
                    if v.iter().any(|e| e.encrypted) {
                        if let Some(p) = pwstore::list().into_iter().find(|p| archive::check_password(&file, kind, v, p)) {
                            pwd = p;
                        }
                    }
                }
            }
            let _ = tx.send(Msg::Listed { file, kind, pwd, res, enter, right });
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        #[cfg(all(target_os = "android", feature = "drive"))]
        if self.drive_connecting {
            if let Some(event) = platform::drive_event() {
                self.drive_connecting = false;
                self.drive_connected = platform::drive_connected();
                if event == "connected" { self.drive_cache.clear(); self.saf_enter("drive:root".into()); } else { self.toast(event); }
            } else {
                self.ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
        #[cfg(all(target_os = "android", feature = "drive"))]
        {
            self.pump_drive();
            self.poll_drive_upload();
            self.poll_drive_mutation();
        }
        if let Some(result)=platform::saf_take_result(){match result{Ok(uri)=>{self.provider_roots=platform::saf_roots();self.saf_enter(uri);},Err(e)=>self.toast(e)}}
        self.poll_undo();
        if let Some(error)=pwstore::take_error(){self.toast(error);}
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::SafListed{request,result}=>{if let Some(state)=&mut self.saf{if state.request == request {state.busy=false;match result{Ok(mut entries)=>{entries.sort_by(|a,b|b.is_dir().cmp(&a.is_dir()).then_with(||natural(&a.name,&b.name)));state.entries=entries;state.selected.retain(|uri|state.entries.iter().any(|e|&e.uri==uri));},Err(e)=>state.error=Some(e)}}}},
                Msg::SafChanged=>self.saf_reload(),
                #[cfg(all(target_os = "android", feature = "drive"))]
                Msg::DriveChanges(epoch, result) => self.drive_changes_ready(epoch, result),
                #[cfg(all(target_os = "android", feature = "drive"))]
                Msg::DriveListed(epoch, parent, request, result) => self.drive_list_ready(epoch, parent, request, result),
                #[cfg(all(target_os = "android", feature = "drive"))]
                Msg::DriveUploaded(epoch) => {
                    if self.drive_cache.epoch() == epoch { self.check_drive_changes(); }
                },
                Msg::SafLocalChanged=>{self.refresh();self.refresh_other();},
                Msg::DriveArchive(file, kind)=>{self.screen=Screen::Browser;self.open_archive(file,kind,String::new(),String::new());},
                Msg::ArchivePreview { path, bytes } => {
                    match bytes {
                        Ok(bytes) if viewers::is_text(&path.to_string_lossy()) => {
                            let text = String::from_utf8_lossy(&bytes).into_owned();
                            self.viewer = Some(Viewer::Text { path, orig: text.clone(), text, read_only: true, note: "Archive preview (read-only)".into(), discard_armed: false });
                            self.screen = Screen::Viewer;
                        }
                        Ok(bytes) => {
                            if let Ok(image) = image::load_from_memory(&bytes) {
                                let image = image.thumbnail(4096,4096).to_rgba8();
                                let size = vec2(image.width() as f32, image.height() as f32);
                                let tex = self.ctx.load_texture("archive-preview", egui::ColorImage::from_rgba_unmultiplied([image.width() as usize,image.height() as usize], image.as_raw()), egui::TextureOptions::LINEAR);
                                self.viewer = Some(Viewer::Image { list: vec![path], idx: 0, tex: Some(tex), size, zoom: 1.0, pan: Vec2::ZERO, err: None, gen: 0 }); self.screen = Screen::Viewer;
                            } else { self.toast("Cannot decode this image".into()); }
                        }
                        Err(e) => self.toast(e),
                    }
                }
                Msg::Listed { file, kind, pwd, res, enter, right } => {
                    // the listing belongs to the pane that asked for it
                    let swapped = right != self.active_right && self.other.is_some();
                    if swapped {
                        self.swap_panes();
                    }
                    self.loading = None;
                    match res {
                        Ok(entries) => {
                            self.arc = Some(ArcCache { file: file.clone(), kind, entries: Arc::new(entries), pwd });
                            self.multi = false;
                            self.navigate(Loc::Arc { file, kind, inner: enter });
                        }
                        Err(ArcError::NeedPassword) => self.dialog = Dialog::Password { text: String::new(), then: PwdThen::List { file, kind }, wrong: false },
                        Err(ArcError::WrongPassword) => self.dialog = Dialog::Password { text: String::new(), then: PwdThen::List { file, kind }, wrong: true },
                        Err(e) => self.dialog = Dialog::Message { title: "Cannot open archive".into(), text: format!("The archive is damaged or uses an unsupported format.\n\n{e}") },
                    }
                    if swapped {
                        self.swap_panes();
                    }
                }
                Msg::Image { gen, img } => self.image_loaded(gen, img),
                Msg::AskOverwrite(d) => {
                    self.pending_extract = Some(d);
                    self.dialog = Dialog::Choice {
                        title: "Some files already exist".into(),
                        options: OVERWRITE_LABELS.iter().map(|x| x.to_string()).collect(),
                        sel: self.s.overwrite as usize,
                        purpose: ChoiceFor::ExtractConflict,
                    };
                }
                Msg::DriveSizes(sizes)=>{self.drive_sizes=sizes.into_iter().collect();self.drive_sizes_pending=false;self.drive_sizes_at=Some(Instant::now());},
                Msg::GeneralInfo(n,saved)=>{self.general_info=Some((n,saved));self.general_pending=false;},
                Msg::InstalledApps(result)=>{match result {Ok(apps)=>{self.backups.apps=apps;self.backups.error=None;},Err(e)=>self.backups.error=Some(e)}},
                Msg::Thumb { path, img } => {
                    let tex = img.map(|i| self.ctx.load_texture(format!("thumb:{path}"), i, egui::TextureOptions::LINEAR));
                    self.thumbs.insert(path, tex);
                }
                Msg::Apk { path, info } => {
                    let meta = match info {
                        Some(i) => {
                            let tex = if i.px > 0 && i.rgba.len() == i.px * i.px * 4 {
                                Some(self.ctx.load_texture(format!("apk:{path}"), egui::ColorImage::from_rgba_premultiplied([i.px, i.px], &i.rgba), egui::TextureOptions::LINEAR))
                            } else {
                                None
                            };
                            ApkMeta { tex, version: i.version, pkg: i.pkg }
                        }
                        None => ApkMeta { tex: None, version: String::new(), pkg: String::new() },
                    };
                    self.apk_cache.insert(path, meta);
                }
                Msg::Done { ok, refresh, open } => {
                    if let Some(r) = &self.running {
                        if r.keep_on {
                            keep_screen_on(false);
                        }
                    }
                    self.running = None;
                    match ok {
                        Ok(m) => {
                            if !m.is_empty() {
                                self.toast(m);
                            }
                        }
                        Err(e) => self.dialog = Dialog::Message { title: "Error".into(), text: e },
                    }
                    if refresh {
                        if let Loc::Arc { file, kind, inner } = self.loc.clone() {
                            if !file.exists() {
                                self.arc = None;
                                self.navigate(Loc::Fs(file.parent().unwrap_or(Path::new("/")).to_path_buf()));
                            } else {
                                let pwd = self.arc.as_ref().map(|a| a.pwd.clone()).unwrap_or_default();
                                self.open_archive(file, kind, pwd, inner);
                            }
                        } else {
                            self.refresh();
                        }
                        self.refresh_other();
                    }
                    let view = std::mem::take(&mut self.view_after);
                    if let (Some(p), 1) = (&open, view) {
                        self.open_text(p.clone(), true);
                    } else if let (Some(p), 2) = (&open, view) {
                        self.open_image(p.clone());
                    } else if let Some(p) = open {
                        if let Err(e) = platform::open_file(&p.to_string_lossy()) {
                            self.toast(format!("No app can open this file ({e})"));
                        }
                    }
                }
            }
        }
    }

    fn toast(&mut self, t: String) {
        self.toast = Some((t, Instant::now() + Duration::from_millis(2600)));
    }

    // ------------------------------------------------------------ operations

    fn run(&mut self, title: &str, caption: &str, refresh: bool, f: impl FnOnce(&Progress) -> Result<(String, Option<PathBuf>), String> + Send + 'static) {
        let prog = Arc::new(Progress::default());
        self.running = Some(Running { title: title.into(), caption: caption.into(), prog: prog.clone(), hidden: false, keep_on: false });
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let r = f(&prog);
            let (ok, open) = match r {
                Ok((m, o)) => (Ok(m), o),
                Err(e) => (Err(e), None),
            };
            let _ = tx.send(Msg::Done { ok, refresh, open });
            ctx.request_repaint();
        });
    }

    fn targets_paths(&self, targets: &[String]) -> Vec<PathBuf> {
        match &self.loc {
            Loc::Fs(d) => targets.iter().map(|n| d.join(n)).collect(),
            _ => vec![],
        }
    }

    fn inner_paths(&self, targets: &[String]) -> Vec<String> {
        match &self.loc {
            Loc::Arc { inner, .. } => targets.iter().map(|n| if inner.is_empty() { n.clone() } else { format!("{inner}/{n}") }).collect(),
            _ => vec![],
        }
    }

    fn start_extract(&mut self, d: ExtractDlg) {
        let dest = PathBuf::from(d.dest.trim());
        let ow = [Overwrite::Replace, Overwrite::Skip, Overwrite::Rename][d.overwrite as usize];
        let fresh = !dest.exists();
        let ask = self.s.overwrite_ask && !d.asked && !fresh;
        let tx = self.tx.clone();
        self.run("Extracting", "Extracting:", true, move |p| {
            if ask {
                // overwrite confirmation: stop and ask if anything would be replaced
                p.set_name("Checking for existing files");
                if let Ok(v) = archive::list(&d.file, d.kind, &d.pwd) {
                    let clash = v.iter().filter(|e| !e.is_dir).any(|e| {
                        let wanted = d.only.as_ref().map(|o| o.iter().any(|x| e.path == *x || e.path.starts_with(&format!("{x}/")))).unwrap_or(true);
                        let rel = if d.strip.is_empty() { e.path.as_str() } else { e.path.strip_prefix(d.strip.as_str()).map(|r| r.trim_start_matches('/')).unwrap_or(&e.path) };
                        wanted && dest.join(rel).exists()
                    });
                    if clash {
                        let _ = tx.send(Msg::AskOverwrite(Box::new(d)));
                        return Ok((String::new(), None));
                    }
                }
            }
            std::fs::create_dir_all(&dest).map_err(|e| format!("Cannot create {}: {e}", dest.display()))?;
            let mut d = d;
            let typed = !d.pwd.is_empty();
            if !typed {
                if let Some(pw) = pwstore::find_for(&d.file, d.kind) {
                    d.pwd = pw;
                }
            }
            let o = archive::ExtractOpts { dest: &dest, pwd: &d.pwd, only: d.only.as_deref(), strip: &d.strip, overwrite: ow, test_only: false };
            match archive::extract(&d.file, d.kind, &o, p) {
                Ok(()) => {
                    if typed {
                        pwstore::remember(&d.pwd);
                    }
                    if fresh {
                        undo::record("Extract", undo::slot(&dest).map(|s| vec![(s, dest.clone())]).unwrap_or_default());
                    }
                    Ok(("Archive extracted".into(), None))
                }
                Err(ArcError::Cancelled) => Ok(("Operation cancelled".into(), None)),
                Err(ArcError::NeedPassword) => Err("This archive is password protected. Enter the password in the Extract dialog.".into()),
                Err(e) => Err(format!("Extraction failed: {e}")),
            }
        });
    }

    fn start_test(&mut self, files: Vec<PathBuf>, pwd: String) {
        self.run("Testing", "Testing:", false, move |p| {
            let n = files.len();
            for f in &files {
                let k = archive::detect(f).ok_or_else(|| format!("{} is not a supported archive", f.display()))?;
                let pwd = if pwd.is_empty() { pwstore::find_for(f, k).unwrap_or_default() } else { pwd.clone() };
                let o = archive::ExtractOpts { dest: Path::new("/"), pwd: &pwd, only: None, strip: "", overwrite: Overwrite::Skip, test_only: true };
                p.done.store(0, Ordering::Relaxed);
                match archive::extract(f, k, &o, p) {
                    Ok(()) => {}
                    Err(ArcError::Cancelled) => return Ok(("Operation cancelled".into(), None)),
                    Err(e) => return Err(format!("{}: {e}", f.file_name().unwrap_or_default().to_string_lossy())),
                }
            }
            Ok((if n > 1 { "All archives are OK".into() } else { "No errors found in the archive".into() }, None))
        });
    }

    fn start_compress(&mut self, d: CompressDlg) {
        let fmt = Format::ALL[d.fmt];
        let dir = PathBuf::from(d.dir.trim());
        let jobs: Vec<(Vec<PathBuf>, PathBuf)> = if d.separate && d.sources.len() > 1 {
            d.sources
                .iter()
                .map(|s| {
                    let stem = if fmt.is_autocomp() {
                        s.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "archive".into())
                    } else {
                        s.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "archive".into())
                    };
                    (vec![s.clone()], dir.join(format!("{stem}.{}", fmt.ext())))
                })
                .collect()
        } else {
            vec![(d.sources.clone(), dir.join(format!("{}.{}", d.name.trim(), fmt.ext())))]
        };
        for (_, out) in &jobs {
            if out.exists() {
                self.dialog = Dialog::Message { title: "Archive exists".into(), text: format!("{} already exists. Choose another name.", out.file_name().unwrap_or_default().to_string_lossy()) };
                return;
            }
        }
        let (level, pwd, del, solid) = (d.level, d.pwd.clone(), d.del, d.solid);
        let encryption = archive::EncryptionOptions { zip_legacy: d.zip_legacy, encrypt_names: d.encrypt_names };
        let split = if fmt.is_autocomp() { 0 } else { SPLIT_SIZES[d.split.min(SPLIT_SIZES.len() - 1)].1 };
        self.run("Compressing", "Compressing:", true, move |p| {
            for (srcs, out) in &jobs {
                p.done.store(0, Ordering::Relaxed);
                match archive::compress_with_options(srcs, out, fmt, level, if fmt.supports_password() { &pwd } else { "" }, solid, encryption, p) {
                    Ok(()) if split > 0 => {
                        let parts = archive::split_file(out, split, p).map_err(|e| format!("Splitting failed: {e}"))?;
                        undo::record("Compress", parts.iter().filter_map(|x| undo::slot(x).map(|s| (s, x.clone()))).collect());
                    }
                    Ok(()) => {}
                    Err(ArcError::Cancelled) => return Ok(("Operation cancelled".into(), None)),
                    Err(e) => return Err(format!("Compression failed: {e}")),
                }
            }
            if del {
                for (srcs, _) in &jobs {
                    for s in srcs {
                        if fmt == Format::ChdCd {
                            if let Ok(tracks) = autocomp::cue_files(s) {
                                if let Some(parent) = s.parent() {
                                    for track in tracks { let _ = ops::remove_any(&parent.join(track)); }
                                }
                            }
                        }
                        let _ = ops::remove_any(s);
                    }
                }
            } else if split == 0 {
                undo::record("Compress", jobs.iter().filter_map(|(_, out)| undo::slot(out).map(|s| (s, out.clone()))).collect());
            }
            Ok(("Archive created".into(), None))
        });
    }

    /// Place a pop-up of width `w` and natural height `want_h` directly above the bottom bar.
    /// It slides up from behind the bar; everything above the bar is dimmed.
    fn pop_geom(&mut self, ctx: &egui::Context, key: &str, area: &str, x: f32, w: f32, want_h: f32, dim: bool) -> Pop {
        let screen = ctx.content_rect();
        let edge = self.s.toolbar_edge;
        let mut bounds = screen.shrink(6.0);
        if self.bar_rect.is_positive() {
            match edge {0=>bounds.min.y=self.bar_rect.bottom(),1=>bounds.max.y=self.bar_rect.top(),2=>bounds.min.x=self.bar_rect.right(),_=>bounds.max.x=self.bar_rect.left()}
        }
        let h = want_h.min(bounds.height()).max(1.0);
        let now = ctx.input(|i| i.time);
        if self.pop_anim.0 != key {self.pop_anim=(key.to_string(),now);}
        let anim=1.0;
        let px=match edge {2=>bounds.left(),3=>(bounds.right()-w).max(bounds.left()),_=>x.clamp(bounds.left(),(bounds.right()-w).max(bounds.left()))};
        let pos=pos2(px,if edge==1 {bounds.bottom()-h} else {bounds.top()});
        ctx.set_transform_layer(egui::LayerId::new(egui::Order::Foreground,Id::new(area)),egui::emath::TSTransform::IDENTITY);
        if dim {ctx.layer_painter(egui::LayerId::new(egui::Order::Middle,Id::new("popdim"))).rect_filled(bounds,0.0,Color32::from_black_alpha((150.0*anim) as u8));}
        let clip=bounds;
        Pop { pos, h, clip, anim, key: self.pop_anim.1.to_bits() }
    }

    /// The app logo as a texture (About page).
    fn logo(&mut self, ctx: &egui::Context) -> egui::TextureHandle {
        if let Some(t) = &self.logo_tex {
            return t.clone();
        }
        let t = png_texture(ctx, "archbox-logo", include_bytes!("../assets/logo.png"));
        self.logo_tex = Some(t.clone());
        t
    }

    // ------------------------------------------------------------ undo / redo

    fn poll_undo(&mut self) {
        for ev in undo::drain() {
            match ev {
                undo::Event::New(r) => {
                    for old in self.redo_stack.drain(..) {
                        undo::purge(&old);
                    }
                    self.undo_stack.push(r);
                    if self.undo_stack.len() > undo::MAX {
                        let old = self.undo_stack.remove(0);
                        std::thread::spawn(move || undo::purge(&old));
                    }
                }
                undo::Event::Applied(r, was_undo, res) => {
                    self.undo_busy = false;
                    match res {
                        Ok(()) => {
                            self.toast(format!("{}: {}", if was_undo { "Undone" } else { "Redone" }, r.label));
                            if was_undo {
                                self.redo_stack.push(r);
                            } else {
                                self.undo_stack.push(r);
                            }
                        }
                        Err(e) => self.dialog = Dialog::Message { title: if was_undo { "Undo failed".into() } else { "Redo failed".into() }, text: e },
                    }
                    self.refresh();
                    if self.other.is_some() {
                        self.refresh_other();
                    }
                }
            }
        }
    }

    fn undo_redo(&mut self, undo: bool) {
        if self.undo_busy || self.running.is_some() {
            return;
        }
        let stack = if undo { &mut self.undo_stack } else { &mut self.redo_stack };
        let Some(rec) = stack.pop() else {
            self.toast(if undo { "Nothing to undo".into() } else { "Nothing to redo".into() });
            return;
        };
        self.undo_busy = true;
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let r = undo::apply(&rec, undo);
            undo::report(rec, undo, r);
            ctx.request_repaint();
        });
    }

    fn paste_job(&mut self, srcs: Vec<PathBuf>, dest: PathBuf, cut: bool) {
        self.run(if cut { "Moving files" } else { "Copying files" }, if cut { "Moving:" } else { "Copying:" }, true, move |p| match ops::paste(&srcs, &dest, cut, p) {
            Ok(v) => {
                let n = v.len();
                if cut {
                    undo::record("Move", v);
                } else {
                    undo::record("Copy", v.into_iter().filter_map(|(_, t)| undo::slot(&t).map(|s| (s, t))).collect());
                }
                Ok((format!("{n} item(s) {}", if cut { "moved" } else { "copied" }), None))
            }
            Err(e) if e == "cancelled" => Ok(("Operation cancelled".into(), None)),
            Err(_) if rootfs::on() => rootfs::copy_into(&srcs, &dest, cut).map(|_| (format!("{} item(s) {} (root)", srcs.len(), if cut { "moved" } else { "copied" }), None)),
            Err(e) => Err(e),
        });
    }

    /// Whether the open archive can be changed (add / delete / rename inside it).
    fn arc_editable(&self) -> bool {
        match &self.loc {
            Loc::Arc { file, kind, .. } => edit::editable(file, *kind),
            _ => false,
        }
    }

    /// Run an archive edit in the background and reopen the archive afterwards.
    fn run_edit(&mut self, e: edit::Edit) {
        let Loc::Arc { file, kind, .. } = self.loc.clone() else { return };
        let pwd = self.arc.as_ref().map(|a| a.pwd.clone()).unwrap_or_default();
        self.multi = false;
        self.sel.clear();
        self.run("Updating archive", "Updating:", true, move |p| match edit::apply(&file, kind, &pwd, &e, p) {
            Ok(m) => Ok((m, None)),
            Err(ArcError::Cancelled) => Ok(("Operation cancelled".into(), None)),
            Err(ArcError::NeedPassword) | Err(ArcError::WrongPassword) => Err("Open the archive with its password first.".into()),
            Err(err) => Err(format!("Could not update the archive: {err}")),
        });
    }

    fn paste_here(&mut self) {
        if self.in_drive() { self.paste_in_drive(); return; }
        if matches!(self.clip, Some(Clip::Drive(ref clip)) if clip.cut) {
            self.toast("Cut items from Google Drive can be moved to another Drive folder.".into());
            return;
        }
        if let (Loc::Arc { inner, .. }, Some(Clip::Fs { paths, .. })) = (self.loc.clone(), self.clip.clone()) {
            if !self.arc_editable() {
                self.toast("This kind of archive can't be changed (only ZIP, 7z and tar)".into());
                return;
            }
            self.clip = None;
            self.run_edit(edit::Edit::Add { srcs: paths, into: inner });
            return;
        }
        let Some(dest) = self.fs_dir() else {
            self.toast("Copy files from a folder to add them to the archive".into());
            return;
        };
        let Some(clip) = self.clip.take() else { return };
        match clip {
            Clip::Fs { paths, cut } => self.paste_job(paths, dest, cut),
            Clip::Drive(clip) => self.paste_drive_local(clip, dest),
            Clip::Arc { file, kind, pwd, items, strip } => {
                let ow = self.s.overwrite_mode();
                self.run("Extracting", "Extracting:", true, move |p| {
                    let o = archive::ExtractOpts { dest: &dest, pwd: &pwd, only: Some(&items), strip: &strip, overwrite: ow, test_only: false };
                    match archive::extract(&file, kind, &o, p) {
                        Ok(()) => Ok(("Files extracted".into(), None)),
                        Err(ArcError::Cancelled) => Ok(("Operation cancelled".into(), None)),
                        Err(e) => Err(e.to_string()),
                    }
                });
            }
        }
    }

    fn open_from_archive(&mut self, inner_path: String) {
        let Some(c) = &self.arc else { return };
        let (file, kind, pwd) = (c.file.clone(), c.kind, c.pwd.clone());
        if self.s.direct_open && (viewers::is_text(&inner_path) || viewers::is_image(&inner_path)) && c.entries.iter().any(|e| e.path == inner_path && e.size <= 10 << 20) && matches!(kind, Kind::Zip | Kind::SevenZ | Kind::Tar | Kind::TarGz | Kind::TarBz2 | Kind::TarXz) {
            self.view_after = 0;
            let tx = self.tx.clone(); let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let bytes = archive::read_small_entry(&file, kind, &inner_path, &pwd, 10 << 20).map_err(|e| e.to_string());
                let _ = tx.send(Msg::ArchivePreview { path: PathBuf::from(inner_path), bytes }); ctx.request_repaint();
            });
            return;
        }
        let tmp = PathBuf::from(&self.s.home).join("Download").join("ArchBox-temp");
        let strip = inner_path.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
        self.run("Opening", "Extracting:", false, move |p| {
            let _ = std::fs::create_dir_all(&tmp);
            let only = vec![inner_path.clone()];
            let o = archive::ExtractOpts { dest: &tmp, pwd: &pwd, only: Some(&only), strip: &strip, overwrite: Overwrite::Replace, test_only: false };
            archive::extract(&file, kind, &o, p).map_err(|e| e.to_string())?;
            let name = inner_path.rsplit('/').next().unwrap_or(&inner_path).to_string();
            Ok((String::new(), Some(tmp.join(name))))
        });
    }

    fn extract_dlg(&self, file: PathBuf, kind: Kind, only: Option<Vec<String>>, strip: String) -> ExtractDlg {
        let dest = match &self.loc {
            Loc::Fs(d) => d.clone(),
            Loc::Arc { file, .. } => file.parent().unwrap_or(Path::new("/")).to_path_buf(),
        };
        let stem = archive_stem(&file);
        let pwd = self.arc.as_ref().filter(|a| a.file == file).map(|a| a.pwd.clone()).unwrap_or_default();
        ExtractDlg { file, kind, dest: dest.join(stem).to_string_lossy().to_string(), pwd, show_pwd: false, only, strip, overwrite: self.s.overwrite, asked: false }
    }

    fn compress_dlg(&self, sources: Vec<PathBuf>) -> CompressDlg {
        let dir = if self.s.use_arc_dir && !self.s.arc_dir.is_empty() {
            self.s.arc_dir.clone()
        } else {
            self.fs_dir().unwrap_or_else(|| PathBuf::from(STORAGE)).to_string_lossy().to_string()
        };
        let name = if sources.len() == 1 {
            let n = sources[0].file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            if sources[0].is_dir() {
                n
            } else {
                match n.rfind('.') {
                    Some(i) if i > 0 => n[..i].to_string(),
                    _ => n,
                }
            }
        } else {
            self.fs_dir().and_then(|d| d.file_name().map(|s| s.to_string_lossy().to_string())).unwrap_or_else(|| "archive".into())
        };
        let fmt = if sources.len() == 1 && sources[0].is_file() { 0 } else { 0 };
        CompressDlg { zip_legacy: self.s.zip_encryption == 1, encrypt_names: self.s.encrypt_names, sources, name, dir, fmt, level: self.s.level_7z, pwd: String::new(), show_pwd: false, del: self.s.del_after, separate: false, solid: self.s.solid, split: 0 }
    }

    /// Execute an action on `targets` (names in current location).
    fn do_act(&mut self, a: Act, targets: Vec<String>) {
        self.dialog = Dialog::None;
        if self.in_drive() && self.drive_action_menu(a, &targets) { return; }
        let in_arc = matches!(self.loc, Loc::Arc { .. });
        match a {
            Act::Refresh => self.refresh(),
            Act::Open => {
                if let Some(n) = targets.first() {
                    if in_arc {
                        let p = self.inner_paths(&[n.clone()]).remove(0);
                        self.open_from_archive(p);
                    } else if let Some(p) = self.targets_paths(&[n.clone()]).first() {
                        if let Err(e) = platform::open_file(&p.to_string_lossy()) {
                            self.toast(format!("No app can open this file ({e})"));
                        }
                    }
                }
            }
            Act::ViewArc => {
                if let Some(p) = self.targets_paths(&targets).first().cloned() {
                    match archive::detect(&p) {
                        Some(k) => self.open_archive(p, k, String::new(), String::new()),
                        None => self.toast("Not a supported archive".into()),
                    }
                }
            }
            Act::ExtractDlg => {
                if in_arc {
                    let c = self.arc.as_ref().unwrap();
                    let (file, kind) = (c.file.clone(), c.kind);
                    let only = if targets.is_empty() { None } else { Some(self.inner_paths(&targets)) };
                    let strip = match &self.loc {
                        Loc::Arc { inner, .. } => inner.clone(),
                        _ => String::new(),
                    };
                    let d = self.extract_dlg(file, kind, only, strip);
                    self.dialog = Dialog::Extract(Box::new(d));
                } else if let Some(p) = self.targets_paths(&targets).first().cloned() {
                    if let Some(k) = archive::detect(&p) {
                        let d = self.extract_dlg(p, k, None, String::new());
                        self.dialog = Dialog::Extract(Box::new(d));
                    }
                }
            }
            Act::ExtractHere | Act::ExtractNamed => {
                for p in self.targets_paths(&targets) {
                    let Some(k) = archive::detect(&p) else { continue };
                    let mut d = self.extract_dlg(p.clone(), k, None, String::new());
                    if a == Act::ExtractHere {
                        d.dest = p.parent().unwrap_or(Path::new("/")).to_string_lossy().to_string();
                    }
                    self.start_extract(d);
                    break;
                }
            }
            Act::Test => {
                if in_arc {
                    let c = self.arc.as_ref().unwrap();
                    let (f, pw) = (c.file.clone(), c.pwd.clone());
                    self.start_test(vec![f], pw);
                } else {
                    let files: Vec<PathBuf> = self.targets_paths(&targets).into_iter().filter(|p| archive::detect(p).is_some()).collect();
                    if !files.is_empty() {
                        self.start_test(files, String::new());
                    }
                }
            }
            Act::CompressDlg => {
                let srcs = self.targets_paths(&targets);
                if !srcs.is_empty() {
                    let d = self.compress_dlg(srcs);
                    self.dialog = Dialog::Compress(Box::new(d));
                }
            }
            Act::Copy | Act::Cut => {
                if in_arc {
                    if a == Act::Cut {
                        self.toast("Files inside an archive can only be copied".into());
                        return;
                    }
                    let c = self.arc.as_ref().unwrap();
                    let strip = match &self.loc {
                        Loc::Arc { inner, .. } => inner.clone(),
                        _ => String::new(),
                    };
                    self.clip = Some(Clip::Arc { file: c.file.clone(), kind: c.kind, pwd: c.pwd.clone(), items: self.inner_paths(&targets), strip });
                } else {
                    self.clip = Some(Clip::Fs { paths: self.targets_paths(&targets), cut: a == Act::Cut });
                }
                self.multi = false;
                self.sel.clear();
                let n = targets.len();
                self.toast(format!("{n} item(s) {} — open a folder and press X or tap Paste", if a == Act::Cut { "cut" } else { "copied" }));
            }
            Act::Paste => self.paste_here(),
            Act::Undo => self.undo_redo(true),
            Act::BackupPage=>{self.focus_bar=false;self.settings_page=8;self.screen=Screen::Settings;},
            Act::RestoreSettings=>{self.dialog=Dialog::Pick(Box::new(FolderPick{cur:PathBuf::from(STORAGE),then:PickFor::RestoreSettings}));},
            Act::ResetSettings => {
                let favs = self.s.favorites.clone();
                self.s = Settings::default();
                self.s.favorites = favs;
                self.s.save();
                self.refresh();
                self.toast("Settings reset".into());
            }
            Act::EditText | Act::ViewImage => {
                if let Some(n) = targets.first() {
                    if in_arc {
                        self.view_after = if a == Act::EditText { 1 } else { 2 };
                        let p = self.inner_paths(&[n.clone()]).remove(0);
                        self.open_from_archive(p);
                    } else if let Some(p) = self.targets_paths(&[n.clone()]).first().cloned() {
                        if a == Act::EditText {
                            self.open_text(p, false);
                        } else {
                            self.open_image(p);
                        }
                    }
                }
            }
            Act::Redo => self.undo_redo(false),
            Act::Delete => {
                if in_arc && !self.arc_editable() {
                    self.toast("This kind of archive can't be changed (only ZIP, 7z and tar)".into());
                } else if !targets.is_empty() {
                    self.dialog = Dialog::ConfirmDelete { targets };
                }
            }
            Act::Rename => {
                if let Some(n) = targets.first() {
                    self.dialog = Dialog::Input { title: format!("Rename: {n}"), text: String::new(), purpose: InputFor::Rename, target: n.clone() };
                }
            }
            Act::Info => {
                if let Some(n) = targets.first().cloned() {
                    self.show_info(n);
                }
            }
            Act::Share => {
                let ps: Vec<String> = self.targets_paths(&targets).iter().filter(|p| p.is_file()).map(|p| p.to_string_lossy().to_string()).collect();
                if ps.is_empty() {
                    self.toast("Only files can be shared".into());
                } else if let Err(e) = platform::share_files(&ps) {
                    self.toast(e);
                }
            }
            Act::AddFav => {
                if let Loc::Fs(p) = &self.loc {
                    let p = p.to_string_lossy().to_string();
                    if !self.s.favorites.contains(&p) {
                        self.s.favorites.push(p);
                        self.s.save();
                    }
                    self.toast("Added to Favorites".into());
                }
            }
            Act::RemoveFav => {
                if let Loc::Fs(p) = &self.loc {
                    let p = p.to_string_lossy().to_string();
                    self.s.favorites.retain(|f| f != &p);
                    self.s.save();
                }
            }
            Act::NewFolder => self.dialog = Dialog::Input { title: "New folder".into(), text: String::new(), purpose: InputFor::NewFolder, target: String::new() },
            Act::NewFile => self.dialog = Dialog::Input { title: "New file".into(), text: String::new(), purpose: InputFor::NewFile, target: String::new() },
            Act::NewArchive => {
                self.multi = true;
                self.new_archive_mode = true;
                self.sel.clear();
                self.toast("Select files to add, then tap the Compress button".into());
            }
            Act::SelectAll => {
                self.multi = true;
                self.sel = self.items.iter().filter(|i| !i.up).map(|i| i.name.clone()).collect();
            }
            Act::SelectInvert => {
                self.multi = true;
                self.sel = self.items.iter().filter(|i| !i.up && !self.sel.contains(&i.name)).map(|i| i.name.clone()).collect();
            }
            Act::SelectNone => self.sel.clear(),
            Act::MultiSelect => {
                self.multi = !self.multi;
                self.new_archive_mode = false;
                self.sel.clear();
                if self.multi {
                    self.toast("Multi-select on: tap items to select them".into());
                }
            }
            Act::ViewMode(v) => {
                self.s.view = v;
                self.s.save();
            }
            Act::Sort(k) => {
                self.s.sort = k;
                self.s.save();
                self.refresh();
            }
            Act::SortDesc => {
                self.s.desc = !self.s.desc;
                self.s.save();
                self.refresh();
            }
            Act::SortAsc | Act::SortDescending => {
                self.s.desc = a == Act::SortDescending;
                self.s.save();
                self.refresh();
            }
            Act::Header(_) => {}
            Act::FavItem | Act::UnfavItem => {
                if let Some(p) = self.targets_paths(&targets).first() {
                    let ps = p.to_string_lossy().to_string();
                    if a == Act::FavItem {
                        if !self.s.favorites.contains(&ps) {
                            self.s.favorites.push(ps);
                        }
                        self.toast("Added to Favorites".into());
                    } else {
                        self.s.favorites.retain(|f| f != &ps);
                        self.toast("Removed from Favorites".into());
                    }
                    self.s.save();
                }
            }
            Act::Search => self.open_search(),
            Act::CompressZip => self.quick_compress(&targets, 1),
            Act::Compress7z => self.quick_compress(&targets, 0),
            Act::Install => {
                if let Some(p) = self.targets_paths(&targets).first() {
                    if bundle::is_bundle(&p.to_string_lossy()) {
                        self.install_bundle(p.clone());
                    } else if let Err(e) = platform::install_apk(&p.to_string_lossy()) {
                        self.dialog = Dialog::Message { title: "Install".into(), text: e };
                    }
                }
            }
            Act::Uninstall => {
                if let Some(p) = self.targets_paths(&targets).first() {
                    let ps = p.to_string_lossy().to_string();
                    let pkg = self.apk_cache.get(&ps).map(|m| m.pkg.clone()).or_else(|| platform::apk_info(&ps, 0).map(|i| i.pkg)).unwrap_or_default();
                    if pkg.is_empty() {
                        self.toast("Could not read the package name".into());
                    } else if let Err(e) = platform::uninstall(&pkg) {
                        self.toast(e);
                    }
                }
            }
            Act::ToggleHidden => {
                self.s.hidden = !self.s.hidden;
                self.s.save();
                self.refresh();
            }
            Act::Settings => {self.focus_bar=false;self.focus_side=false;self.focus_chips=false;self.a_down=None;self.held=None;self.settings_page=0;self.screen=Screen::Settings;},
            Act::About => {
                self.screen = Screen::Settings;
                self.settings_page = 9;
            }
            Act::Exit => platform::finish(),
            Act::Nav(_) => {}
            Act::CopyOther | Act::MoveOther => {
                let Some(dest) = self.other_dir() else { return };
                let srcs = self.targets_paths(&targets);
                let cut = a == Act::MoveOther;
                self.multi = false;
                self.sel.clear();
                self.paste_job(srcs, dest, cut);
            }
            Act::ExtractOther => {
                let Some(dest) = self.other_dir() else { return };
                if in_arc {
                    let c = self.arc.as_ref().unwrap();
                    let strip = match &self.loc {
                        Loc::Arc { inner, .. } => inner.clone(),
                        _ => String::new(),
                    };
                    let only = if targets.is_empty() { None } else { Some(self.inner_paths(&targets)) };
                    let d = ExtractDlg { file: c.file.clone(), kind: c.kind, dest: dest.to_string_lossy().to_string(), pwd: c.pwd.clone(), show_pwd: false, only, strip, overwrite: self.s.overwrite, asked: false };
                    self.multi = false;
                    self.sel.clear();
                    self.start_extract(d);
                } else if let Some(p) = self.targets_paths(&targets).first().cloned() {
                    if let Some(k) = archive::detect(&p) {
                        let mut d = self.extract_dlg(p.clone(), k, None, String::new());
                        d.dest = dest.join(archive_stem(&p)).to_string_lossy().to_string();
                        self.start_extract(d);
                    }
                }
            }
        }
    }

    fn show_info(&mut self, name: String) {
        let mut rows = vec![];
        let extra = Arc::new(std::sync::Mutex::new(vec![]));
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        match self.loc.clone() {
            Loc::Fs(d) => {
                let p = d.join(&name);
                let md = std::fs::symlink_metadata(&p).ok();
                let is_dir = p.is_dir();
                let kind = if is_dir { None } else { archive::detect_name(&name) };
                rows.push(("Type:".into(), if is_dir { "Folder".into() } else if let Some(k) = kind { format!("{} archive", k.name()) } else { type_name(&name) }));
                if let Some(m) = &md {
                    if m.file_type().is_symlink() {
                        if let Ok(t) = std::fs::read_link(&p) {
                            rows.push(("Link to:".into(), t.to_string_lossy().to_string()));
                        }
                    }
                }
                let md = std::fs::metadata(&p).ok();
                if !is_dir {
                    rows.push(("Size:".into(), size_full(md.as_ref().map(|m| m.len()).unwrap_or(0))));
                    if kind.is_some() {
                        let parts = archive::volume_set(&p);
                        if parts.len() > 1 {
                            rows.push(("Parts:".into(), format!("{} (all parts: {})", parts.len(), size_short(archive::src_len(&p)))));
                        }
                    }
                }
                if let Some(t) = md.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
                    rows.push(("Last modified:".into(), self.fmt_date(t.as_secs() as i64, true)));
                }
                #[cfg(unix)]
                if let Some(m) = &md {
                    use std::os::unix::fs::MetadataExt;
                    rows.push(("Permissions:".into(), format!("{} ({:o})", ops::perm_string(m.mode(), is_dir), m.mode() & 0o7777)));
                    rows.push(("UID/GID:".into(), format!("{}/{}", m.uid(), m.gid())));
                }
                rows.push(("Path:".into(), p.to_string_lossy().to_string()));
                rows.push(("Filesystem:".into(), ops::fs_type(&p)));
                let (ex, c) = (extra.clone(), cancel.clone());
                let ctx = self.ctx.clone();
                std::thread::spawn(move || {
                    if is_dir {
                        let pr = Progress::default();
                        let (bytes, files, dirs) = ops::tree_size(&p, Some(&pr));
                        let mut e = ex.lock().unwrap();
                        e.push(("Size:".into(), size_full(bytes)));
                        e.push(("Contains:".into(), format!("{files} files, {} folders", dirs.saturating_sub(1))));
                    } else {
                        if let Some(k) = kind {
                            if let Ok(entries) = archive::list(&p, k, "") {
                                let files = entries.iter().filter(|e| !e.is_dir).count();
                                let content: u64 = entries.iter().map(|e| e.size).sum();
                                let packed = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                                let mut e = ex.lock().unwrap();
                                e.push(("Files in archive:".into(), files.to_string()));
                                e.push(("Unpacked size:".into(), size_full(content)));
                                if content > 0 {
                                    e.push(("Ratio:".into(), format!("{:.0}%", packed as f64 * 100.0 / content as f64)));
                                }
                                e.push(("Encrypted:".into(), if entries.iter().any(|e| e.encrypted) { "Yes".into() } else { "No".into() }));
                            }
                            ctx.request_repaint();
                        }
                        if let Ok(h) = archive::md5_file(&p, &c) {
                            ex.lock().unwrap().push(("MD5:".into(), h));
                        }
                    }
                    ctx.request_repaint();
                });
            }
            Loc::Arc { inner, file, .. } => {
                let full = if inner.is_empty() { name.clone() } else { format!("{inner}/{name}") };
                if let Some(c) = &self.arc {
                    if let Some(e) = c.entries.iter().find(|e| e.path == full) {
                        rows.push(("Type:".into(), if e.is_dir { "Folder".into() } else { type_name(&name) }));
                        if e.is_dir {
                            let pre = format!("{full}/");
                            let sub: Vec<&Entry> = c.entries.iter().filter(|x| x.path.starts_with(&pre)).collect();
                            rows.push(("Size:".into(), size_full(sub.iter().map(|x| x.size).sum())));
                            rows.push(("Contains:".into(), format!("{} files", sub.iter().filter(|x| !x.is_dir).count())));
                        } else {
                            rows.push(("Size:".into(), size_full(e.size)));
                            if let Some(pk) = e.packed {
                                rows.push(("Packed size:".into(), size_full(pk)));
                            }
                        }
                        if let Some(t) = e.mtime {
                            rows.push(("Last modified:".into(), self.fmt_date(t, true)));
                        }
                        rows.push(("Encrypted:".into(), if e.encrypted { "Yes".into() } else { "No".into() }));
                    }
                }
                rows.push(("Archive:".into(), file.to_string_lossy().to_string()));
                rows.push(("Path inside:".into(), full));
            }
        }
        self.dialog = Dialog::Info(Box::new(InfoDlg { name, rows, extra, cancel }));
    }

    fn fmt_date(&self, t: i64, with_time: bool) -> String {
        let (y, m, d, h, mi, _) = archive::civil_from_unix(t + self.tz);
        if with_time {
            format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}")
        } else {
            format!("{y:04}-{m:02}-{d:02}")
        }
    }

    fn sheet_for(&mut self, targets: Vec<String>) {
        if self.in_drive() { self.drive_sheet(&targets); return; }
        if targets.is_empty() {
            return;
        }
        let in_arc = matches!(self.loc, Loc::Arc { .. });
        let single = targets.len() == 1;
        let first = self.items.iter().find(|i| i.name == targets[0]).cloned();
        let mut acts = vec![];
        if in_arc {
            if single && first.as_ref().map(|i| !i.is_dir).unwrap_or(false) {
                if viewers::is_image(&targets[0]) {
                    acts.push(Act::ViewImage);
                }
                if viewers::is_text(&targets[0]) {
                    acts.push(Act::EditText);
                }
                acts.push(Act::Open);
            }
            acts.extend([Act::ExtractDlg, Act::Copy]);
            if self.arc_editable() {
                acts.push(Act::Delete);
                if single {
                    acts.push(Act::Rename);
                }
            }
            if single {
                acts.push(Act::Info);
            }
        } else {
            // X / hold A: compress, properties, copy, cut, delete, rename, share (+ favorites, other panel)
            let all_arc = targets.iter().all(|n| self.items.iter().any(|i| &i.name == n && i.kind.is_some()));
            acts.push(Act::CompressDlg);
            if !single && all_arc {
                acts.extend([Act::ExtractHere, Act::ExtractNamed, Act::Test]);
            }
            if single {
                acts.push(Act::Info);
            }
            acts.extend([Act::Copy, Act::Cut, Act::Delete]);
            if single && !targets[0].contains('/') {
                acts.push(Act::Rename);
            }
            if targets.iter().all(|n| self.items.iter().any(|i| &i.name == n && !i.is_dir)) {
                acts.push(Act::Share);
            }
            if single && first.as_ref().map(|i| i.is_dir).unwrap_or(false) {
                let ps = self.targets_paths(&targets).first().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
                acts.push(if self.s.favorites.contains(&ps) { Act::UnfavItem } else { Act::FavItem });
            }
        }
        if self.other_dir().is_some() {
            let pos = if in_arc { acts.iter().position(|a| matches!(a, Act::Copy)).unwrap_or(acts.len()) } else { acts.len() };
            let mut extra = vec![];
            if in_arc {
                extra.push(Act::ExtractOther);
            } else {
                if single && first.as_ref().map(|i| i.kind.is_some()).unwrap_or(false) {
                    extra.push(Act::ExtractOther);
                }
                extra.extend([Act::CopyOther, Act::MoveOther]);
            }
            for (k, a) in extra.into_iter().enumerate() {
                acts.insert(pos + k, a);
            }
        }
        let title = if single { targets[0].rsplit('/').next().unwrap_or(&targets[0]).to_string() } else { format!("{} items selected", targets.len()) };
        self.dialog = Dialog::Sheet { title, targets, acts };
        self.menu_open_time = self.ctx.input(|i| i.time);
    }

    /// One-tap "Compress to .zip / .7z" with default settings.
    /// A / tap on a file: the short menu (install, view, extract to ./name, test, compress).
    fn simple_sheet(&mut self, name: String) {
        let Some(it) = self.items.iter().find(|i| i.name == name).cloned() else { return };
        let mut acts = vec![];
        let apk = it.icon == FileIcon::Apk && ext_of(&it.name) == "apk";
        if apk || bundle::is_bundle(&it.name) {
            acts.push(Act::Install);
        }
        if apk {
            if let Some(p) = self.targets_paths(&[name.clone()]).first() {
                let ps = p.to_string_lossy().to_string();
                let pkg = self.apk_cache.get(&ps).map(|m| m.pkg.clone()).or_else(|| platform::apk_info(&ps, 0).map(|i| i.pkg));
                if pkg.map(|k| !k.is_empty() && platform::is_installed(&k)).unwrap_or(false) {
                    acts.push(Act::Uninstall);
                }
            }
        }
        if it.kind.is_some() {
            acts.extend([Act::ViewArc, Act::ExtractNamed, Act::Test, Act::CompressDlg]);
        } else {
            if viewers::is_image(&it.name) {
                acts.push(Act::ViewImage);
            }
            if viewers::is_text(&it.name) || (ext_of(&it.name).is_empty() && it.size < 4 << 20) {
                acts.push(Act::EditText);
            }
            acts.extend([Act::Open, Act::CompressDlg]);
        }
        let title = name.rsplit('/').next().unwrap_or(&name).to_string();
        self.dialog = Dialog::Sheet { title, targets: vec![name], acts };
        self.menu_open_time = self.ctx.input(|i| i.time);
    }

    /// Install a split APK bundle through a PackageInstaller session.
    fn install_bundle(&mut self, path: PathBuf) {
        if !platform::can_install() {
            self.dialog = Dialog::Message {
                title: "Install".into(),
                text: "Allow ArchComp to install unknown apps in the screen that just opened, then choose Install again.".into(),
            };
            platform::open_unknown_sources();
            return;
        }
        self.run("Installing", "Installing:", false, move |p| {
            let plan = bundle::plan(&path, &platform::supported_abis())?;
            // read the package id from the base APK so the result can be checked
            let tmp = data_dir().join("tmp").join("bundle-base.apk");
            p.set_name("Reading package");
            let id = bundle::extract_entry(&path, &plan.base, &tmp).ok().and_then(|_| platform::apk_id(&tmp.to_string_lossy()));
            let _ = std::fs::remove_file(&tmp);
            let before = id.as_ref().and_then(|(pkg, _)| platform::installed_version(pkg));

            let total: u64 = plan.parts.iter().map(|x| x.size).sum();
            p.total.store(total, Ordering::Relaxed);
            p.done.store(0, Ordering::Relaxed);
            let names: Vec<(String, u64)> = plan.parts.iter().map(|x| (x.entry.clone(), x.size)).collect();
            let sid = platform::session_install(&names, &mut |i, write| {
                let part = &plan.parts[i];
                p.set_name(&part.entry);
                bundle::stream(&path, &part.entry, write, |n| {
                    p.done.fetch_add(n, Ordering::Relaxed);
                    !p.cancel.load(Ordering::Relaxed)
                })
            });
            let sid = match sid {
                Ok(id) => id,
                Err(e) if p.cancel.load(Ordering::Relaxed) => return Ok((format!("Operation cancelled ({e})"), None)),
                Err(e) => return Err(format!("Install failed: {e}")),
            };
            std::thread::sleep(Duration::from_millis(400));
            if platform::session_alive(sid) {
                platform::confirm_session(sid).map_err(|e| format!("Could not show the install prompt: {e}"))?;
            }
            p.set_name("Confirm the installation on screen\u{2026}");
            let start = Instant::now();
            while platform::session_alive(sid) && start.elapsed() < Duration::from_secs(900) {
                if p.cancel.load(Ordering::Relaxed) {
                    return Ok(("Install left pending".into(), None));
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            std::thread::sleep(Duration::from_millis(300));
            let ok = match &id {
                Some((pkg, code)) => {
                    // same-version reinstalls can't be told apart from a cancel; treat as installed
                    let _ = before;
                    platform::installed_version(pkg) == Some(*code)
                }
                None => true,
            };
            // xapk: OBB data goes to Android/obb
            let mut obb_err = None;
            if ok && !plan.obb.is_empty() {
                let root = PathBuf::from("/storage/emulated/0/Android/obb");
                for (entry, rel) in &plan.obb {
                    p.set_name(rel);
                    if let Err(e) = bundle::extract_entry(&path, entry, &root.join(rel)) {
                        obb_err = Some(e);
                        break;
                    }
                }
            }
            match (ok, obb_err) {
                (true, None) => Ok(("App installed".into(), None)),
                (true, Some(e)) => Ok((format!("App installed, but OBB data could not be copied: {e}"), None)),
                (false, _) => Err("Install cancelled or failed".into()),
            }
        });
    }

    fn quick_compress(&mut self, targets: &[String], fmt: usize) {
        let srcs = self.targets_paths(targets);
        if srcs.is_empty() {
            return;
        }
        let mut d = self.compress_dlg(srcs);
        d.fmt = fmt;
        d.level = if Format::ALL[fmt] == Format::Zip { self.s.level_zip } else { self.s.level_7z };
        d.del = false;
        let ext = Format::ALL[fmt].ext();
        let out = archive::unique_path(&PathBuf::from(&d.dir).join(format!("{}.{}", d.name, ext)));
        let fname = out.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        d.name = fname.strip_suffix(&format!(".{ext}")).unwrap_or(&fname).to_string();
        self.multi = false;
        self.sel.clear();
        self.start_compress(d);
    }

    fn tap_item(&mut self, it: &Item) {
        if it.up {
            self.go_up();
            return;
        }
        if self.multi {
            if !self.sel.remove(&it.name) {
                self.sel.insert(it.name.clone());
            }
            return;
        }
        match self.loc.clone() {
            Loc::Fs(d) => {
                if it.is_dir {
                    self.search = None;
                    self.navigate(Loc::Fs(d.join(&it.name)));
                } else {
                    let apk = it.icon == FileIcon::Apk;
                    let n = vec![it.name.clone()];
                    match (it.kind.is_some() && !apk, self.s.arc_open, self.s.file_open) {
                        (true, 1, _) => self.do_act(Act::ViewArc, n),
                        (true, 2, _) => self.do_act(Act::ExtractHere, n),
                        (true, 3, _) => self.do_act(Act::ExtractNamed, n),
                        (false, _, 1) if it.kind.is_none() => self.do_act(Act::Open, n),
                        (false, _, 2) if it.kind.is_none() && viewers::is_image(&it.name) => self.do_act(Act::ViewImage, n),
                        (false, _, 2) if it.kind.is_none() && viewers::is_text(&it.name) => self.do_act(Act::EditText, n),
                        (false, _, 2) if it.kind.is_none() => self.do_act(Act::Open, n),
                        _ => self.simple_sheet(it.name.clone()),
                    }
                }
            }
            Loc::Arc { file, kind, inner } => {
                if it.is_dir {
                    let n = if inner.is_empty() { it.name.clone() } else { format!("{inner}/{}", it.name) };
                    self.navigate(Loc::Arc { file, kind, inner: n });
                } else {
                    self.sheet_for(vec![it.name.clone()]);
                }
            }
        }
    }

    fn nav_scope(&self) -> String {
        if self.running.as_ref().map(|r| !r.hidden).unwrap_or(false) && matches!(self.dialog, Dialog::None) {
            return "progress".into();
        }
        let d = match &self.dialog {
            Dialog::None if self.screen == Screen::Saf => return "saf-browser".into(),
            Dialog::None => return if self.screen == Screen::Settings { format!("settings:{}", self.settings_page) } else { "browser".into() },
            Dialog::Sheet { title, .. } => format!("sheet:{title}"),
            Dialog::Menu { anchor, acts, .. } => format!("menu:{:.0}:{:.0}:{}", anchor.x, anchor.y, acts.len()),
            Dialog::Compress(_) => "compress".into(),
            Dialog::Extract(_) => "extract".into(),
            Dialog::Password { .. } => "pwd".into(),
            Dialog::Input { title, .. } => format!("input:{title}"),
            Dialog::ConfirmDelete { .. } => "del".into(),
            Dialog::Info(i) => format!("info:{}", i.name),
            Dialog::About => "about".into(),
            Dialog::Message { title, .. } => format!("msg:{title}"),
            Dialog::Pick(p) => format!("pick:{}", p.cur.display()),
            Dialog::Choice { title, .. } => format!("choice:{title}"),
            Dialog::ConfirmCancel => "ccancel".into(),
            Dialog::ViewBox => "viewbox".into(),
        };
        format!("dlg:{d}")
    }

    fn tools_acts(&self) -> Vec<(Act, bool)> {
        if self.in_drive() { return self.drive_tools(); }
        if matches!(self.loc, Loc::Arc { .. }) {
            vec![(Act::ExtractDlg, true), (Act::Test, true), (Act::Paste, matches!(self.clip, Some(Clip::Fs { .. })) && self.arc_editable()), (Act::MultiSelect, true)]
        } else {
            vec![(Act::NewFolder, true), (Act::NewFile, true), (Act::NewArchive, true), (Act::Undo, !self.undo_stack.is_empty()), (Act::Redo, !self.redo_stack.is_empty()), (Act::Paste, self.clip.is_some()), (Act::SelectAll, true)]
        }
    }

    /// Controller / keyboard navigation.
    /// D-pad moves, A opens, B goes back, X = item menu, Y = multi-select,
    /// L1/R1 = page up/down, L2/R2 = top/bottom, Start = main menu, Select = tools.
    fn on_pad(&mut self, p: Pad) {
        nav_set_active(true);
        if matches!(p,Pad::Back) {self.handle_back();return;}
        let p=match p {Pad::LUp=>Pad::Up,Pad::LDown=>Pad::Down,Pad::LLeft=>Pad::Left,Pad::LRight=>Pad::Right,p=>p};
        let modal = !matches!(self.dialog, Dialog::None) || self.running.as_ref().map(|r| !r.hidden).unwrap_or(false);
        if matches!(self.dialog, Dialog::ViewBox) && matches!(dpad_of(p), Pad::Up | Pad::Down | Pad::Left | Pad::Right) {
            // grid: row 0 = Detailed, Compact, Grid, (gap), Hidden; row 1 = Name, Size, Date, Type, Desc
            let (mut r, mut c) = self.vb_pos;
            match dpad_of(p) {
                Pad::Left => c = c.saturating_sub(if r == 0 && c == 4 { 2 } else { 1 }),
                Pad::Right => c = (c + if r == 0 && c == 2 { 2 } else { 1 }).min(4),
                Pad::Up => r = 0,
                Pad::Down => r = 1,
                _ => {}
            }
            if r == 0 && c == 3 {
                c = 4;
            }
            self.vb_pos = (r, c);
            let idx = if r == 0 { [0, 1, 2, 3, 3][c] } else { 4 + c };
            NAV.with(|n| {
                let mut n = n.borrow_mut();
                n.active = true;
                n.idx = idx;
                n.moved = true;
            });
            return;
        }
        if matches!(p, Pad::Start) && !modal {
            self.dialog = Dialog::Menu { anchor: self.bar_rect.right_top(), acts: self.more_acts(), nav: vec![] };
            return;
        }
        if self.screen==Screen::Settings && !modal {self.settings_pad(p);return;}
        if self.screen == Screen::Saf && !modal { self.saf_pad(p); return; }
        if self.screen == Screen::Viewer && !modal {
            self.viewer_pad(p);
            return;
        }
        if modal || self.screen == Screen::Settings || self.screen == Screen::Viewer {
            if !matches!(p, Pad::AHold | Pad::L3 | Pad::R3) {
                nav_pad(p);
            }
            return;
        }
        match p {
            Pad::L3 => return self.undo_redo(true),
            Pad::R3 => return self.undo_redo(false),
            _ => {}
        }
        // thumbsticks scroll the file list; elsewhere they are the D-pad
        let p = if self.focus_bar || self.focus_side { dpad_of(p) } else { p };
        let p = match p {
            Pad::SLeft => Pad::Left,
            Pad::SRight => Pad::Right,
            o => o,
        };
        let screen = self.ctx.content_rect();
        let menu_anchor = if self.bar_rect.is_positive() { pos2(self.bar_rect.right() - 8.0, self.bar_rect.top()) } else { pos2(screen.right() - 8.0, screen.bottom() - 60.0) };
        match p {
            Pad::Start => {
                self.dialog = Dialog::Menu { anchor: menu_anchor, acts: self.more_acts(), nav: vec![] };
                return;
            }
            Pad::Select => {
                if self.multi {
                    let targets: Vec<String> = self.items.iter().filter(|i| self.sel.contains(&i.name)).map(|i| i.name.clone()).collect();
                    if !targets.is_empty() {
                        self.sheet_for(targets);
                        return;
                    }
                }
                self.dialog = Dialog::Menu { anchor: menu_anchor, acts: self.tools_acts(), nav: vec![] };
                return;
            }
            _ => {}
        }
        if self.focus_bar {
            let n=self.bar_count.max(1);
            let inward=direction_edge(p)==Some(self.s.toolbar_edge^1);
            if inward {
                self.focus_bar=false; self.focus_side=false;
                self.focus_chips=self.search.is_some();
            } else {
                match p {
                    Pad::Left => self.bar_idx=(self.bar_idx+n-1)%n,
                    Pad::Right => self.bar_idx=(self.bar_idx+1)%n,
                    Pad::Up if self.s.toolbar_edge>=2 => self.bar_idx=(self.bar_idx+n-1)%n,
                    Pad::Down if self.s.toolbar_edge>=2 => self.bar_idx=(self.bar_idx+1)%n,
                    Pad::A=>self.bar_act=true,
                    _=>{}
                }
            }
            return;
        }
        if self.focus_chips {
            if self.search.is_none() {
                self.focus_chips = false;
            } else {
                match p {
                    Pad::Left => self.chip_idx = self.chip_idx.saturating_sub(1),
                    Pad::Right => self.chip_idx = (self.chip_idx + 1).min(CHIP_LABELS.len() - 1),
                    Pad::A => {
                        if let Some(se) = &mut self.search {
                            se.chips ^= 1 << self.chip_idx;
                            se.last_edit = Instant::now() - Duration::from_secs(1);
                        }
                    }
                    Pad::Up | Pad::Down => {
                        self.focus_chips=false; self.focus_side=false;
                        let edge=if self.s.toolbar_edge<2 {self.s.toolbar_edge} else {0};
                        self.focus_bar=direction_edge(p)==Some(edge);
                        self.bar_idx=2;
                    }
                    _ => {}
                }
                return;
            }
        }
        if self.focus_side {
            let places=self.places(); let n=places.len().max(1);
            let d=direction_edge(p);
            let boundary=match d {Some(0)=>if self.places_reversed(){self.side_cursor+1>=n}else{self.side_cursor==0},Some(1)=>if self.places_reversed(){self.side_cursor==0}else{self.side_cursor+1>=n},Some(2)=>self.s.storage_edge>=2 || self.side_cursor==0,Some(3)=>self.s.storage_edge>=2 || self.side_cursor+1>=n,_=>false};
            if d==Some(self.s.toolbar_edge) && d!=Some(self.s.storage_edge^1) && boundary {self.focus_side=false;self.focus_bar=true;self.bar_idx=0;}
            else if d==Some(self.s.storage_edge^1) && (self.s.storage_edge>=2 || boundary) {self.focus_side=false;}
            else {
                match p {
                    Pad::Up => self.side_cursor=if self.places_reversed(){(self.side_cursor+1).min(n-1)}else{self.side_cursor.saturating_sub(1)},
                    Pad::Down if !boundary => self.side_cursor=if self.places_reversed(){self.side_cursor.saturating_sub(1)}else{(self.side_cursor+1).min(n-1)},
                    Pad::Down if self.s.toolbar_edge==1 => {self.focus_side=false;self.focus_bar=true;self.bar_idx=0;},
                Pad::X if self.side_cursor >= self.storages().len() && self.side_cursor < places.len() => {
                    let path = places[self.side_cursor].1.clone();
                    self.s.favorites.retain(|f| *f != path);
                    self.s.save();
                    self.toast(format!("Removed \"{}\" from Favorites", places[self.side_cursor].0));
                    self.side_cursor = self.side_cursor.min(self.places().len().saturating_sub(1));
                }
                Pad::A => {
                    if self.side_cursor < places.len() {
                        let path = places[self.side_cursor].1.clone();
                        self.go_place(path);
                        self.focus_side = false;
                    }
                }
                    _=>{}
                }
            }
            return;
        }
        let n = self.items.len();
        let cols = if self.s.view == 2 { self.last_cols.max(1) } else { 1 };
        let c = self.cursor.min(n.saturating_sub(1));
        if let Some(edge)=direction_edge(p) {
            let boundary=n==0 || match edge {0=>c<cols,1=>c/cols==(n-1)/cols,2=>c%cols==0 && !(self.layout_two && self.active_right),_ => (c%cols==cols-1 || c+1==n || cols==1) && !(self.layout_two && !self.active_right)};
            if boundary {
                if self.layout_side && edge==self.s.storage_edge {self.focus_side=true;self.focus_bar=false;self.focus_chips=false;return;}
                if edge==self.s.toolbar_edge {self.focus_bar=true;self.focus_side=false;self.focus_chips=false;self.bar_idx=0;return;}
                if self.search.is_some() && edge==if self.s.toolbar_edge<2 {self.s.toolbar_edge} else {0} {self.focus_chips=true;return;}
            }
        }
        if n==0 {
            if self.layout_two && ((matches!(p,Pad::Left) && self.active_right) || (matches!(p,Pad::Right) && !self.active_right)) { self.swap_panes(); }
            return;
        }
        let cols = if self.s.view == 2 { self.last_cols.max(1) } else { 1 };
        let row = if self.s.view == 2 { 100.0 } else if self.s.view == 1 { 47.0 } else { 59.0 } * self.s.fs() * [0.85,1.0,1.25][self.s.item_size as usize];
        let page = ((self.list_view_h / row).floor() as usize).max(1) * cols;
        let mv = |c: usize, d: i64| -> usize { (c as i64 + d).clamp(0, n as i64 - 1) as usize };
        let c = self.cursor.min(n - 1);
        match p {
            Pad::Up | Pad::SUp => self.cursor = mv(c, -(cols as i64)),
            Pad::Down | Pad::SDown => self.cursor = mv(c, cols as i64),
            Pad::L1 => self.cursor = mv(c, -(page as i64)),
            Pad::R1 => self.cursor = mv(c, page as i64),
            Pad::L2 => self.cursor = 0,
            Pad::R2 => self.cursor = n - 1,
            Pad::Left => {
                if cols > 1 && c % cols != 0 {
                    self.cursor = c - 1;
                } else if self.layout_two && self.active_right {
                    self.swap_panes();
                } else if self.layout_side && self.s.storage_edge == 2 {
                    self.focus_side = true;
                    let cur = cur_dir_of(&self.loc).to_string_lossy().to_string();
                    self.side_cursor = self.places().iter().position(|pl| pl.1 == cur).unwrap_or(0);
                }
            }
            Pad::Right => {
                if cols > 1 && c % cols != cols - 1 && c + 1 < n {
                    self.cursor = c + 1;
                } else if self.layout_two && !self.active_right {
                    self.swap_panes();
                }
            }
            Pad::A => {
                if let Some(it) = self.items.get(c).cloned() {
                    self.tap_item(&it);
                }
            }
            Pad::X if self.clip.is_some() && !self.multi && matches!(self.loc, Loc::Fs(_)) => self.paste_here(),
            Pad::X | Pad::AHold => self.long_press(c),
            Pad::Y => {
                if self.multi {
                    if let Some(it) = self.items.get(c) {
                        if !it.up && !self.sel.remove(&it.name) {
                            self.sel.insert(it.name.clone());
                        }
                    }
                } else {
                    self.multi = true;
                    if let Some(it) = self.items.get(c) {
                        if !it.up {
                            self.sel.insert(it.name.clone());
                        }
                    }
                }
            }
            _ => {}
        }
        if self.y_held && self.multi && !self.focus_bar && !self.focus_side && self.cursor != c {
            if let Some(it) = self.items.get(c) { if !it.up { self.sel.insert(it.name.clone()); } }
            if let Some(it) = self.items.get(self.cursor) {
                if !it.up { self.sel.insert(it.name.clone()); }
            }
        }
        self.scroll_pending = true;
    }

    fn more_acts(&self) -> Vec<(Act, bool)> {
        let mut actions = vec![(Act::Settings, true), (Act::About, true), (Act::Exit, true)];
        if self.in_drive() { actions.insert(0, (Act::Refresh, true)); }
        actions
    }

    fn handle_back(&mut self) {
        if self.screen==Screen::Browser && matches!(self.dialog,Dialog::None) && self.back_armed.map(|t|t.elapsed()<Duration::from_secs(2)).unwrap_or(false){self.back_armed=None;platform::finish();return;} 
        if self.screen == Screen::Browser && self.focus_bar && matches!(self.dialog, Dialog::None) {
            self.focus_bar = false;
            return;
        }
        if !matches!(self.dialog, Dialog::None) {
            if let Dialog::Info(i) = &self.dialog {
                i.cancel.store(true, Ordering::Relaxed);
            }
            self.dialog = Dialog::None;
            return;
        }
        if self.running.as_ref().map(|r| !r.hidden).unwrap_or(false) {
            if let Some(r) = &mut self.running {
                r.hidden = true;
            }
            return;
        }
        if self.screen == Screen::Saf { self.saf_back(); return; }
        if self.screen==Screen::Viewer && self.ctx.egui_wants_keyboard_input(){self.ctx.memory_mut(|m|{if let Some(id)=m.focused(){m.surrender_focus(id);}});platform::hide_keyboard();return;}
        if self.screen == Screen::Viewer {
            self.close_viewer();
            return;
        }
        if self.screen == Screen::Settings {
            self.focus_bar=false;
            if self.settings_page == 9 {
                self.settings_page = 0;
                self.screen = Screen::Browser;
            } else if self.settings_page != 0 {
                self.settings_page = 0;
            } else {
                self.screen = Screen::Browser;
            }
            return;
        }
        if self.search.is_some() && !self.multi {
            self.close_search();
            return;
        }
        if self.multi {
            self.multi = false;
            self.new_archive_mode = false;
            self.sel.clear();
            return;
        }
        let at_top = match &self.loc {
            Loc::Fs(p) => p.to_string_lossy() == self.s.home || p.parent().is_none(),
            _ => false,
        };
        if self.s.back_action == 2 && !self.focus_side {
            platform::finish();
            return;
        }
        if !at_top && self.go_up() {
            self.center_pending = self.s.back_action == 1;
            return;
        }
        if self.back_armed.map(|t| t.elapsed() < Duration::from_secs(2)).unwrap_or(false) {
            platform::finish();
        } else {
            self.back_armed = Some(Instant::now());
            self.toast("Press B / Back again to exit".into());
        }
    }
}

fn archive_stem(p: &Path) -> String {
    let mut n = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    // "Movie.part01.rar" -> "Movie.rar", "Files.7z.001" -> "Files.7z", "Movie.r00" -> "Movie.rar"
    if let Some((stem, ext)) = n.rsplit_once('.') {
        if ext.len() >= 3 && ext.chars().all(|c| c.is_ascii_digit()) {
            n = stem.to_string();
        } else if ext.len() == 3 && matches!(ext.as_bytes()[0], b'r' | b's' | b'R' | b'S') && ext[1..].chars().all(|c| c.is_ascii_digit()) {
            n = format!("{stem}.rar");
        }
    }
    let lower = n.to_lowercase();
    if lower.ends_with(".rar") {
        if let Some(i) = lower.rfind(".part") {
            if lower[i + 5..lower.len() - 4].chars().all(|c| c.is_ascii_digit()) && i + 5 < lower.len() - 4 {
                n = format!("{}.rar", &n[..i]);
            }
        }
    }
    let l = n.to_lowercase();
    for e in [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tar.lz4"] {
        if l.ends_with(e) {
            return n[..n.len() - e.len()].to_string();
        }
    }
    match n.rfind('.') {
        Some(i) if i > 0 => n[..i].to_string(),
        _ => format!("{n}_files"),
    }
}

fn ext_of(n: &str) -> String {
    match n.rfind('.') {
        Some(i) if i > 0 => n[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}

fn type_name(n: &str) -> String {
    let e = ext_of(n);
    if e.is_empty() {
        "File".into()
    } else {
        format!("{} file", e.to_uppercase())
    }
}

/// Case-insensitive natural ordering ("file2" < "file10").
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(|c| c.is_ascii_digit()) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(|c| c.is_ascii_digit()) {
                    nb.push(c);
                    bi.next();
                }
                let o = na.trim_start_matches('0').len().cmp(&nb.trim_start_matches('0').len()).then(na.trim_start_matches('0').cmp(nb.trim_start_matches('0')));
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

fn size_short(b: u64) -> String {
    let f = b as f64;
    if b < 1024 {
        format!("{b} B")
    } else if f < 1024.0 * 1024.0 {
        format!("{:.1} KB", f / 1024.0)
    } else if f < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", f / 1048576.0)
    } else {
        format!("{:.2} GB", f / 1073741824.0)
    }
}

fn size_full(b: u64) -> String {
    let mut s = String::new();
    for (i, c) in b.to_string().chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            s.push(' ');
        }
        s.push(c);
    }
    let digits: String = s.chars().rev().collect();
    if b >= 1024 {
        format!("{} ({digits} bytes)", size_short(b))
    } else {
        format!("{digits} bytes")
    }
}

fn setup_fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    let mut have_roboto = false;
    for (name, path) in [("roboto", "/system/fonts/Roboto-Regular.ttf"), ("cjk", "/system/fonts/NotoSansCJK-Regular.ttc"), ("arabic", "/system/fonts/NotoNaskhArabic-Regular.ttf"), ("arabic2", "/system/fonts/NotoSansArabic-Regular.ttf"), ("hindi", "/system/fonts/NotoSansDevanagari-Regular.ttf"), ("thai", "/system/fonts/NotoSansThai-Regular.ttf"), ("georgian", "/system/fonts/NotoSansGeorgian-Regular.ttf")] {
        if let Ok(bytes) = std::fs::read(path) {
            defs.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
            let fam = defs.families.entry(FontFamily::Proportional).or_default();
            if name == "roboto" {
                fam.insert(0, name.into());
                have_roboto = true;
            } else {
                fam.push(name.into());
            }
        }
    }
    let _ = have_roboto;
    ctx.set_fonts(defs);
}

// ================================================================ drawing helpers

fn layout(p: &egui::Painter, text: &str, size: f32, color: Color32, max_w: f32, rows: usize) -> Arc<egui::Galley> {
    let displayed=i18n::visual(text);
    let mut job = LayoutJob::single_section(displayed.into_owned(), TextFormat { font_id: FontId::proportional(size), color, ..Default::default() });
    job.wrap.max_width = max_w.max(1.0);
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    p.layout_job(job)
}

fn text(p: &egui::Painter, pos: Pos2, s: &str, size: f32, color: Color32, max_w: f32, bold: bool) -> Vec2 {
    let g = layout(p, s, size, color, max_w, 1);
    let sz = g.size();
    if bold {
        p.galley(pos + vec2(0.4, 0.0), g.clone(), color);
    }
    p.galley(pos, g, color);
    sz
}

/// Text that keeps the END visible (for paths): "…/folder/sub".
fn text_tail(p: &egui::Painter, pos: Pos2, s: &str, size: f32, color: Color32, max_w: f32) {
    let g = layout(p, s, size, color, f32::INFINITY, 1);
    if g.size().x <= max_w {
        p.galley(pos, g, color);
        return;
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        let cand: String = std::iter::once('…').chain(chars[mid..].iter().copied()).collect();
        if layout(p, &cand, size, color, f32::INFINITY, 1).size().x <= max_w {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    let cand: String = std::iter::once('…').chain(chars[lo.min(chars.len())..].iter().copied()).collect();
    p.galley(pos, layout(p, &cand, size, color, f32::INFINITY, 1), color);
}

fn icon_btn(ui: &mut Ui, rect: Rect, id: &str, g: Glyph, col: Color32) -> egui::Response {
    let r = ui.interact(rect, Id::new(id), Sense::click());
    if r.is_pointer_button_down_on() {
        ui.painter().circle_filled(rect.center(), rect.width() * 0.45, col.gamma_multiply(0.18));
    }
    g(ui.painter(), rect.center(), 24.0, col);
    r
}

fn checkbox(p: &egui::Painter, c: Pos2, on: bool, t: &Theme) {
    let r = Rect::from_center_size(c, vec2(18.0, 18.0));
    if on {
        p.rect_filled(r, 2.0, t.accent);
        p.add(Shape::line(vec![c + vec2(-5.0, 0.0), c + vec2(-1.5, 4.0), c + vec2(5.5, -4.0)], Stroke::new(2.2, Color32::WHITE)));
    } else {
        p.rect_stroke(r.shrink(1.0), 2.0, Stroke::new(2.0, t.sub), egui::StrokeKind::Middle);
    }
}

fn radio(p: &egui::Painter, c: Pos2, on: bool, t: &Theme) {
    let col = if on { t.accent } else { t.sub };
    p.circle_stroke(c, 9.0, Stroke::new(2.0, col));
    if on {
        p.circle_filled(c, 5.0, col);
    }
}

fn switch(p: &egui::Painter, c: Pos2, on: bool, t: &Theme) {
    let track = Rect::from_center_size(c, vec2(34.0, 14.0));
    let x = if on { c.x + 10.0 } else { c.x - 10.0 };
    p.rect_filled(track, 7.0, if on { t.accent.gamma_multiply(0.5) } else { t.sub.gamma_multiply(0.5) });
    p.circle_filled(pos2(x, c.y + 1.0), 11.0, Color32::from_black_alpha(40));
    p.circle_filled(pos2(x, c.y), 10.0, if on { t.accent } else { Color32::from_gray(if t.dark { 0xBD } else { 0xF5 }) });
}

fn press(ui: &Ui, r: &egui::Response, rect: Rect, t: &Theme) {
    if r.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, 0.0, if t.dark { Color32::from_white_alpha(16) } else { Color32::from_black_alpha(14) });
    }
}

fn spinner(ui: &Ui, c: Pos2, r: f32, col: Color32) {
    let time = ui.input(|i| i.time);
    let start = (time * 4.0) % std::f64::consts::TAU;
    let sweep = 1.2 + 0.9 * ((time * 2.0).sin() + 1.0);
    let pts: Vec<Pos2> = (0..=30)
        .map(|k| {
            let a = start + sweep * k as f64 / 30.0;
            c + vec2(a.cos() as f32 * r, a.sin() as f32 * r)
        })
        .collect();
    ui.painter().add(Shape::line(pts, Stroke::new(r * 0.18, col)));
    ui.ctx().request_repaint();
}

fn flat_button(ui: &mut Ui, label: &str, col: Color32) -> bool {
    let label_translated=i18n::title(label); let label=label_translated.as_ref();
    let natural=layout(ui.painter(),label,14.5,col,f32::INFINITY,1);
    let w = (natural.size().x + 24.0).max(64.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
    if resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(r.shrink(3.0), 2.0, col.gamma_multiply(0.15));
    }
    let p = ui.painter();
    let g = layout(p, label, 14.5, col, w, 1);
    let pos = r.center() - g.size() / 2.0;
    p.galley(pos + vec2(0.4, 0.0), g.clone(), col);
    p.galley(pos, g, col);
    let hit = nav_item(ui, r);
    resp.clicked() || hit.activate
}

fn dialog_frame(t: &Theme) -> egui::Frame {
    egui::Frame::new()
        .fill(t.dialog)
        .corner_radius(CornerRadius::same(4))
        .shadow(egui::epaint::Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(110) })
        .inner_margin(egui::Margin { left: 20, right: 20, top: 18, bottom: 8 })
}

fn modal<R>(ctx: &egui::Context, id: &str, t: &Theme, w: f32, content: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    let m = egui::Modal::new(Id::new(id)).backdrop_color(Color32::from_black_alpha(130)).frame(dialog_frame(t)).show(ctx, |ui| {
        ui.set_width(w);
        ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
        content(ui)
    });
    let close = m.should_close();
    (m.inner, close)
}

fn dlg_title(ui: &mut Ui, s: &str, t: &Theme) {
    let s_translated=i18n::title(s); let s=s_translated.as_ref();
    ui.add(egui::Label::new(egui::RichText::new(s).size(19.0).color(t.text).strong()).truncate());
    ui.add_space(6.0);
}

fn label(ui: &mut Ui, s: &str, t: &Theme) {
    let s_translated=i18n::tr(s); let s=s_translated.as_ref();
    ui.label(egui::RichText::new(s).size(14.0).color(t.sub));
}

fn edit(ui: &mut Ui, v: &mut String, t: &Theme, password: bool, hint: &str) -> egui::Response {
    let r = ui.add(
        egui::TextEdit::singleline(v)
            .password(password)
            .hint_text(i18n::tr(hint).as_ref())
            .text_color(t.text)
            .font(FontId::proportional(16.0))
            .desired_width(ui.available_width())
            .margin(vec2(4.0, 8.0))
            .frame(egui::Frame::NONE),
    );
    let y = r.rect.bottom() + 1.0;
    let col = if r.has_focus() { t.accent } else { t.sub };
    ui.painter().line_segment([pos2(r.rect.left(), y), pos2(r.rect.right(), y)], Stroke::new(if r.has_focus() { 2.0 } else { 1.0 }, col));
    if nav_item(ui, r.rect).activate {
        r.request_focus();
    }
    r
}

/// Full-width text field with a trailing icon button; returns (field response, button clicked).
fn field_btn(ui: &mut Ui, id: &str, v: &mut String, t: &Theme, password: bool, hint: &str, g: Glyph, active: bool) -> (egui::Response, bool) {
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(w, 42.0), Sense::hover());
    let fr = Rect::from_min_max(row.min, pos2(row.right() - 48.0, row.bottom()));
    let br = Rect::from_min_max(pos2(row.right() - 44.0, row.top()), row.max);
    let r = ui.put(
        fr,
        egui::TextEdit::singleline(v)
            .id_salt(id)
            .password(password)
            .hint_text(i18n::tr(hint).as_ref())
            .text_color(t.text)
            .font(FontId::proportional(16.0))
            .margin(vec2(4.0, 8.0))
            .frame(egui::Frame::NONE),
    );
    let col = if r.has_focus() { t.accent } else { t.sub };
    ui.painter().line_segment([pos2(fr.left(), fr.bottom()), pos2(fr.right(), fr.bottom())], Stroke::new(if r.has_focus() { 2.0 } else { 1.0 }, col));
    if nav_item(ui, fr).activate {
        r.request_focus();
    }
    let bhit = nav_item(ui, br);
    let b = ui.interact(br, Id::new((id, "btn")), Sense::click());
    if b.is_pointer_button_down_on() {
        ui.painter().circle_filled(br.center(), 20.0, t.accent.gamma_multiply(0.2));
    }
    g(ui.painter(), br.center(), 24.0, if active { t.accent } else { t.sub });
    (r, b.clicked() || bhit.activate)
}

fn check_row(ui: &mut Ui, on: &mut bool, label: &str, t: &Theme) {
    let label_translated=i18n::title(label); let label=label_translated.as_ref();
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    checkbox(ui.painter(), pos2(r.left() + 10.0, r.center().y), *on, t);
    text(ui.painter(), pos2(r.left() + 32.0, r.center().y - 9.0), label, 15.0, t.text, w - 36.0, false);
    let hit = nav_item(ui, r);
    if resp.clicked() || hit.activate {
        *on = !*on;
    }
}

fn combo(ui: &mut Ui, id: &str, sel: &mut usize, options: &[&str], t: &Theme) -> bool {
    let before = *sel;
    let w = ui.available_width();
    let r = egui::ComboBox::from_id_salt(id).width(w).selected_text(egui::RichText::new(i18n::tr(options[*sel])).size(15.0).color(t.text)).show_ui(ui, |ui| {
        ui.set_min_width(w);
        for (k, o) in options.iter().enumerate() {
            ui.selectable_value(sel, k, egui::RichText::new(i18n::tr(o)).size(16.0));
        }
    });
    // controller: Left/Right (or A) cycle through the options
    let hit = nav_item(ui, r.response.rect);
    let n = options.len();
    if hit.lr != 0 {
        *sel = (*sel as i32 + hit.lr).rem_euclid(n as i32) as usize;
    } else if hit.activate {
        *sel = (*sel + 1) % n;
    }
    before != *sel
}

/// Everything ArchComp ships with: (name, author, license, site).
const LICENSES: &[(&str, &str, &str, &str)] = &[
    ("unicode-bidi", "The Servo Project Developers", "MIT or Apache 2.0", "https://github.com/servo/unicode-bidi"),
    ("arabic_reshaper", "Nbiba Bedis", "MIT", "https://github.com/sigmaSd/arabic-reshaper-rs"),
    ("egui / eframe", "Emil Ernerfeldt and contributors", "MIT or Apache 2.0", "https://github.com/emilk/egui"),
    ("egui default fonts (Ubuntu-Light, Hack, Noto Emoji, emoji-icon-font)", "Canonical, Source Foundry, Google, jslegers", "Ubuntu Font Licence 1.0, MIT, SIL OFL 1.1", "https://github.com/emilk/egui"),
    ("Roboto (system font)", "Google", "Apache 2.0", "https://github.com/googlefonts/roboto"),
    ("winit", "The winit contributors", "Apache 2.0 (patched for gamepads)", "https://github.com/rust-windowing/winit"),
    ("glow", "Joshua Groves and contributors", "MIT or Apache 2.0 or Zlib", "https://github.com/grovesNL/glow"),
    ("android-activity / ndk / ndk-context", "Rust Mobile", "MIT or Apache 2.0", "https://github.com/rust-mobile"),
    ("jni", "jni-rs contributors", "MIT or Apache 2.0", "https://github.com/jni-rs/jni-rs"),
    ("zip", "zip-rs contributors", "MIT", "https://github.com/zip-rs/zip2"),
    ("sevenz-rust2 (7z)", "Nils Hasenbanck, dyz1990", "Apache 2.0", "https://github.com/hasenbanck/sevenz-rust"),
    ("lzma-rust2 (LZMA / LZMA2 / XZ)", "Nils Hasenbanck", "Apache 2.0", "https://github.com/hasenbanck/lzma-rust2"),
    ("ppmd-rust (PPMd)", "Nils Hasenbanck", "CC0 1.0 or MIT-0", "https://github.com/hasenbanck/ppmd-rust"),
    ("rars (RAR 4 / RAR 5)", "bitplane", "Apache 2.0", "https://github.com/bitplane/rars"),
    ("tar", "Alex Crichton", "MIT or Apache 2.0", "https://github.com/alexcrichton/tar-rs"),
    ("flate2 / miniz_oxide (Deflate, gzip)", "Alex Crichton, Frommi and contributors", "MIT or Apache 2.0", "https://github.com/rust-lang/flate2-rs"),
    ("zopfli", "Google and zopfli-rs contributors", "Apache 2.0", "https://github.com/zopfli-rs/zopfli"),
    ("deflate64", "anatawa12", "MIT", "https://github.com/anatawa12/deflate64-rs"),
    ("bzip2 / libbz2-rs-sys", "Trifecta Tech Foundation; bzip2 by Julian Seward", "MIT or Apache 2.0; bzip2-1.0.6 licence", "https://github.com/trifectatechfoundation/libbzip2-rs"),
    ("ruzstd (Zstandard)", "Moritz Borcherding", "MIT", "https://github.com/KillingSpark/zstd-rs"),
    ("lz4_flex (LZ4)", "Pascal Seitz", "MIT", "https://github.com/pseitz/lz4_flex"),
    ("delharc (LZH / LHA, also ARJ methods 1-3)", "Rafal Michalski", "MIT or Apache 2.0", "https://github.com/royaltm/rust-delharc"),
    ("cab (Microsoft Cabinet)", "Matthew D. Steele", "MIT", "https://github.com/mdsteele/rust-cab"),
    ("lzxd (LZX, used for CAB and CHM)", "Lonami Exo", "MIT or Apache 2.0", "https://github.com/Lonami/lzxd"),
    ("fatfs (FAT disk images)", "Rafał Harabień", "MIT", "https://github.com/rafalh/rust-fatfs"),
    ("ntfs (NTFS disk images)", "Colin Finck", "MIT or Apache 2.0", "https://github.com/ColinFinck/ntfs"),
    ("lzfse_rust (LZFSE in DMG images)", "Vin Singh Ghataore", "MIT or Apache 2.0", "https://github.com/shampoofactory/lzfse_rust"),
    ("image (image viewer and thumbnails: PNG, JPEG, GIF, WebP, BMP)", "The image-rs developers", "MIT or Apache 2.0", "https://github.com/image-rs/image"),
    ("encoding_rs (file name character sets)", "Henri Sivonen", "MIT or Apache 2.0", "https://github.com/hsivonen/encoding_rs"),
    ("RustCrypto (AES, SHA-1, SHA-2, HMAC, PBKDF2, MD5)", "RustCrypto developers", "MIT or Apache 2.0", "https://github.com/RustCrypto"),
    ("crc32fast", "Sam Rijs, Alex Crichton", "MIT or Apache 2.0", "https://github.com/srijs/rust-crc32fast"),
    ("filetime", "Alex Crichton", "MIT or Apache 2.0", "https://github.com/alexcrichton/filetime"),
    ("png", "The image-rs developers", "MIT or Apache 2.0", "https://github.com/image-rs/image-png"),
    ("time", "Jacob Pratt and contributors", "MIT or Apache 2.0", "https://github.com/time-rs/time"),
    ("log / android_logger", "The Rust Project developers, Rust Mobile", "MIT or Apache 2.0", "https://github.com/rust-lang/log"),
    ("Rust standard library", "The Rust Project developers", "MIT or Apache 2.0", "https://www.rust-lang.org"),
    ("Android platform APIs (PackageInstaller, MediaStore)", "The Android Open Source Project", "Apache 2.0", "https://source.android.com"),
];

/// A category row on the main settings page (title only, compact).
fn cat_row(ui: &mut Ui, t: &Theme, title: &str) -> bool {
    let title_translated=i18n::title(title); let title=title_translated.as_ref();
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 52.0), Sense::click());
    press(ui, &resp, r, t);
    text(ui.painter(), pos2(r.left() + 26.0, r.center().y - 11.0), title, 17.5, t.text, w - 40.0, false);
    let hit = nav_item(ui, r);
    resp.clicked() || hit.activate
}

fn sr_unused() {}

/// A precomputed click (touch or controller) with the same `.clicked()` call as a Response.
struct MultiClick(bool);
impl MultiClick {
    fn clicked(&self) -> bool {
        self.0
    }
}

fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Icon for a favorite: storage roots get their own glyph, others by folder name.
fn place_kind(path: &str, name: &str) -> icons::FolderKind {
    if path == STORAGE {
        icons::FolderKind::Home
    } else if path.starts_with("/storage/") && path.matches('/').count() == 2 && !path.starts_with("/storage/emulated") {
        icons::FolderKind::Sd
    } else {
        icons::folder_kind(name)
    }
}

fn cur_dir_of(l: &Loc) -> PathBuf {
    match l {
        Loc::Fs(p) => p.clone(),
        Loc::Arc { file, .. } => file.parent().unwrap_or(Path::new("/")).to_path_buf(),
    }
}

fn loc_title(l: &Loc) -> String {
    match l {
        Loc::Fs(p) => {
            let s = p.to_string_lossy().to_string();
            if s == STORAGE {
                "Internal Storage".into()
            } else {
                s
            }
        }
        Loc::Arc { file, inner, .. } => format!("{}{}{}", file.file_name().unwrap_or_default().to_string_lossy(), if inner.is_empty() { "" } else { "/" }, inner),
    }
}

/// Short list date, e.g. 10/31/26.
fn fmt_date_short(t: i64, tz: i64) -> String {
    let (y, m, d, _, _, _) = archive::civil_from_unix(t + tz);
    format!("{m}/{d}/{:02}", y.rem_euclid(100))
}

fn fmt_date_tz(t: i64, tz: i64, with_time: bool) -> String {
    let (y, m, d, h, mi, _) = archive::civil_from_unix(t + tz);
    if with_time {
        format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}")
    } else {
        format!("{y:04}-{m:02}-{d:02}")
    }
}

/// Draws one file list (used for each pane). Returns taps and scroll metrics.
fn draw_list(ui: &mut Ui, rect: Rect, t: &Theme, d: &ListDraw, id: &str) -> ListOut {
    let mut out = ListOut { offset: d.prev_offset, view_h: d.prev_view_h, cols: 1, ..Default::default() };
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(id));
    let ui = &mut child;
    ui.set_clip_rect(rect);
    let mut r = rect;
    if let Some((title, active)) = &d.header {
        let hr = Rect::from_min_size(r.min, vec2(r.width(), 30.0));
        let resp = ui.interact(hr, Id::new((id, "hdr")), Sense::click());
        let p = ui.painter();
        p.rect_filled(hr, 0.0, if *active { t.select } else { t.bar.gamma_multiply(0.6) });
        if *active {
            p.rect_filled(Rect::from_min_max(pos2(hr.left(), hr.bottom() - 2.5), hr.max), 0.0, t.accent);
        }
        text_tail(p, pos2(hr.left() + 10.0, hr.center().y - 8.0), title, 13.5, if *active { t.text } else { t.sub }, hr.width() - 20.0);
        out.header_clicked = resp.clicked();
        r.min.y += 30.0;
    }
    if let Some(name) = d.loading {
        spinner(ui, r.center() - vec2(0.0, 20.0), 20.0, t.accent);
        ui.painter().text(r.center() + vec2(0.0, 20.0), Align2::CENTER_CENTER, format!("Reading {name}…"), FontId::proportional(15.0), t.sub);
        return out;
    }
    if let Some(e) = d.list_error {
        ui.painter().text(r.center(), Align2::CENTER_CENTER, e, FontId::proportional(15.0), t.sub);
    }
    if d.items.iter().all(|i| i.up) && d.list_error.is_none() && !d.key.contains("?search") {
        ui.painter().text(r.center(), Align2::CENTER_CENTER, i18n::tr("This folder is empty"), FontId::proportional(15.0), t.sub);
    }
    if d.s.background > 0 {
        if let Some((id, _)) = BACKGROUND_TEX.lock().unwrap().as_ref() {
            ui.painter().image(*id, r, Rect::from_min_max(pos2(0.,0.),pos2(1.,1.)), Color32::WHITE.gamma_multiply(if d.s.background == 1 { 0.25 } else { 1.0 }));
        }
    }
    let fs = d.s.fs();
    let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt((id, "list")));
    let ui = &mut lui;
    let spacing = ui.spacing().item_spacing.y;
    let grid = d.s.view == 2;
    let cols = if grid { ((r.width() - 8.0) / 92.0).floor().max(3.0) as usize } else { 1 };
    let cw = (r.width() - 8.0) / cols as f32;
    let row_h = (if grid { cw + 18.0 * fs } else if d.s.view == 1 { 40.0 * fs } else { 50.0 * fs }) * [0.85, 1.0, 1.25][d.s.item_size as usize];
    let step = row_h + spacing;
    out.cols = cols;
    out.page = ((d.prev_view_h / step).floor() as usize).max(1) * cols;
    let mut sa = egui::ScrollArea::vertical().id_salt(&d.key).auto_shrink(false);
    if let Some(k) = d.ensure {
        let row = (k / cols) as f32;
        let top = row * step;
        let vh = if d.prev_view_h > 0.0 { d.prev_view_h } else { r.height() };
        let mut off = d.prev_offset;
        if d.center {
            off = top + row_h / 2.0 - vh / 2.0;
        } else if top < off {
            off = top;
        } else if top + row_h > off + vh {
            off = top + row_h - vh;
        }
        sa = sa.vertical_scroll_offset(off.max(0.0));
    }
    let rows = d.items.len().div_ceil(cols);
    let res = sa.show_rows(ui, row_h, rows, |ui, range| {
        for row in range {
            if grid {
                let (rr, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
                for c in 0..cols {
                    let k = row * cols + c;
                    let Some(it) = d.items.get(k) else { break };
                    let cell = Rect::from_min_size(pos2(rr.left() + 4.0 + c as f32 * cw, rr.top()), vec2(cw, row_h)).shrink(2.0);
                    let resp = ui.interact(cell, Id::new((id, "g", &d.key, k)), Sense::click());
                    paint_cell_d(ui, cell, it, &resp, t, fs, d, d.cursor == Some(k), d.sel.contains(d.selection_keys.map_or(&it.name, |keys| &keys[k])));
                    if !it.is_dir && !it.up && d.dir.is_some(){let icon=Rect::from_center_size(pos2(cell.center().x,cell.top()+cw*0.4),vec2(40.0,40.0));if ui.interact(icon,Id::new((id,"drag",k)),Sense::drag()).drag_started(){out.drag=Some(k);}}
                    note_apk(d, it, &mut out);
                    let icon_hold=!it.is_dir && !it.up && d.dir.is_some() && ui.input(|i|i.pointer.press_origin().map(|p|Rect::from_center_size(pos2(cell.center().x,cell.top()+cw*0.4),vec2(40.0,40.0)).contains(p)).unwrap_or(false));
                    if (resp.long_touched() && !icon_hold) || resp.secondary_clicked() {
                        out.long = Some(k);
                    } else if resp.clicked() {
                        out.tapped = Some(k);
                    }
                }
            } else {
                let k = row;
                let it = &d.items[k];
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                paint_row_d(ui, rect, it, &resp, t, fs, d, d.cursor == Some(k), d.sel.contains(d.selection_keys.map_or(&it.name, |keys| &keys[k])));
                if !it.is_dir && !it.up && d.dir.is_some(){let icon=Rect::from_min_size(rect.min,vec2(50.0*fs,rect.height()));if ui.interact(icon,Id::new((id,"drag",k)),Sense::drag()).drag_started(){out.drag=Some(k);}}
                note_apk(d, it, &mut out);
                let icon_hold=!it.is_dir && !it.up && d.dir.is_some() && ui.input(|i|i.pointer.press_origin().map(|p|Rect::from_min_size(rect.min,vec2(50.0*fs,rect.height())).contains(p)).unwrap_or(false));
                if (resp.long_touched() && !icon_hold) || resp.secondary_clicked() {
                    out.long = Some(k);
                } else if resp.clicked() {
                    out.tapped = Some(k);
                }
            }
        }
        ui.add_space(80.0);
    });
    out.offset = res.state.offset().y;
    out.view_h = res.inner_rect.height();
    out
}

fn apk_path(d: &ListDraw, it: &Item) -> Option<String> {
    if !d.s.apk_icons || it.icon != FileIcon::Apk || !(ext_of(&it.name)=="apk" || bundle::is_bundle(&it.name)) {
        return None;
    }
    d.dir.as_ref().map(|dir| dir.join(&it.name).to_string_lossy().to_string())
}

fn note_apk(d: &ListDraw, it: &Item, out: &mut ListOut) {
    if let Some(p) = apk_path(d, it) {
        if !d.apk.contains_key(&p) {
            out.need_apk.push(p);
        }
    }
    if let Some(p) = thumb_path(d, it) {
        if !d.thumbs.contains_key(&p) {
            out.need_thumb.push(p);
        }
    }
}

fn thumb_path(d: &ListDraw, it: &Item) -> Option<String> {
    let enabled = match it.icon { FileIcon::Pdf => d.s.pdf_thumbs, FileIcon::Audio => d.s.album_art, FileIcon::Video => d.s.video_thumbs, _ => d.s.thumbs && viewers::is_image(&it.name) };
    if !enabled || it.is_dir {
        return None;
    }
    if let Some(dir) = &d.dir { return Some(dir.join(&it.name).to_string_lossy().to_string()); }
    let arc = d.archive?;
    if !d.s.archive_thumbs || it.size > 10 << 20 || std::fs::metadata(&arc.file).map(|m| m.len() > 128 << 20).unwrap_or(true) { return None; }
    let name = if d.archive_inner.is_empty() { it.name.clone() } else { format!("{}/{}",d.archive_inner,it.name) };
    let inner = arc.entries.iter().find(|e| !e.is_dir && e.path == name)?;
    Some(format!("arc\0{}\0{}\0{}",arc.file.display(),inner.path,arc.pwd))
}

/// File icon, using the app's own icon for APK files once it has been read.
fn item_icon(p: &egui::Painter, ir: Rect, it: &Item, d: &ListDraw, t: &Theme) {
    if let Some(m) = apk_path(d, it).and_then(|path| d.apk.get(&path)) {
        if let Some(tex) = &m.tex {
            p.image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            return;
        }
    }
    if let Some(Some(tex)) = thumb_path(d, it).and_then(|path| d.thumbs.get(&path)) {
        let sz = tex.size_vec2();
        let k = if d.s.square_thumbs { (ir.width() / sz.x).max(ir.height() / sz.y) } else { (ir.width() / sz.x).min(ir.height() / sz.y) };
        let r = Rect::from_center_size(ir.center(), sz * k);
        p.rect_filled(r.expand(1.0), 2.0, Color32::from_black_alpha(60));
        p.with_clip_rect(ir).image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        return;
    }
    icons::VECTOR_ONLY.store(d.s.icon_style == 1, Ordering::Relaxed);
    icons::file_icon(p, ir, it.icon, it.name.rsplit('/').next().unwrap_or(&it.name), t.folder, t.dark);
}

fn focus_ring(p: &egui::Painter, r: Rect) {
    focus_fill(p, r);
}

/// Controller focus: a plain gray highlight, no border.
fn focus_fill(p: &egui::Painter, r: Rect) {
    p.rect_filled(r, 0.0, Color32::from_gray(128).gamma_multiply(0.28));
}

fn paint_row_d(ui: &Ui, rect: Rect, it: &Item, resp: &egui::Response, t: &Theme, fs: f32, d: &ListDraw, focused: bool, selected: bool) {
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 0.0, t.accent.gamma_multiply(0.38));
    }
    press(ui, resp, rect, t);
    let compact = d.s.view == 1;
    let isz = if compact { 30.0 } else { 44.0 } * fs;
    let ir = Rect::from_center_size(pos2(rect.left() + 5.0 + isz / 2.0, rect.center().y), vec2(isz, isz));
    item_icon(p, ir, it, d, t);

    let tx = rect.left() + if compact { 44.0 } else { 58.0 } * fs;
    let tw = rect.right() - tx - 8.0;
    if let Some(sub) = &it.sub {
        let base = it.name.rsplit('/').next().unwrap_or(&it.name);
        let g = layout(p, base, 15.0 * fs, t.text, tw, 1);
        let h1 = g.size().y;
        let top = rect.center().y - (h1 + 17.0 * fs) / 2.0;
        p.galley(pos2(tx, top), g, t.text);
        let right = if it.is_dir { String::new() } else { size_short(it.size) };
        let rw = if right.is_empty() { 0.0 } else { 72.0 * fs };
        text_tail(p, pos2(tx, top + h1 + 2.0), sub, 12.0 * fs, t.sub, tw - rw);
        p.text(pos2(rect.right() - 8.0, top + h1 + 2.0), Align2::RIGHT_TOP, &right, FontId::proportional(12.0 * fs), t.sub);
        p.line_segment([pos2(tx, rect.bottom() - 0.5), pos2(rect.right(), rect.bottom() - 0.5)], Stroke::new(0.6, t.divider));
        if focused {
            focus_ring(p, rect);
        }
        return;
    }
    let date = if d.s.show_date && !it.is_dir { it.mtime.map(|m| if d.s.show_time { fmt_date_tz(m, d.tz, true) } else { fmt_date_short(m, d.tz) }).unwrap_or_default() } else { String::new() };
    let size = if it.up {
        String::new()
    } else if it.is_dir {
        match it.size {
            u64::MAX => String::new(),
            0 => "Empty".to_string(),
            1 => "1 item".to_string(),
            n => format!("{n} items"),
        }
    } else if d.s.show_size {
        let v = apk_path(d, it).and_then(|p| d.apk.get(&p)).map(|m| m.version.clone()).unwrap_or_default();
        if v.is_empty() {
            size_short(it.size)
        } else {
            format!("{}  •  {}", size_short(it.size), v)
        }
    } else {
        String::new()
    };
    if compact {
        let info_w = if date.is_empty() && size.is_empty() { 0.0 } else { 118.0 * fs };
        let g = layout(p, &it.name, 15.0 * fs, t.text, tw - info_w - 6.0, 2);
        p.galley(pos2(tx, rect.center().y - g.size().y / 2.0), g, t.text);
        if info_w > 0.0 {
            let x = rect.right() - 8.0;
            p.text(pos2(x, rect.center().y - 8.0 * fs), Align2::RIGHT_CENTER, &date, FontId::proportional(11.5 * fs), t.sub);
            p.text(pos2(x, rect.center().y + 8.0 * fs), Align2::RIGHT_CENTER, &size, FontId::proportional(11.5 * fs), t.sub);
        }
    } else {
        let g = layout(p, &it.name, 16.0 * fs, t.text, tw, 1);
        let h1 = g.size().y;
        let top = rect.center().y - (h1 + 16.0 * fs) / 2.0;
        p.galley(pos2(tx, top), g, t.text);
        let y2 = top + h1 + 1.0;
        p.text(pos2(tx, y2), Align2::LEFT_TOP, &size, FontId::proportional(11.5 * fs), t.sub);
        p.text(pos2(rect.right() - 9.0, y2), Align2::RIGHT_TOP, &date, FontId::proportional(11.5 * fs), t.sub);
    }
    if focused {
        focus_ring(p, rect);
    }
}

fn paint_cell_d(ui: &Ui, cell: Rect, it: &Item, resp: &egui::Response, t: &Theme, fs: f32, d: &ListDraw, focused: bool, selected: bool) {
    let p = ui.painter();
    if selected {
        p.rect_filled(cell, 4.0, t.accent.gamma_multiply(0.38));
    }
    if resp.is_pointer_button_down_on() {
        p.rect_filled(cell, 4.0, if t.dark { Color32::from_white_alpha(16) } else { Color32::from_black_alpha(14) });
    }
    let isz = (cell.width() * 0.62).min(64.0);
    let ir = Rect::from_center_size(pos2(cell.center().x, cell.top() + 6.0 + isz / 2.0), vec2(isz, isz));
    item_icon(p, ir, it, d, t);

    let mut job = LayoutJob::single_section(it.name.rsplit('/').next().unwrap_or(&it.name).to_string(), TextFormat { font_id: FontId::proportional(12.5 * fs), color: t.text, ..Default::default() });
    job.wrap.max_width = cell.width() - 4.0;
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    job.halign = egui::Align::Center;
    let g = p.layout_job(job);
    p.galley(pos2(cell.center().x, ir.bottom() + 4.0), g, t.text);
    if focused {
        focus_ring(p, cell);
    }
}

fn section(ui: &mut Ui, title: &str, t: &Theme) {
    let title_translated=i18n::title(title); let title=title_translated.as_ref();
    ui.add_space(16.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    text(ui.painter(), pos2(r.left() + 16.0, r.top()), title, 14.0, t.accent, r.width() - 32.0, true);
    ui.add_space(2.0);
}

/// A settings row drawn greyed out when `dim` (still focusable).
fn pref_dim(ui: &mut Ui, t: &Theme, title: &str, sub: &str, dim: bool) -> bool {
    let title_translated=i18n::title(title); let title=title_translated.as_ref();
    let sub_translated=i18n::tr(sub); let sub=sub_translated.as_ref();
    if !dim {
        return pref(ui, t, title, sub, None);
    }
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 62.0), Sense::click());
    let p = ui.painter();
    text(p, pos2(r.left() + 20.0, r.top() + 12.0), title, 17.0, t.sub.gamma_multiply(0.6), w - 40.0, false);
    text(p, pos2(r.left() + 20.0, r.top() + 35.0), sub, 13.5, t.sub.gamma_multiply(0.5), w - 40.0, false);
    let hit = nav_item(ui, r);
    resp.clicked() || hit.activate
}

fn pref(ui: &mut Ui, t: &Theme, title: &str, sub: &str, sw: Option<bool>) -> bool {
    let title_translated=i18n::title(title); let title=title_translated.as_ref();
    let sub_translated=i18n::tr(sub); let sub=sub_translated.as_ref();
    let w = ui.available_width();
    let rp = if sw.is_some() { 70.0 } else { 16.0 };
    let p = ui.painter().clone();
    let gs = layout(&p, sub, 13.5, t.sub, w - 16.0 - rp, 4);
    let h = (14.0 + 22.0 + gs.size().y + 14.0).max(62.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    press(ui, &resp, r, t);
    text(&p, pos2(r.left() + 20.0, r.top() + 12.0), title, 17.0, t.text, w - 20.0 - rp, false);
    p.galley(pos2(r.left() + 20.0, r.top() + 35.0), gs, t.sub);
    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, t.divider));
    if let Some(on) = sw {
        switch(&p, pos2(r.right() - 36.0, r.center().y), on, t);
    }
    let hit = nav_item(ui, r);
    resp.clicked() || hit.activate
}

/// Desktop preview helpers (not used on Android).
#[cfg(not(target_os = "android"))]
pub mod preview {
    use super::*;
    pub fn set(app: &mut ArcBox, state: &str, root: &Path) {
        if let Ok(v)=std::env::var("ARCHBOX_BAR_COLOR") {app.s.bar_color=v.parse::<u8>().unwrap_or(0).min(BAR_NAMES.len() as u8-1);}
        if let Ok(v)=std::env::var("ARCHBOX_TOOLBAR_EDGE") {app.s.toolbar_edge=v.parse::<u8>().unwrap_or(1).min(3);}
        if let Ok(v)=std::env::var("ARCHBOX_STORAGE_EDGE") {app.s.storage_edge=v.parse::<u8>().unwrap_or(2).min(3);}
        if state.contains("collapsed"){app.s.collapse_places=true;}
        app.loc = Loc::Fs(root.to_path_buf());
        app.s.favorites = vec![root.join("Download").to_string_lossy().to_string()];
        if state.contains("light") {
            app.s.theme = 1;
        }
        if state.contains("black") {
            app.s.theme = 2;
        }
        if state.contains("compact") {
            app.s.view = 1;
        }
        if state.contains("grid") {
            app.s.view = 2;
        }
        app.refresh();
        if state.contains("settings") {
            app.screen = Screen::Settings;
            if let Some(d) = state.chars().find(|c| c.is_ascii_digit()) {
                app.settings_page = d as u8 - b'0';
            }
        }
        if state.contains("imgview") {
            app.open_image(root.join("sunset.png"));
        }
        if state.contains("textview") {
            app.open_text(root.join("notes.txt"), false);
        }
        if state.contains("tapapk") {
            app.simple_sheet("app-release.apk".into());
        }
        if state.contains("sheet") {
            app.sheet_for(vec!["Photos 2025.zip".into()]);
        }
        if state.contains("multi") {
            app.multi = true;
            app.sel = ["Documents".to_string(), "notes.txt".to_string()].into_iter().collect();
        }
        if state.contains("compress") {
            let d = app.compress_dlg(vec![root.join("Documents")]);
            app.dialog = Dialog::Compress(Box::new(d));
        }
        if state.contains("extract") {
            let p = root.join("Photos 2025.zip");
            let d = app.extract_dlg(p, Kind::Zip, None, String::new());
            app.dialog = Dialog::Extract(Box::new(d));
        }
        if state.contains("nav") {
            // press the title drop-down in the bottom bar
            nav_set_active(true);
            app.focus_bar = true;
            app.bar_idx = 1;
            app.bar_act = true;
        }
        if state.contains("tools") {
            app.dialog = Dialog::Menu { anchor: pos2(320.0, 52.0), acts: vec![(Act::NewFolder, true), (Act::NewFile, true), (Act::NewArchive, true), (Act::Paste, false), (Act::SelectAll, true)], nav: vec![] };
        }
        if state.contains("search") {
            app.open_search();
            if let Some(se) = &mut app.search {
                se.text = "img".into();
                se.chips = 1 << 6;
                se.focus = false;
                se.last_edit = Instant::now() - Duration::from_secs(2);
            }
        }
        if state.contains("viewmenu") {
            app.dialog = Dialog::ViewBox;
        }
        if state.contains("apksheet") {
            app.layout_two = true;
            app.ensure_other();
            app.sheet_for(vec!["app-release.apk".into()]);
        }
        if state.contains("foldersheet") {
            app.layout_two = true;
            app.ensure_other();
            app.sheet_for(vec!["Music".into()]);
        }
        if state.contains("pad") {
            nav_set_active(true);
            app.cursor = 3;
            app.scroll_pending = true;
        }
        if state.contains("padside") {
            app.focus_side = true;
            app.side_cursor = 1;
        }
        if state.contains("right") {
            app.layout_two = true;
            app.ensure_other();
            app.swap_panes();
            let p = root.join("Download");
            app.navigate(Loc::Fs(p));
        }
        if state.contains("progress") {
            let prog = Arc::new(Progress::default());
            prog.total.store(100, Ordering::Relaxed);
            prog.done.store(42, Ordering::Relaxed);
            prog.set_name("Photos 2025/IMG_20250614_183022.jpg");
            app.running = Some(Running { title: "Extracting".into(), caption: "Extracting:".into(), prog, hidden: false, keep_on: false });
        }
        if state.contains("info") {
            app.show_info("Photos 2025.zip".into());
        }
        if state.contains("perm") {
            app.perm_ok = false;
            app.perm_checked = Instant::now() + Duration::from_secs(3600);
        }
        if state.contains("inarc") {
            let p = root.join("Photos 2025.zip");
            app.open_archive(p, Kind::Zip, String::new(), String::new());
        }
        if state.contains("inrar") {
            let p = root.join("Project files.rar");
            app.open_archive(p, Kind::Rar, String::new(), "docs/sub".into());
        }
        if state.contains("rarsheet") {
            app.sheet_for(vec!["Project files.rar".into()]);
        }
    }
    pub fn ready(app: &ArcBox) -> bool {
        app.loading.is_none()
    }
    pub fn tick(app: &mut ArcBox) {
        app.poll();
        // ARCHBOX_HOLD_TEST=1: hold A (with Android-style auto-repeat presses) for 1.3 s
        if std::env::var("ARCHBOX_HOLD_TEST").is_ok() {
            static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
            let t0 = *START.get_or_init(Instant::now);
            if t0.elapsed() < Duration::from_millis(1300) {
                let mut raw = egui::RawInput::default();
                raw.events.push(egui::Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() });
                let ctx = app.ctx.clone();
                eframe::App::raw_input_hook(app, &ctx, &mut raw);
                nav_set_active(true);
                std::thread::sleep(Duration::from_millis(40));
            }
        }
    }
}

#[cfg(test)]
mod icon_tests {
    #[test]
    fn apk_icon_fallback() {
        let Ok(p) = std::env::var("APK_ICON_TEST") else { return };
        let v = super::apk_icon_from_zip(std::path::Path::new(&p), 96).expect("no icon found");
        assert_eq!(v.len(), 96 * 96 * 4);
        assert!(v.chunks(4).any(|c| c[3] > 0));
    }
}

fn color_order(title:&str,names:&[&str])->Vec<usize>{
    let mut order:Vec<usize>=(0..names.len()).collect();
    order.sort_by_key(|&i|{
        if matches!(names[i],"Default"|"Original"|"Theme default"){return (0,0,i);}
        let color=if title=="Color theme"{let t=Theme::new(i as u8);((t.bg.r() as u32)<<16)|((t.bg.g() as u32)<<8)|t.bg.b() as u32}
        else if names == BAR_NAMES.as_slice(){BAR_VALUES[i]}
        else {COLOR_NAMES.iter().position(|n|*n==names[i]).map(|k|COLOR_VALUES[k]).unwrap_or(0)};
        let luminance=299*((color>>16)&255)+587*((color>>8)&255)+114*(color&255);(1,luminance,i)
    });order
}

fn color_pref(ui: &mut Ui, t: &Theme, title: &str, names: &[&str], current: usize, kind: Option<FileIcon>) -> Option<usize> {
    let order=color_order(title,names);let position=order.iter().position(|i|*i==current).unwrap_or(0);
    let title_translated=i18n::title(title); let title=title_translated.as_ref();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
    let ir = Rect::from_min_size(r.min + vec2(12.0, 12.0), vec2(40.0,40.0));
    if title == i18n::title("Storage icon color").as_ref() {icons::device_storage(ui.painter(),ir);}
    else if title == i18n::title("Android folder icon color").as_ref() { icons::provider_storage(ui.painter(), ir); }
    else if title==i18n::title("SD Card icon color").as_ref(){icons::sd_card(ui.painter(),ir);}
    else if let Some(kind) = kind { icons::file_icon(ui.painter(), ir, kind, "icon.zip", t.folder, t.dark); }
    else { icons::view(ui.painter(), ir.center(), 30.0, t.accent); }
    text(ui.painter(), r.min + vec2(64.0, 10.0), title, 17.0, t.text, r.width()-80.0, false);
    text(ui.painter(), r.min + vec2(64.0, 35.0), i18n::title(names[current]).as_ref(), 14.0, t.sub, r.width()-80.0, false);
    let hit = nav_item(ui, r);
    if hit.lr != 0 { Some(order[(position as i32+hit.lr.signum() as i32).rem_euclid(order.len() as i32) as usize]) }
    else if resp.clicked() || hit.activate { Some(order[(position+1)%order.len()]) } else { None }
}

// Normalize visible file artwork to the ZIP PNG footprint, ignoring detached edge specks.
fn drive_capacity(bytes:u64)->String{format!("{:.2} GiB",bytes as f64/1_073_741_824.0)}

fn normalize_file_icon(image:&image::DynamicImage)->image::RgbaImage {
    let sample=image.thumbnail(256,256).to_rgba8();
    let (w,h)=sample.dimensions();
    let mut seen=vec![false;(w*h) as usize];let mut largest=Vec::new();
    for y in 0..h {for x in 0..w {
        let index=(y*w+x) as usize;
        if seen[index] || sample.get_pixel(x,y)[3]<240 {continue;}
        let mut component=Vec::new();let mut stack=vec![(x,y)];seen[index]=true;
        while let Some((x,y))=stack.pop(){
            component.push((x,y));
            for (nx,ny) in [(x.wrapping_sub(1),y),(x+1,y),(x,y.wrapping_sub(1)),(x,y+1)] {
                if nx>=w || ny>=h {continue;}
                let index=(ny*w+nx) as usize;
                if !seen[index] && sample.get_pixel(nx,ny)[3]>=240 {seen[index]=true;stack.push((nx,ny));}
            }
        }
        if component.len()>largest.len(){largest=component;}
    }}
    let (left,top,right,bottom)=if largest.is_empty(){(0,0,w,h)}else{
        (largest.iter().map(|p|p.0).min().unwrap(),largest.iter().map(|p|p.1).min().unwrap(),largest.iter().map(|p|p.0).max().unwrap()+1,largest.iter().map(|p|p.1).max().unwrap()+1)
    };
    let cropped=image::imageops::crop_imm(&sample,left,top,right-left,bottom-top).to_image();
    let resized=image::imageops::resize(&cropped,98,127,image::imageops::FilterType::Lanczos3);
    let mut canvas=image::RgbaImage::new(128,128);
    image::imageops::overlay(&mut canvas,&resized,15,0);
    canvas
}

fn size_pref(ui:&mut Ui,t:&Theme,title:&str,value:&mut u8,range:std::ops::RangeInclusive<u8>,suffix:&str)->bool{
    let (r,_)=ui.allocate_exact_size(vec2(ui.available_width(),86.0),Sense::hover());
    text(ui.painter(),r.min+vec2(20.0,10.0),i18n::title(title).as_ref(),17.0,t.text,r.width()-40.0,false);
    let mut changed=false;
    ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_max(r.min+vec2(24.0,38.0),r.max-vec2(24.0,6.0))),|ui|{
        ui.spacing_mut().slider_width=(r.width()-140.0).max(60.0);
        changed=ui.add(egui::Slider::new(value,range.clone()).suffix(suffix)).changed();
    });
    let hit=nav_item(ui,r);if hit.lr!=0{let next=(*value as i32+hit.lr.signum()).clamp(*range.start() as i32,*range.end() as i32) as u8;changed|=next!=*value;*value=next;}
    changed
}

static BACKGROUND_TEX: std::sync::Mutex<Option<(egui::TextureId, Vec2)>> = std::sync::Mutex::new(None);
fn value_pref(ui: &mut Ui, t: &Theme, title: &str, names: &[&str], current: usize) -> Option<usize> {
    let title_translated=i18n::title(title); let title=title_translated.as_ref();
    let current = current.min(names.len()-1);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
    press(ui, &resp, r, t);
    text(ui.painter(), r.min + vec2(20.0, 10.0), title, 17.0, t.text, r.width()-40.0, false);
    text(ui.painter(), r.min + vec2(20.0, 35.0), i18n::title(names[current]).as_ref(), 14.0, t.sub, r.width()-40.0, false);
    let hit = nav_item(ui, r);
    if hit.lr != 0 { Some((current as i32 + hit.lr.signum() as i32).rem_euclid(names.len() as i32) as usize) }
    else if resp.clicked() || hit.activate { Some((current+1)%names.len()) } else { None }
}

#[cfg(test)]
mod update_regressions {
    use super::*;
    #[test]
    fn settings_persist_new_features() {
        let mut s = Settings::default();
        s.toolbar_edge=3; s.storage_edge=0;s.collapse_places=true;s.bindings.swap(4,6);
        s.language=34;
        s.pdf_thumbs = true; s.video_thumbs = true; s.album_art = false; s.apk_icons = false;
        s.archive_thumbs = true; s.square_thumbs = true; s.show_time = true;
        s.root_data = true; s.root_type = 1; s.shizuku_dex = "/private/rish_shizuku.dex".into();
        s.method_7z = 1; s.parallelism = 4; s.combine_pipe = false; s.force_levels = true;
        s.background = 1; s.background_path = "/private/my wallpaper.png".into(); s.item_size = 2;
        s.file_colors = [0,1,2,3,4,3]; s.file_icons[0] = "/private/pdf.png".into();
        let out = Settings::parse(&s.encode());
        assert_eq!(out.encode(), s.encode());
        assert_eq!(Settings::parse("parallelism=250\nitem_size=255\nfolder_color=99").parallelism, 16);
        Settings::default().apply_globals();
    }
    #[test]
    fn docked_panels_and_controller_routes() {
        let pads=[Pad::Up,Pad::Down,Pad::Left,Pad::Right];
        for toolbar in 0..4u8 {for storage in 0..4u8 {
            let ctx=egui::Context::default();let mut app=ArcBox::new(&ctx);
            app.s.toolbar_edge=toolbar;app.s.storage_edge=storage;app.s.two_panes=false;
            app.screen=Screen::Browser;app.items.clear();app.layout_side=true;
            app.on_pad(pads[storage as usize]);assert!(app.focus_side,"storage {storage}");
            app.on_pad(pads[(storage^1) as usize]);assert!(!app.focus_side);
            app.layout_side=false;
            app.on_pad(pads[toolbar as usize]);assert!(app.focus_bar,"toolbar {toolbar}");
            app.on_pad(pads[(toolbar^1) as usize]);assert!(!app.focus_bar);
            let input=egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(1000.0,600.0))),..Default::default()};
            let mut output=ctx.run_ui(input,|ui|{app.browser(ui,&themed(&app.s.clone()));});
            output.textures_delta.clear();
            assert!(app.bar_rect.is_positive());
            if toolbar<2 {assert!(app.bar_rect.width()>app.bar_rect.height());}else{assert!(app.bar_rect.height()>app.bar_rect.width());}
            let pop=app.pop_geom(&ctx,"test","test",100.0,230.0,200.0,false);
            assert!(ctx.content_rect().contains_rect(Rect::from_min_size(pop.pos,vec2(230.0,pop.h))));
        }}
        Settings::default().apply_globals();
    }
    #[test]
    fn settings_back_mapping_editor_and_top_toolbar() {
        use eframe::App;
        let ctx=egui::Context::default();let mut app=ArcBox::new(&ctx);
        app.screen=Screen::Settings;app.settings_page=0;app.focus_bar=true;
        app.handle_back();assert!(app.screen==Screen::Browser);
        app.screen=Screen::Settings;app.dialog=Dialog::None;
        let mut input=egui::RawInput::default();input.events.push(egui::Event::Key{key:Key::Enter,physical_key:None,pressed:true,repeat:false,modifiers:egui::Modifiers::NONE});
        app.raw_input_hook(&ctx,&mut input);assert!(app.a_down.is_none());assert_eq!(app.pads.pop(),Some(Pad::A));
        app.keys_seen.clear();app.s.bindings.swap(4,6);app.raw_input_hook(&ctx,&mut input); // consumed input has no repeated action
        let mut input=egui::RawInput::default();input.events.push(egui::Event::Key{key:Key::Enter,physical_key:None,pressed:true,repeat:false,modifiers:egui::Modifiers::NONE});
        app.raw_input_hook(&ctx,&mut input);assert_eq!(app.pads.pop(),Some(Pad::X));
        app.screen=Screen::Browser;app.s.toolbar_edge=0;app.s.storage_edge=0;app.focus_side=true;app.focus_bar=false;
        app.on_pad(Pad::Up);assert!(app.focus_bar);assert!(!app.focus_side);
        app.screen=Screen::Viewer;app.viewer=Some(Viewer::Text{path:PathBuf::from("test.txt"),text:"hello".into(),orig:"hello".into(),read_only:false,note:String::new(),discard_armed:false});app.dialog=Dialog::None;
        app.viewer_pad(Pad::A);assert!(app.editor_focus);app.viewer_pad(Pad::SRight);assert_eq!(app.editor_moves,vec![Pad::SRight]);
        for edge in 0..4 {app.screen=Screen::Settings;app.settings_page=0;app.s.toolbar_edge=edge;
            let mut output=ctx.run_ui(egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(1000.0,600.0))),..Default::default()},|ui|app.settings_screen(ui,&themed(&app.s.clone())));output.textures_delta.clear();
            assert_eq!(app.bar_rect.width()>app.bar_rect.height(),edge<2);
        }
        Settings::default().apply_globals();
    }
    #[test]
    fn release_defaults_import_left_stick_exit_and_popup_reopening(){
        let defaults=Settings::default();assert!(!defaults.app_backups);assert_eq!(defaults.arc_dir,"/storage/emulated/0/archives");assert_eq!(defaults.bindings.len(),24);
        let old=(0..20).map(|n|if n==4 {"20".to_owned()}else{n.to_string()}).collect::<Vec<_>>().join(",");let restored=Settings::parse(&format!("bindings={old}"));assert_eq!(restored.bindings[4],24);assert_eq!(&restored.bindings[20..],&[20,21,22,23]);
        assert_eq!(pad_for(Key::F13),Some(Pad::LUp));assert_eq!(pad_for(Key::F15),Some(Pad::LLeft));
        let path=backup_settings(&defaults,&std::env::temp_dir().join("archbox-release-settings")).unwrap();let mut changed=defaults.clone();changed.theme=1;assert_eq!(restore_settings(&path,&changed).unwrap().encode(),defaults.encode());
        let bad=path.with_extension("invalid");std::fs::write(&bad,"theme=1").unwrap();assert!(restore_settings(&bad,&defaults).is_err());
        let ctx=egui::Context::default();let mut app=ArcBox::new(&ctx);app.s=defaults;app.screen=Screen::Browser;app.dialog=Dialog::None;app.loc=Loc::Fs(PathBuf::from(&app.s.home));app.focus_bar=false;app.focus_side=false;app.search=None;
        platform::FINISHED.store(false,Ordering::Relaxed);app.on_pad(Pad::Back);assert!(app.back_armed.is_some());app.focus_bar=true;app.on_pad(Pad::Back);assert!(platform::FINISHED.load(Ordering::Relaxed));
        for edge in 0..4 {app.s.toolbar_edge=edge;app.screen=Screen::Browser;
            let input=egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(900.0,540.0))),..Default::default()};
            let mut output=ctx.run_ui(input,|ui|{app.browser(ui,&themed(&app.s.clone()));});output.textures_delta.clear();
            for _ in 0..3 {app.pop_anim.0.clear();let pop=app.pop_geom(&ctx,"reopen","menu",60.0,230.0,220.0,false);assert!(pop.clip.contains_rect(Rect::from_min_size(pop.pos,vec2(230.0,pop.h))));assert_eq!(ctx.layer_transform_to_global(egui::LayerId::new(egui::Order::Foreground,Id::new("menu"))).unwrap_or(egui::emath::TSTransform::IDENTITY),egui::emath::TSTransform::IDENTITY);}
        }
        Settings::default().apply_globals();
    }
    #[test]
    fn settings_navigation_never_exposes_toolbar_clear_color(){
        let ctx=egui::Context::default();let mut app=ArcBox::new(&ctx);app.s.theme=3;app.s.bar_color=0;app.s.animations=true;
        for page in 0..8{app.screen=Screen::Settings;app.settings_page=page;let color=eframe::App::clear_color(&app,&egui::Visuals::dark());assert_eq!(color,themed(&app.s).bg.to_normalized_gamma_f32());assert_ne!(color,themed(&app.s).bar.to_normalized_gamma_f32());}
        assert!(!Settings::parse("touch_expand_places=0").touch_expand_places);assert!(Settings::default().touch_expand_places);
    }
    #[test]
    fn phone_layout_defaults_sizes_icons_and_color_order(){
        let s=Settings::default();assert_eq!((s.toolbar_edge,s.storage_edge,s.theme,s.bar_color,s.folder_color),(0,2,3,0,9));
        assert!(THEME_NAMES.contains(&"Windows"));
        let mut s=Settings::parse("place_color=4\ngeneric_icon=legacy.png");assert_eq!(s.sd_color,4);assert_eq!(s.provider_color,4);assert_eq!(s.file_icons[3],"legacy.png");
        s.sd_color=1;s.provider_color=3;s.toolbar_size=80;s.places_width=42;s.places_height=52;s.pane_split=65;s.art_icons=["zip.png".into(),"rar.png".into(),"7z.png".into(),"storage.png".into(),"sd.png".into()];
        s.storage_window_color = 12;
        s.explorer_window_color = 11;
        let out=Settings::parse(&s.encode());assert_eq!(out.encode(),s.encode());assert_ne!(out.sd_color,out.place_color);assert_eq!(out.provider_color,3);
        assert_eq!(window_theme(themed(&out), out.storage_window_color, true).side, Color32::WHITE);
        assert_eq!(window_theme(themed(&out), out.explorer_window_color, false).bg, Color32::BLACK);
        assert_eq!(Settings::parse("storage_window_color=255").storage_window_color, 12);
        s.toolbar_edge=3;s.reset_layout();assert_eq!((s.toolbar_edge,s.storage_edge,s.toolbar_size),(0,2,56));
        let order=color_order("Archive icon color",&COLOR_NAMES);assert_eq!(COLOR_NAMES[order[0]],"AMOLED black");assert_eq!(COLOR_NAMES[*order.last().unwrap()],"White");
        assert_eq!(color_order("Toolbar color",&BAR_NAMES)[0],0);
        assert_eq!(color_order("Color theme",&THEME_NAMES).len(),THEME_NAMES.len());
    }
    #[test]
    fn storage_rows_stack_at_top_and_up_from_bottom(){
        let ctx=egui::Context::default();let mut app=ArcBox::new(&ctx);app.s.two_panes=false;app.s.collapse_places=false;app.s.favorites=vec!["/one".into(),"/two".into()];
        for edge in [0,1] {app.s.storage_edge=edge;app.s.toolbar_edge=2;
            for _ in 0..2{let mut out=ctx.run_ui(egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(412.0,900.0))),..Default::default()},|ui|app.browser(ui,&themed(&app.s)));out.textures_delta.clear();}
            let rows:Vec<(usize,Rect)>=ctx.data(|d|d.get_temp(Id::new("test-place-rows"))).unwrap();assert!(rows.len()>=3);
            for pair in rows.windows(2){assert_eq!(pair[0].1.left(),pair[1].1.left());assert!(pair[0].1.top()<pair[1].1.top());}
            assert_eq!(rows[0].0,if edge==0{0}else{rows.len()-1});
            let panel=app.places_rect();
            assert!((rows[0].1.top()-panel.top()).abs()<=2.0);
            let gap = (rows.last().unwrap().1.bottom() - panel.bottom()).abs();
            assert!(gap <= 2.0, "storage edge {edge}: gap {gap}");
        }
    }
    #[test]
    fn thor_landscape_storage_shows_entire_download_row_on_both_edges() {
        for edge in [0, 1] {
            let ctx = egui::Context::default();
            let mut app = ArcBox::new(&ctx);
            app.s.two_panes = false;
            app.s.collapse_places = false;
            app.s.toolbar_edge = 0;
            app.s.storage_edge = edge;
            app.s.places_height = 30;
            app.s.favorites = vec!["/Documents".into(), format!("{STORAGE}/Download")];
            let download = app.places().len() - 1;
            for _ in 0..2 {
                let mut output = ctx.run_ui(egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(832.0, 468.0))),
                    ..Default::default()
                }, |ui| app.browser(ui, &themed(&app.s)));
                output.textures_delta.clear();
            }
            let rows: Vec<(usize, Rect)> = ctx.data(|d| d.get_temp(Id::new("test-place-rows"))).unwrap();
            let row = rows.iter().find(|(index, _)| *index == download).unwrap().1;
            let panel = app.places_rect();
            assert!(row.top() >= panel.top() && row.bottom() <= panel.bottom(), "edge {edge}: {row:?} extends beyond {panel:?}");
        }
    }
    #[test]
    fn touch_expansion_stays_open_without_opening_a_folder(){
        let ctx=egui::Context::default();let mut app=ArcBox::new(&ctx);app.s.two_panes=false;app.s.collapse_places=true;app.s.storage_edge=2;app.focus_side=false;app.focus_bar=false;app.focus_chips=false;
        let size=Rect::from_min_size(Pos2::ZERO,vec2(412.0,900.0));
        let mut out=ctx.run_ui(egui::RawInput{screen_rect:Some(size),..Default::default()},|ui|app.browser(ui,&themed(&app.s)));out.textures_delta.clear();assert!(app.places_collapsed());
        let pos=app.places_rect().left_top()+vec2(26.0,25.0);let original=match &app.loc{Loc::Fs(p)=>p.clone(),_=>PathBuf::new()};
        for pressed in [true,false]{let mut out=ctx.run_ui(egui::RawInput{screen_rect:Some(size),events:vec![egui::Event::PointerMoved(pos),egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}],..Default::default()},|ui|app.browser(ui,&themed(&app.s)));out.textures_delta.clear();}
        assert!(app.places_pinned);assert!(!app.places_collapsed());assert!(matches!(&app.loc,Loc::Fs(p) if *p==original));
    }
    #[test]
    fn shared_document_color_binary_drives_and_titles(){
        let s=Settings::parse("doc_color=4\ngeneric_color=2");assert_eq!(s.file_colors[5],s.file_colors[3]);
        assert_eq!(drive_capacity(1_011_220_000_000),"941.77 GiB");assert_eq!(drive_capacity(2_047_810_000_000),"1907.17 GiB");
        i18n::set_language(1);assert_eq!(i18n::title("Text icon color"),"Text Icon Color");assert_eq!(i18n::title("Rename: my file.txt"),"Rename: my file.txt");
    }
    #[test]
    fn file_pngs_match_zip_footprint(){
        let zip=image::load_from_memory(include_bytes!("../assets/zip_tint.png")).unwrap().to_rgba8();
        let zip_points:Vec<_>=zip.enumerate_pixels().filter(|(_,_,p)|p[3]>=240).map(|(x,y,_)|(x,y)).collect();
        assert_eq!((zip_points.iter().map(|p|p.0).min(),zip_points.iter().map(|p|p.0).max(),zip_points.iter().map(|p|p.1).max()),(Some(15),Some(112),Some(126)));
        for bytes in [include_bytes!("../assets/pdf.png").as_slice(),include_bytes!("../assets/music.png").as_slice(),include_bytes!("../assets/video.png").as_slice(),include_bytes!("../assets/document.png").as_slice(),include_bytes!("../assets/txt.png").as_slice()] {
            let normalized=normalize_file_icon(&image::load_from_memory(bytes).unwrap());assert_eq!(normalized.dimensions(),(128,128));
            let points:Vec<_>=normalized.enumerate_pixels().filter(|(_,_,p)|p[3]>=240).map(|(x,y,_)|(x,y)).collect();
            assert_eq!(points.iter().map(|p|p.0).min(),Some(15));assert_eq!(points.iter().map(|p|p.0).max(),Some(112));assert_eq!(points.iter().map(|p|p.1).min(),Some(0));assert_eq!(points.iter().map(|p|p.1).max(),Some(126));
        }
    }
    #[test]
    fn generic_text_and_office_icons_have_independent_settings(){
        assert_eq!(icons::classify("Pokemon - Soul Silver.sav",false,false),FileIcon::Other);
        assert_eq!(icons::classify("systeminfo.txt",false,false),FileIcon::Text);
        assert_eq!(icons::classify("report.docx",false,false),FileIcon::Doc);
        let mut s=Settings::default();s.file_colors=[0,1,2,3,10,3];s.file_icons[4]="text.png".into();s.file_icons[3]="document.png".into();s.file_icons[5]="document.png".into();
        let restored=Settings::parse(&s.encode());assert_eq!(restored.file_colors,s.file_colors);assert_eq!(restored.file_icons,s.file_icons);
        let legacy=Settings::parse("doc_color=4\ndoc_icon=office.png");assert_eq!(legacy.file_colors[3],4);assert_eq!(legacy.file_colors[4..],[9,4]);assert!(legacy.file_icons[4].is_empty());
        assert_ne!(include_bytes!("../assets/txt.png").as_slice(),include_bytes!("../assets/document.png").as_slice());
    }
    #[test]
    fn black_and_white_palettes_preserve_original_defaults(){
        for label in ["Black","AMOLED black","White"] {assert!(COLOR_NAMES.contains(&label));assert!(BAR_NAMES.contains(&label));assert!(THEME_NAMES.contains(&label));}
        for index in [9,10,11,12] {let mut s=Settings::default();s.folder_color=index;s.file_colors=[index;6];let restored=Settings::parse(&s.encode());assert_eq!(restored.folder_color,index);assert_eq!(restored.file_colors,[index;6]);let _=themed(&restored);}
        assert_eq!(COLOR_VALUES[10],0);assert_eq!(COLOR_VALUES[11],0xFFFFFF);
    }
    #[test]
    fn settings_toolbar_buttons_are_controller_reachable(){
        assert!(!Settings::default().collapse_places);
        let ctx=egui::Context::default();let mut app=ArcBox::new(&ctx);
        for edge in 0..4 {app.s.toolbar_edge=edge;app.screen=Screen::Settings;app.settings_page=0;app.dialog=Dialog::None;app.focus_bar=false;
            NAV.with(|n|{let mut n=n.borrow_mut();n.idx=6;n.prev=7;});
            app.on_pad(Pad::Down);assert!(app.focus_bar);assert_eq!(app.bar_idx,1);
            app.on_pad(Pad::Down);assert!(!app.focus_bar);assert_eq!(NAV.with(|n|n.borrow().idx),0);
            app.on_pad(Pad::Up);assert!(app.focus_bar);assert_eq!(app.bar_idx,0);
            app.on_pad(Pad::Up);assert!(!app.focus_bar);assert_eq!(NAV.with(|n|n.borrow().idx),6);
            app.on_pad(Pad::Down);assert!(app.focus_bar);
            app.on_pad(Pad::A);assert!(matches!(&app.dialog,Dialog::Menu{acts,..} if acts.len()==2 && acts[0].0==Act::BackupPage && acts[1].0==Act::RestoreSettings));
            app.dialog=Dialog::None;app.bar_idx=0;app.on_pad(Pad::A);assert!(app.screen==Screen::Browser);
        }
    }
    #[test]
    fn different_length_popups_do_not_reuse_a_short_clip(){
        let ctx=egui::Context::default();let mut app=ArcBox::new(&ctx);app.s.theme=2;app.s.toolbar_edge=1;app.s.animations=true;
        app.bar_rect=Rect::from_min_max(pos2(0.0,482.0),pos2(900.0,530.0));
        for count in [3,7,2,7,3,7] {
            app.dialog=Dialog::Menu{anchor:pos2(890.0,482.0),acts:if count==7 {app.tools_acts()}else{app.more_acts().into_iter().take(count).collect()},nav:vec![]};
            NAV.with(|n|{let mut n=n.borrow_mut();n.idx=0;n.moved=false;});
            for _ in 0..2 {let mut output=ctx.run_ui(egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(900.0,540.0))),..Default::default()},|ui|app.dialogs(ui.ctx(),&themed(&app.s)));output.textures_delta.clear();}
            let rows:Vec<(Rect,Rect)>=ctx.data(|d|d.get_temp(Id::new("test-menu-rows"))).unwrap();assert_eq!(rows.len(),count);
            for (row,clip) in rows {assert!(row.intersect(clip).height()>=row.height()-0.5,"clipped row: {row:?}, clip {clip:?}");}
            app.dialog=Dialog::None;
        }
    }
    #[test]
    fn drive_dropdown_is_wide_and_keeps_two_line_rows_visible(){
        let ctx=egui::Context::default();let mut app=ArcBox::new(&ctx);app.s.toolbar_edge=1;app.loc=Loc::Fs(PathBuf::from(STORAGE));app.s.favorites=vec![format!("{STORAGE}/Download"),format!("{STORAGE}/Music"),format!("{STORAGE}/Documents")];app.drive_sizes.insert(STORAGE.into(),(680_050_000_000,941_770_000_000));app.drive_sizes_at=Some(Instant::now());
        app.bar_rect=Rect::from_min_max(pos2(0.0,652.0),pos2(900.0,700.0));app.open_nav_menu(pos2(400.0,652.0));
        let mut output=ctx.run_ui(egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(900.0,700.0))),..Default::default()},|ui|app.dialogs(ui.ctx(),&themed(&app.s)));output.textures_delta.clear();
        let rows:Vec<(Rect,Rect)>=ctx.data(|d|d.get_temp(Id::new("test-menu-rows"))).unwrap();assert!(rows.len()>=4);assert_eq!(rows.iter().filter(|(r,_)|r.height()==50.0).count(),rows.len()-1);assert!(rows[0].0.width()>800.0);for(r,c)in rows{assert!(r.intersect(c).height()>=r.height()-0.5);}
    }
    #[test]
    fn held_y_toolbar_wrap_search_and_shortcuts() {
        let ctx = egui::Context::default();
        let mut app = ArcBox::new(&ctx);
        app.screen = Screen::Browser; app.focus_side = false; app.focus_bar = false;
        app.items = (0..4).map(|i| Item { name: format!("file{i}"), is_dir: false, size: 1, mtime: None, kind: None, icon: FileIcon::Other, up: false, sub: None }).collect();
        app.cursor = 0; app.y_held = true; app.on_pad(Pad::Y); app.on_pad(Pad::Down); app.on_pad(Pad::Down);
        assert_eq!(app.sel.len(), 3);
        app.y_held = false; app.on_pad(Pad::Down); assert_eq!(app.sel.len(), 3);
        app.cursor = 1; app.y_held = true; app.on_pad(Pad::Y); assert!(!app.sel.contains("file1")); app.y_held = false;
        app.focus_bar = true; app.bar_count = 7; app.bar_idx = 0;
        app.on_pad(Pad::Left); assert_eq!(app.bar_idx, 6);
        app.on_pad(Pad::Right); assert_eq!(app.bar_idx, 0);
        app.focus_bar = false; app.focus_side = true; app.loc = Loc::Fs(PathBuf::from(STORAGE)); app.open_search();
        assert!(!app.focus_chips); assert!(app.focus_bar);assert_eq!(app.bar_idx,2); assert!(!app.focus_side); assert!(app.search.as_ref().unwrap().focus);
        app.on_pad(Pad::Start); assert!(matches!(app.dialog, Dialog::Menu { .. }));
        app.screen = Screen::Browser; app.dialog = Dialog::None; app.multi = false;
        app.on_pad(Pad::Select); assert!(matches!(app.dialog, Dialog::Menu { .. }));
        assert!(!app.more_acts().iter().any(|(a,_)| *a == Act::Undo));
        let acts = app.tools_acts(); assert!(acts.iter().position(|(a,_)| *a == Act::Undo).unwrap() < acts.iter().position(|(a,_)| *a == Act::Paste).unwrap());
    }
}
const SETTINGS_BACKUP_HEADER:&str="ARCHBOX_SETTINGS_BACKUP=1\n";
fn backup_settings(settings:&Settings,dir:&Path)->Result<PathBuf,String>{
    use std::io::Write;
    std::fs::create_dir_all(dir).map_err(|e|e.to_string())?;
    let dest=archive::unique_path(&dir.join("ArchComp-settings.archbox-settings"));
    let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(&dest).map_err(|e|e.to_string())?;
    let body=format!("{SETTINGS_BACKUP_HEADER}{}",settings.encode());
    if let Err(e)=f.write_all(body.as_bytes()).and_then(|_|f.sync_all()){drop(f);let _=std::fs::remove_file(&dest);return Err(e.to_string());}
    Ok(dest)
}
fn restore_settings(path:&Path,current:&Settings)->Result<Settings,String>{
    let meta=std::fs::metadata(path).map_err(|e|e.to_string())?;if meta.len()>1<<20{return Err("Settings backup exceeds 1 MB".into());}
    let text=std::fs::read_to_string(path).map_err(|e|e.to_string())?;
    let body=text.strip_prefix(SETTINGS_BACKUP_HEADER).ok_or("Not an ArchComp settings backup")?;
    if !body.lines().any(|l|l.starts_with("theme=")) || !body.lines().any(|l|l.starts_with("bindings=")){return Err("Incomplete settings backup".into());}
    backup_settings(current,&data_dir().join("settings-recovery"))?;
    Ok(Settings::parse(body))
}
