#[cfg(target_os = "android")]
fn main() {}
#[cfg(not(target_os = "android"))]
fn main() { desktop::main() }
#[cfg(not(target_os = "android"))]
mod desktop {
use eframe::egui;
use std::path::PathBuf;
struct P { app: arcbox::ArcBox, state: String, frames: u32, out: String, set: bool, root: PathBuf }
impl eframe::App for P {
    fn ui(&mut self, ui: &mut egui::Ui, f: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.set { arcbox::preview::set(&mut self.app, &self.state, &self.root); self.set = true; }
        arcbox::preview::tick(&mut self.app);
        eframe::App::ui(&mut self.app, ui, f);
        if arcbox::preview::ready(&self.app) { self.frames += 1; }
        if self.frames == 25 {
            let out = self.out.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img: std::sync::Arc<egui::ColorImage>| {
                let [w,h] = img.size; let mut buf = Vec::with_capacity(w*h*4); for p in &img.pixels { buf.extend_from_slice(&p.to_array()); }
                let file = std::fs::File::create(&out).unwrap();
                let mut e = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32); e.set_color(png::ColorType::Rgba); e.set_depth(png::BitDepth::Eight);
                e.write_header().unwrap().write_image_data(&buf).unwrap();
                std::process::exit(0);
            })));
        }
        ctx.request_repaint();
    }
}
fn sample(root: &std::path::Path) {
    let _ = std::fs::remove_dir_all(root);
    for d in ["Android", "DCIM", "Documents", "Download", "Music", "Pictures"] { std::fs::create_dir_all(root.join(d)).unwrap(); }
    std::fs::write(root.join("notes.txt"), "shopping list\n".repeat(30)).unwrap();
    image::RgbImage::from_fn(600, 400, |x, y| image::Rgb([(x / 3) as u8, (y / 2) as u8, 160])).save(root.join("sunset.png")).unwrap();
    std::fs::write(root.join("report.pdf"), vec![1u8; 482_000]).unwrap();
    std::fs::write(root.join("song.mp3"), vec![2u8; 4_100_000]).unwrap();
    std::fs::write(root.join("holiday.jpg"), vec![3u8; 2_300_000]).unwrap();
    std::fs::write(root.join("app-release.apk"), vec![4u8; 12_600_000]).unwrap();
    std::fs::write(root.join("Documents/a.txt"), "x".repeat(5000)).unwrap();
    let pics = root.join("Download/Photos 2025"); std::fs::create_dir_all(pics.join("Beach")).unwrap();
    for i in 0..5 { std::fs::write(pics.join(format!("IMG_2025061{i}.jpg")), vec![i as u8; 300_000 + i*1000]).unwrap(); }
    std::fs::write(pics.join("Beach/sunset.jpg"), vec![9u8; 500_000]).unwrap();
    let p = arcbox::archive::Progress::default();
    arcbox::archive::compress(&[pics.clone()], &root.join("Photos 2025.zip"), arcbox::archive::Format::Zip, 3, "", false, &p).unwrap();
    arcbox::archive::compress(&[root.join("Documents")], &root.join("backup.7z"), arcbox::archive::Format::SevenZ, 3, "", true, &p).unwrap();
    arcbox::archive::compress(&[root.join("Documents")], &root.join("source.tar.gz"), arcbox::archive::Format::TarGz, 3, "", true, &p).unwrap();
    let _ = std::fs::copy(std::env::temp_dir().join("arcbox_rar/rar5_solid.rar"), root.join("Project files.rar"));
    let t = filetime::FileTime::from_unix_time(1761900000, 0);
    for e in std::fs::read_dir(root).unwrap().flatten() { let _ = filetime::set_file_mtime(e.path(), t); }
}
pub fn main() {
    let state = std::env::args().nth(1).unwrap_or_default();
    let out = std::env::args().nth(2).unwrap_or("shot.png".into());
    let root = std::env::temp_dir().join("arcbox-sample/0");
    sample(&root);
    let land = state.contains("land");
    let size = if land { [1462.0, 822.0] } else { [824.0, 1720.0] };
    let opts = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size(size), ..Default::default() };
    eframe::run_native("preview", opts, Box::new(move |cc| { cc.egui_ctx.set_pixels_per_point(2.0); Ok(Box::new(P { app: arcbox::ArcBox::new(&cc.egui_ctx), state, frames: 0, out, set: false, root })) })).unwrap();
}
}
