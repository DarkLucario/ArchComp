//! Desktop stand-ins used only for the UI preview build.
pub fn has_storage_access() -> bool {
    std::env::var("ARCBOX_NOPERM").is_err()
}
pub fn request_storage_access() {}
pub fn open_file(_p: &str) -> Result<(), String> {
    Ok(())
}
pub fn share_files(_p: &[String]) -> Result<(), String> {
    Ok(())
}
#[cfg(test)]
pub static FINISHED:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
pub fn finish(){
    #[cfg(test)] {FINISHED.store(true,std::sync::atomic::Ordering::Relaxed);}
    #[cfg(not(test))] {std::process::exit(0);}
}
pub fn version_name() -> String {
    "1.0.0".into()
}
pub fn launch_file(_c: &std::path::Path) -> Option<String> {
    None
}
pub fn insets() -> Option<(f32, f32, f32, f32)> {
    // ARCBOX_INSETS="l,t,r,b" (pixels) to preview system bars on desktop
    let v: Vec<f32> = std::env::var("ARCBOX_INSETS").ok()?.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    (v.len() == 4).then(|| (v[0], v[1], v[2], v[3]))
}
pub struct ApkInfo {
    pub pkg: String,
    pub version: String,
    pub label: String,
    pub rgba: Vec<u8>,
    pub px: usize,
}
pub fn apk_info(_p: &str, _px: i32) -> Option<ApkInfo> {
    None
}
pub fn is_installed(_p: &str) -> bool {
    false
}
pub fn install_apk(_p: &str) -> Result<(), String> {
    Ok(())
}
pub fn uninstall(_p: &str) -> Result<(), String> {
    Ok(())
}
pub fn can_install() -> bool {
    true
}
pub fn open_unknown_sources() {}
pub fn supported_abis() -> Vec<String> {
    vec!["arm64-v8a".into(), "armeabi-v7a".into(), "armeabi".into()]
}
pub fn apk_id(_p: &str) -> Option<(String, i64)> {
    None
}
pub fn installed_version(_p: &str) -> Option<i64> {
    None
}
pub fn session_install(parts: &[(String, u64)], feed: &mut dyn FnMut(usize, &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<(), String>) -> Result<i32, String> {
    // desktop: just consume the data so the split selection logic can be tested
    for i in 0..parts.len() {
        feed(i, &mut |_c: &[u8]| Ok(()))?;
    }
    Ok(1)
}
pub fn confirm_session(_id: i32) -> Result<(), String> {
    Ok(())
}
pub fn session_alive(_id: i32) -> bool {
    false
}

pub fn set_system_bars_hidden(_hidden: bool) {}

pub fn media_thumbnail(_path: &str, _px: u32) -> Option<eframe::egui::ColorImage> { None }

pub fn show_keyboard() {}
pub fn seal_secret(_plain: &[u8]) -> Result<Vec<u8>,String> { Err("Password saving requires Android Keystore".into()) }
pub fn open_secret(_sealed: &[u8]) -> Result<Vec<u8>,String> { Err("Password saving requires Android Keystore".into()) }
#[derive(Clone,Debug)]
pub struct SafEntry {pub uri:String,pub name:String,pub mime:String,pub size:u64,pub flags:i32}
impl SafEntry {pub fn is_dir(&self)->bool{self.mime=="vnd.android.document/directory"}}
pub fn saf_take_result()->Option<Result<String,String>>{None}
pub fn saf_pick_folder()->Result<(),String>{Err("SAF requires Android".into())}
pub fn saf_roots()->Vec<(String,String)>{vec![]}
pub fn saf_forget(_tree:&str)->Result<(),String>{Err("SAF requires Android".into())}
pub fn saf_document(_tree:&str)->Result<String,String>{Err("SAF requires Android".into())}
pub fn saf_list(_tree:&str,_parent:&str)->Result<Vec<SafEntry>,String>{Err("SAF requires Android".into())}
pub fn saf_download(_uri:&str,_dest:&std::path::Path,_p:&crate::archive::Progress)->Result<(),String>{Err("SAF requires Android".into())}
pub fn saf_upload(_parent:&str,_name:&str,_mime:&str,_source:&std::path::Path,_p:&crate::archive::Progress)->Result<(),String>{Err("SAF requires Android".into())}
pub fn saf_create(_parent:&str,_name:&str,_mime:&str)->Result<String,String>{Err("SAF requires Android".into())}
pub fn saf_rename(_uri:&str,_name:&str)->Result<(),String>{Err("SAF requires Android".into())}
pub fn saf_delete(_uri:&str)->Result<(),String>{Err("SAF requires Android".into())}
pub fn saf_open(_uri:&str,_mime:&str)->Result<(),String>{Err("SAF requires Android".into())}

pub fn mime_for(_path:&str)->String{"application/octet-stream".into()}
pub fn system_language()->String {std::env::var("ARCHBOX_LANGUAGE").unwrap_or_else(|_|"en".into())}

pub fn apk_info_with_splits(path:&str,px:i32,_splits:&[String])->Option<ApkInfo>{apk_info(path,px)}
pub fn installed_apps()->Result<Vec<crate::backups::App>,String>{Ok(vec![])}
pub struct DropTransfer;
pub fn init_drag_drop(_:&eframe::egui::Context){}
pub fn set_drop_target(_:Option<std::path::PathBuf>){}
pub fn take_drop()->Option<DropTransfer>{None}
pub fn start_drag(_:Vec<String>)->Result<(),String>{Ok(())}
pub fn import_drop(_:DropTransfer,_:&crate::archive::Progress)->Result<String,String>{Ok(String::new())}

pub fn hide_keyboard(){}

pub fn storage_space(_:&str)->Option<(u64,u64)>{Some((680_050_000_000,941_770_000_000))}
