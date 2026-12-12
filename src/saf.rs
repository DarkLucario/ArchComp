//! Storage Access Framework browser. Provider I/O runs on workers.
use super::*;
use platform::SafEntry;
pub struct State {
 pub tree:String,pub stack:Vec<(String,String)>,pub entries:Vec<SafEntry>,pub selected:HashSet<String>,
 pub local_dir: PathBuf,
 pub request: u64,
 pub cursor: usize,
 pub scroll: (f32, f32),
 pub columns: usize,
 pub ensure_cursor: bool,
 pub focused:Option<String>,pub swept:Option<String>,pub busy:bool,pub name:String,pub rename:bool,pub confirm_delete:bool,pub error:Option<String>
}
impl State {pub fn parent(&self)->&str{&self.stack.last().unwrap().0}}
fn valid_name(name:&str)->bool{!name.is_empty()&&name!="."&&name!=".."&&!name.contains(['/', '\\', '\0'])}
fn list(tree: &str, parent: &str) -> Result<Vec<SafEntry>, String> {
    #[cfg(all(target_os = "android", feature = "drive"))]
    if tree == "drive:root" { return platform::drive_list(parent); }
    platform::saf_list(tree, parent)
}
fn download(_tree: &str, entry: &SafEntry, dest: &Path, progress: &Progress) -> Result<(), String> {
    #[cfg(all(target_os = "android", feature = "drive"))]
    if _tree == "drive:root" { return platform::drive_download(&entry.uri, entry.size, dest, progress); }
    platform::saf_download(&entry.uri, dest, progress)
}
fn copy_out(tree:&str,entry:&SafEntry,dest:&Path,p:&Progress)->Result<(),String>{
 if !valid_name(&entry.name){return Err("Provider returned an invalid file name".into());}
 p.check().map_err(|e|e.to_string())?;let dest=archive::unique_path(&dest.join(&entry.name));
 if entry.is_dir(){std::fs::create_dir_all(&dest).map_err(|e|e.to_string())?;for child in list(tree,&entry.uri)?{copy_out(tree,&child,&dest,p)?;}}
 else {p.set_name(&entry.name);let result=download(tree,entry,&dest,p);if result.is_err(){let _=std::fs::remove_file(&dest);}result?;}Ok(())
}
fn copy_in(parent:&str,source:&Path,p:&Progress)->Result<(),String>{
 p.check().map_err(|e|e.to_string())?;let name=source.file_name().ok_or("Invalid source name")?.to_string_lossy();
 let metadata=std::fs::symlink_metadata(source).map_err(|e|e.to_string())?;
 if metadata.file_type().is_symlink(){return Err("Copying symbolic links into a provider is unsupported".into());}
 if metadata.is_dir(){let uri=platform::saf_create(parent,&name,"vnd.android.document/directory")?;for child in std::fs::read_dir(source).map_err(|e|e.to_string())?{copy_in(&uri,&child.map_err(|e|e.to_string())?.path(),p)?;}}
 else {p.set_name(&name);platform::saf_upload(parent,&name,&platform::mime_for(&source.to_string_lossy()),source,p)?;}Ok(())
}
impl ArcBox {
 pub(crate) fn saf_enter(&mut self,tree:String){
  let label = self.provider_roots.iter().find(|(uri, _)| uri == &tree)
      .map(|(_, name)| name.clone()).unwrap_or_else(|| "Selected folder".into());
  let (document, label) = if tree == "drive:root" { (Ok("root".into()), "My Drive".into()) } else { (platform::saf_document(&tree), label) };
  match document {
  Ok(uri)=>{self.close_search();self.multi=false;let local_dir=self.fs_dir().unwrap_or_else(||PathBuf::from(STORAGE));self.saf=Some(State{tree,local_dir,request:0,cursor:0,scroll:(0.0,0.0),columns:1,ensure_cursor:false,stack:vec![(uri,label)],entries:vec![],selected:HashSet::new(),focused:None,swept:None,busy:true,name:String::new(),rename:false,confirm_delete:false,error:None});self.screen=Screen::Saf;self.saf_reload();},Err(e)=>self.toast(e)
 }}
 pub(crate) fn saf_reload(&mut self){
  #[cfg(all(target_os = "android", feature = "drive"))]
  if self.browsing_drive() {
      self.show_drive_folder();
      return;
  }
  let Some(state)=&mut self.saf else{return};state.busy=true;state.error=None;state.cursor=0;state.scroll=(0.0,0.0);
  static NEXT_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
  let request = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
  state.request = request;
  if state.tree == "drive:root" { state.entries.clear(); }
  let tree=state.tree.clone();let parent=state.parent().to_owned();let tx=self.tx.clone();let ctx=self.ctx.clone();
  std::thread::spawn(move||{let result=list(&tree,&parent);let _=tx.send(Msg::SafListed{request,result});ctx.request_repaint();});
 }
 pub(crate) fn saf_back(&mut self){if self.in_drive(){self.close_search();self.multi=false;self.clear_drive_selection();}if let Some(state)=&mut self.saf{if state.stack.len()>1{state.stack.pop();state.selected.clear();self.saf_reload();return;}}self.screen=Screen::Browser;}
 pub(crate) fn saf_pad(&mut self,p:Pad){
  if self.browsing_drive() { self.drive_pad(p); return; }
  if matches!(p,Pad::Start){self.screen=Screen::Settings;self.settings_page=0;return;}
  if matches!(p,Pad::Y){if let Some(state)=&mut self.saf{if let Some(uri)=&state.focused{if !state.selected.remove(uri){state.selected.insert(uri.clone());}state.swept=Some(uri.clone());}}return;}nav_pad(p);
 }
 pub(crate) fn saf_screen(&mut self,ui:&mut Ui,t:&Theme){
  nav_suspend(!matches!(self.dialog,Dialog::None)||self.running.as_ref().map(|r|!r.hidden).unwrap_or(false));
  let Some(mut state)=self.saf.take() else{self.screen=Screen::Browser;nav_suspend(false);return;};
  let mut back=false;let mut reload=false;let mut enter=None;let mut open=None;let mut action=0;
  egui::Panel::bottom("saf-toolbar").exact_size(if ui.ctx().content_rect().width()>ui.ctx().content_rect().height(){48.0}else{56.0}).frame(egui::Frame::new().fill(t.bar)).show(ui,|ui|{
   ui.horizontal_centered(|ui|{if flat_button(ui,"Back",t.bar_fg){back=true;}ui.label(egui::RichText::new(&state.stack.last().unwrap().1).color(t.bar_fg));if flat_button(ui,"Refresh",t.bar_fg){reload=true;}if flat_button(ui,"Select all",t.bar_fg){state.selected=state.entries.iter().map(|e|e.uri.clone()).collect();}});
  });
  egui::CentralPanel::default().frame(egui::Frame::new().fill(t.bg)).show(ui,|ui|{
   ui.horizontal_wrapped(|ui|{
    if state.tree != "drive:root" && flat_button(ui,"New folder",t.accent){state.rename=false;state.name="New folder".into();}
    if !state.selected.is_empty(){if flat_button(ui,"Copy to local folder",t.accent){action=1;}if state.tree != "drive:root" && state.selected.len()==1&&flat_button(ui,"Rename",t.accent){state.rename=true;state.name=String::new();}if state.tree != "drive:root" && flat_button(ui,"Delete",t.accent){state.confirm_delete=true;}}
    if state.tree != "drive:root" && matches!(self.clip,Some(Clip::Fs{..}))&&flat_button(ui,"Copy local clipboard here",t.accent){action=2;}
   });
   ui.label(format!("{}: {}",i18n::tr("Copy to local folder"),self.fs_dir().unwrap_or_else(||PathBuf::from(STORAGE)).display()));
   if state.rename||!state.name.is_empty(){ui.horizontal(|ui|{edit(ui,&mut state.name,t,false,if state.rename{"New name"}else{"Folder name"});if flat_button(ui,"OK",t.accent){action=if state.rename{3}else{4};}if flat_button(ui,"Cancel",t.sub){state.rename=false;state.name.clear();}});}
   if state.confirm_delete{ui.horizontal_wrapped(|ui|{ui.label(i18n::tr("Confirm deletion"));if flat_button(ui,"Delete",t.accent){action=5;}if flat_button(ui,"Cancel",t.sub){state.confirm_delete=false;}});}
   if state.busy{ui.spinner();}if let Some(error)=&state.error{ui.label(error);}
   egui::ScrollArea::vertical().show(ui,|ui|{
    ui.spacing_mut().item_spacing=Vec2::ZERO;state.focused=None;if !self.y_held{state.swept=None;}
    for entry in &state.entries{
     if !self.s.hidden&&entry.name.starts_with('.') {continue;}
     let(r,response)=ui.allocate_exact_size(vec2(ui.available_width(),56.0*self.s.fs()),Sense::click());
     if state.selected.contains(&entry.uri){ui.painter().rect_filled(r,0.0,t.accent.gamma_multiply(0.3));}
     icons::file_icon(ui.painter(),Rect::from_center_size(pos2(r.left()+25.0,r.center().y),vec2(36.0,36.0)),icons::classify(&entry.name,entry.is_dir(),archive::detect_name(&entry.name).is_some()),&entry.name,t.folder,t.dark);
     text(ui.painter(),r.min+vec2(52.0,10.0),&entry.name,16.0*self.s.fs(),t.text,r.width()-70.0,false);
     let folder_label=i18n::tr("Folder"); text(ui.painter(),r.min+vec2(52.0,32.0),if entry.is_dir(){folder_label.as_ref()}else{&entry.mime},12.0,t.sub,r.width()-70.0,false);
     let hit=nav_item(ui,r);if hit.focused{state.focused=Some(entry.uri.clone());if self.y_held&&state.swept.as_ref()!=Some(&entry.uri){state.selected.insert(entry.uri.clone());state.swept=Some(entry.uri.clone());}}
     if response.secondary_clicked()||response.long_touched(){if !state.selected.remove(&entry.uri){state.selected.insert(entry.uri.clone());}}
     if response.clicked()||hit.activate{if !state.selected.is_empty(){if !state.selected.remove(&entry.uri){state.selected.insert(entry.uri.clone());}}else if entry.is_dir(){enter=Some((entry.uri.clone(),entry.name.clone()));}else if state.tree == "drive:root" { state.selected.insert(entry.uri.clone()); }else{open=Some((entry.uri.clone(),entry.mime.clone()));}}
    }
   });
  });
  nav_suspend(false);let selected:Vec<SafEntry>=state.entries.iter().filter(|e|state.selected.contains(&e.uri)).cloned().collect();
  let tree=state.tree.clone();let parent=state.parent().to_owned();let name=state.name.trim().to_owned();
  if let Some(entry)=enter{state.stack.push(entry);state.selected.clear();reload=true;}
  self.saf=Some(state);if back{self.saf_back();}else if reload{self.saf_reload();}
  if let Some((uri,mime))=open{if let Err(e)=platform::saf_open(&uri,&mime){self.toast(e);}}
  if action>0{
   let destination=self.fs_dir().unwrap_or_else(||PathBuf::from(STORAGE));let sources=match &self.clip{Some(Clip::Fs{paths,..})=>paths.clone(),_=>vec![]};let tx=self.tx.clone();
   if(action==3||action==4)&&!valid_name(&name){self.toast("Enter a valid name".into());return;}
   self.run("Folder operation","Working",false,move|progress|{
    match action{
     1=>{
      let result = selected.iter().try_for_each(|entry| copy_out(&tree,entry,&destination,progress));
      let _ = tx.send(Msg::SafLocalChanged);
      result?;
     },
     2=>for source in &sources{copy_in(&parent,source,progress)?;},
     3=>{let entry=selected.first().ok_or("Select one document")?;platform::saf_rename(&entry.uri,&name)?;},
     4=>{platform::saf_create(&parent,&name,"vnd.android.document/directory")?;},
     5=>for entry in &selected{progress.check().map_err(|e|e.to_string())?;platform::saf_delete(&entry.uri)?;},_=>{}
    }let _=tx.send(Msg::SafChanged);Ok(("Done".into(),None))
   });if let Some(state)=&mut self.saf{state.name.clear();state.rename=false;state.confirm_delete=false;}
  }
 }
}
#[cfg(test)]mod tests{use super::*;#[test]fn provider_names_cannot_escape_local_destination(){for name in ["", ".", "..", "../secret", "a/b", "a\\b", "bad\0name"]{assert!(!valid_name(name));}for name in ["photo.jpg","日本語.txt","two words.pdf"]{assert!(valid_name(name));}}}

impl ArcBox {
    pub(super) fn browsing_drive(&self) -> bool {
        self.saf.as_ref().is_some_and(|state| state.tree == "drive:root")
    }

    fn drive_entries(&self) -> Vec<SafEntry> {
        let Some(state) = &self.saf else { return Vec::new() };
        let mut entries: Vec<_> = state.entries.iter()
            .filter(|entry| self.s.hidden || !entry.name.starts_with('.'))
            .filter(|entry| self.search.as_ref().is_none_or(|search| entry.name.to_lowercase().contains(&search.text.trim().to_lowercase())))
            .cloned().collect();
        entries.sort_by(|a, b| b.is_dir().cmp(&a.is_dir()).then_with(|| {
            let order = match self.s.sort {
                1 => ext_of(&a.name).cmp(&ext_of(&b.name)),
                2 => a.size.cmp(&b.size),
                _ => std::cmp::Ordering::Equal,
            }.then_with(|| natural(&a.name, &b.name));
            if self.s.desc { order.reverse() } else { order }
        }));
        entries
    }

    fn drive_activate(&mut self, entry: SafEntry, toggle: bool) {
        if toggle && !self.multi {
            self.drive_sheet(&[entry.uri]);
        } else if self.multi {
            if let Some(state) = &mut self.saf {
                if !state.selected.remove(&entry.uri) { state.selected.insert(entry.uri); }
            }
        } else if entry.is_dir() {
            self.close_search();
            if let Some(state) = &mut self.saf {
                state.stack.push((entry.uri, entry.name));
                state.selected.clear();
            }
            self.saf_reload();
        } else {
            self.drive_sheet(&[entry.uri]);
        }
    }

    fn drive_pad(&mut self, p: Pad) {
        match p {
            Pad::Back => { if self.multi { self.multi = false; self.clear_drive_selection(); } else { self.saf_back(); } return; }
            Pad::Start => { self.screen = Screen::Settings; self.settings_page = 0; return; }
            _ => {}
        }
        if self.focus_bar {
            let n = self.bar_count.max(1);
            if direction_edge(p) == Some(self.s.toolbar_edge ^ 1) {
                self.focus_bar = false;
            } else {
                match dpad_of(p) {
                    Pad::Left | Pad::Up => self.bar_idx = (self.bar_idx + n - 1) % n,
                    Pad::Right | Pad::Down => self.bar_idx = (self.bar_idx + 1) % n,
                    Pad::A => self.bar_act = true,
                    _ => {}
                }
            }
            return;
        }
        if self.focus_side {
            let places = self.places();
            if direction_edge(p) == Some(self.s.storage_edge ^ 1) {
                self.focus_side = false;
            } else if matches!(p, Pad::A) {
                if let Some((_, path, _)) = places.get(self.side_cursor) {
                    self.focus_side = false;
                    self.go_place(path.clone());
                }
            } else {
                self.side_cursor = match dpad_of(p) {
                    Pad::Up | Pad::Left => self.side_cursor.saturating_sub(1),
                    Pad::Down | Pad::Right => (self.side_cursor + 1).min(places.len().saturating_sub(1)),
                    _ => self.side_cursor,
                };
            }
            return;
        }
        let entries = self.drive_entries();
        let Some(state) = &mut self.saf else { return };
        let cols = state.columns;
        let next = match dpad_of(p) {
            Pad::Up => state.cursor.saturating_sub(cols),
            Pad::Down => state.cursor.saturating_add(cols),
            Pad::Left if cols > 1 && state.cursor % cols != 0 => state.cursor - 1,
            Pad::Right if cols > 1 => state.cursor + 1,
            _ => state.cursor,
        }.min(entries.len().saturating_sub(1));
        if next != state.cursor {
            state.cursor = next;
            state.ensure_cursor = true;
        } else if direction_edge(p) == Some(self.s.toolbar_edge) {
            self.focus_bar = true;
        } else if self.s.side_panel && direction_edge(p) == Some(self.s.storage_edge) {
            self.focus_side = true;
        }
        match p {
            Pad::A | Pad::Y => {
                if let Some(entry) = entries.get(state.cursor).cloned() {
                    if matches!(p, Pad::Y) { self.multi = true; }
                    self.drive_activate(entry, false);
                }
            }
            Pad::X if self.clip.is_some() && !self.multi => self.paste_in_drive(),
            Pad::X | Pad::AHold => {
                let targets = if self.multi {
                    self.drive_targets()
                } else {
                    entries.get(state.cursor).map(|entry| vec![entry.uri.clone()]).unwrap_or_default()
                };
                self.drive_sheet(&targets);
            }
            _ => {}
        }
    }

    fn open_drive_item(&mut self, entry: SafEntry, archive_view: bool) {
        if self.running.is_some() || entry.is_dir() || !valid_name(&entry.name) { return; }
        let kind = if archive_view { archive::detect_name(&entry.name) } else { None };
        let tx = self.tx.clone();
        self.run("Open Google Drive file", "Downloading", false, move |progress| {
            let cache = data_dir().join("drive-preview");
            std::fs::create_dir_all(&cache).map_err(|error| error.to_string())?;
            let path = archive::unique_path(&cache.join(&entry.name));
            progress.set_name(&entry.name);
            if let Err(error) = download("drive:root", &entry, &path, progress) {
                let _ = std::fs::remove_file(&path);
                return Err(error);
            }
            if let Some(kind) = kind {
                let _ = tx.send(Msg::DriveArchive(path, kind));
                Ok((String::new(), None))
            } else {
                Ok((String::new(), Some(path)))
            }
        });
    }

    pub(super) fn drive_browser(&mut self, ui: &mut Ui, t: &Theme) {
        let full = ui.ctx().content_rect();
        self.layout_side = self.s.side_panel;
        let bar = edge_panel(self.s.toolbar_edge, "bar").exact_size(self.s.toolbar_size as f32)
            .resizable(false).frame(egui::Frame::new().fill(t.bar)).show(ui, |ui| self.toolbar(ui, t));
        self.bar_rect = bar.response.rect;
        if self.s.interactive_paste && !self.multi && self.drive_tools().iter().any(|&(action, enabled)| action == Act::Paste && enabled) {
            self.browser_paste_bar(ui, t);
        }
        if self.s.toolbar_edge >= 2 && self.search.is_some() {
            egui::Panel::top("pathbar").exact_size(54.0).frame(egui::Frame::new().fill(t.bar)).show(ui, |ui| self.vertical_path(ui, t));
        }
        self.browser_places(ui, t, full);
        if !self.in_drive() { return; }
        let entries = self.drive_entries();
        let Some(state) = &mut self.saf else { return };
        let title = state.stack.last().unwrap().1.clone();
        let items: Vec<_> = entries.iter().map(|entry| {
            let is_dir = entry.is_dir();
            let kind = if is_dir { None } else { archive::detect_name(&entry.name) };
            Item { name: entry.name.clone(), is_dir, size: if is_dir { self.drive_cache.count(&entry.uri).unwrap_or(u64::MAX) } else { entry.size }, mtime: None, kind,
                up: false, icon: icons::classify(&entry.name, is_dir, kind.is_some()), sub: None }
        }).collect();
        let keys: Vec<_> = entries.iter().map(|entry| entry.uri.clone()).collect();
        let loading = state.busy.then(|| title.clone());
        let cursor = (!self.focus_side && !self.focus_bar && nav_active() && matches!(self.dialog, Dialog::None)).then_some(state.cursor);
        let ensure = std::mem::take(&mut state.ensure_cursor).then_some(state.cursor);
        let draw = ListDraw {
            items: &items, sel: &state.selected, selection_keys: Some(&keys), multi: self.multi,
            key: format!("drive:{}{}", state.parent(), if self.search.is_some() { "?search" } else { "" }), loading: &loading, list_error: &state.error,
            s: &self.s, tz: self.tz, cursor, header: None, ensure, center: false,
            prev_offset: state.scroll.0, prev_view_h: state.scroll.1, dir: None,
            archive: None, archive_inner: String::new(), apk: &self.apk_cache, thumbs: &self.thumbs,
        };
        let out = egui::CentralPanel::default().frame(egui::Frame::new().fill(t.bg)).show(ui, |ui|
            draw_list(ui, ui.max_rect(), t, &draw, "drive-pane")).inner;
        state.scroll = (out.offset, out.view_h);
        state.columns = out.cols;
        if let Some(index) = out.tapped.or(out.long) {
            if let Some(entry) = entries.get(index).cloned() {
                self.focus_side = false;
                state.cursor = index;
                self.drive_activate(entry, out.long.is_some());
            }
        }
    }
}

#[derive(Default)]
pub(super) struct DriveCache {
    #[cfg(all(target_os = "android", feature = "drive"))]
    epoch: u64,
    #[cfg(all(target_os = "android", feature = "drive"))]
    root: Option<String>,
    folders: std::collections::HashMap<String, Vec<SafEntry>>,
    pub(super) quota: Option<(u64, u64)>,
    #[cfg(all(target_os = "android", feature = "drive"))]
    check_due: Option<Instant>,
    #[cfg(all(target_os = "android", feature = "drive"))]
    checking: bool,
    #[cfg(all(target_os = "android", feature = "drive"))]
    pending: std::collections::HashMap<String, u64>,
    #[cfg(all(target_os = "android", feature = "drive"))]
    failed: HashSet<String>,
    #[cfg(all(target_os = "android", feature = "drive"))]
    dirty: HashSet<String>,
    #[cfg(all(target_os = "android", feature = "drive"))]
    next_request: u64,
}

impl DriveCache {
    fn count(&self, folder: &str) -> Option<u64> {
        self.folders.get(folder).map(|entries| entries.len() as u64)
    }

    #[cfg(all(target_os = "android", feature = "drive"))]
    pub(super) fn epoch(&self) -> u64 { self.epoch }

    #[cfg(all(target_os = "android", feature = "drive"))]
    pub(super) fn clear(&mut self) {
        let epoch = self.epoch + 1;
        *self = Self { epoch, ..Self::default() };
    }
}

#[cfg(all(target_os = "android", feature = "drive"))]
impl ArcBox {
    pub(super) fn pump_drive(&mut self) {
        if !self.drive_connected { return; }
        let now = Instant::now();
        if self.drive_cache.check_due.is_none_or(|due| now >= due) {
            self.check_drive_changes();
        }
        if let Some(due) = self.drive_cache.check_due {
            self.ctx.request_repaint_after(due.saturating_duration_since(now));
        }
        if self.drive_cache.pending.len() >= 2 { return; }
        let parent = if self.screen == Screen::Saf && self.browsing_drive() {
            self.saf.as_ref().unwrap().parent()
        } else {
            "root"
        };
        let cache = &self.drive_cache;
        let next = if (!cache.folders.contains_key(parent) || cache.dirty.contains(parent)) && !cache.pending.contains_key(parent) && !cache.failed.contains(parent) {
            Some(parent.to_owned())
        } else {
            cache.folders.get(parent).and_then(|entries| entries.iter().find(|entry| {
                entry.is_dir() && (!cache.folders.contains_key(&entry.uri) || cache.dirty.contains(&entry.uri))
                    && !cache.pending.contains_key(&entry.uri) && !cache.failed.contains(&entry.uri)
            }).map(|entry| entry.uri.clone()))
        };
        if let Some(folder) = next { self.request_drive_folder(folder); }
    }

    pub(super) fn check_drive_changes(&mut self) {
        let cache = &mut self.drive_cache;
        if !self.drive_connected || cache.checking { return; }
        cache.checking = true;
        cache.check_due = None;
        let epoch = cache.epoch;
        let include_quota = cache.quota.is_none();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = platform::drive_changes(include_quota);
            let _ = tx.send(Msg::DriveChanges(epoch, result));
            ctx.request_repaint();
        });
    }

    fn request_drive_folder(&mut self, folder: String) {
        let cache = &mut self.drive_cache;
        if cache.pending.contains_key(&folder) { return; }
        cache.next_request += 1;
        let request = cache.next_request;
        cache.pending.insert(folder.clone(), request);
        let epoch = cache.epoch;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = platform::drive_list(&folder);
            let _ = tx.send(Msg::DriveListed(epoch, folder, request, result));
            ctx.request_repaint();
        });
    }

    fn show_drive_folder(&mut self) {
        let state = self.saf.as_mut().unwrap();
        let folder = state.parent().to_owned();
        state.cursor = 0;
        state.scroll = (0.0, 0.0);
        state.error = None;
        let cached = self.drive_cache.folders.get(&folder);
        state.entries = cached.cloned().unwrap_or_default();
        state.busy = cached.is_none();
        if cached.is_none() || self.drive_cache.dirty.contains(&folder) {
            self.request_drive_folder(folder);
        }
    }

    pub(super) fn drive_list_ready(&mut self, epoch: u64, folder: String, request: u64, result: Result<Vec<SafEntry>, String>) {
        let cache = &mut self.drive_cache;
        if cache.epoch != epoch || cache.pending.get(&folder) != Some(&request) { return; }
        cache.pending.remove(&folder);
        let state = self.saf.as_mut().filter(|state| state.tree == "drive:root" && state.parent() == folder);
        match result {
            Ok(entries) => {
                if let Some(state) = state {
                    state.busy = false;
                    state.error = None;
                    state.entries = entries.clone();
                    state.selected.retain(|id| entries.iter().any(|entry| &entry.uri == id));
                }
                cache.dirty.remove(&folder);
                cache.failed.remove(&folder);
                cache.folders.insert(folder, entries);
            }
            Err(error) => {
                if let Some(state) = state {
                    state.busy = false;
                    if state.entries.is_empty() { state.error = Some(error); }
                }
                cache.failed.insert(folder);
            }
        }
        self.ctx.request_repaint();
    }

    pub(super) fn drive_changes_ready(&mut self, epoch: u64, result: Result<Vec<String>, String>) {
        let cache = &mut self.drive_cache;
        if cache.epoch != epoch { return; }
        cache.checking = false;
        cache.check_due = Some(Instant::now() + Duration::from_secs(30));
        let Ok(records) = result else { return };
        let [root, quota, changes @ ..] = records.as_slice() else { return };
        cache.root = Some(root.clone());
        if let Some((used, limit)) = quota.split_once('\n') {
            if let (Ok(used), Ok(limit)) = (used.parse::<u64>(), limit.parse::<u64>()) {
                cache.quota = Some((limit.saturating_sub(used), limit));
            }
        }
        let mut changed_files = HashSet::new();
        let mut parents = HashSet::new();
        for record in changes {
            let mut parts = record.lines();
            if let Some(file) = parts.next() { changed_files.insert(file); }
            parents.extend(parts.map(|parent| if parent == root { "root" } else { parent }));
        }
        let touched: Vec<_> = cache.folders.keys().chain(cache.pending.keys()).filter(|folder| {
            parents.contains(folder.as_str()) || changed_files.contains(folder.as_str())
                || cache.folders.get(*folder).is_some_and(|entries| entries.iter().any(|entry| changed_files.contains(entry.uri.as_str())))
        }).cloned().collect();
        for folder in touched {
            cache.pending.remove(&folder);
            cache.dirty.insert(folder);
        }
        let active = self.saf.as_ref().filter(|state| self.screen == Screen::Saf && state.tree == "drive:root")
            .map(|state| state.parent().to_owned());
        let retry = active.filter(|folder| cache.dirty.contains(folder) || cache.failed.contains(folder));
        cache.failed.clear();
        if let Some(folder) = retry { self.request_drive_folder(folder); }
    }
}

#[cfg(all(target_os = "android", feature = "drive"))]
pub(super) struct Upload {
    root: String,
    parent: String,
    files: Vec<PathBuf>,
}

#[cfg(all(target_os = "android", feature = "drive"))]
impl ArcBox {
    fn drive_paste(&mut self) {
        if self.running.is_some() || self.drive_upload.is_some() || self.drive_mutation.is_some() { return; }
        let Some(Clip::Fs { paths, cut: false }) = &self.clip else {
            self.toast("Copy local files before uploading.".into());
            return;
        };
        let Some(root) = self.drive_cache.root.clone() else {
            self.toast("Wait for Google Drive to finish connecting.".into());
            return;
        };
        let Some(state) = &self.saf else { return };
        if paths.is_empty() { return; }
        if paths.iter().any(|path| !std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())) {
            self.toast("Google Drive upload supports regular files. Select files or compress the folder first.".into());
            return;
        }
        let upload = Upload { root, parent: state.parent().to_owned(), files: paths.clone() };
        match platform::drive_action("connectDriveUpload") {
            Ok(()) => {
                self.drive_upload = Some(upload);
                self.ctx.request_repaint();
            }
            Err(error) => self.toast(error),
        }
    }

    pub(super) fn poll_drive_upload(&mut self) {
        if self.drive_upload.is_none() { return; }
        let Some(event) = platform::drive_event() else {
            self.ctx.request_repaint_after(Duration::from_millis(250));
            return;
        };
        let upload = self.drive_upload.take().unwrap();
        if event != "upload-ready" { self.toast(event); return; }
        if self.running.is_some() {
            self.toast("Wait for the current operation to finish, then paste again.".into());
            return;
        }
        let epoch = self.drive_cache.epoch;
        let tx = self.tx.clone();
        self.run("Upload to Google Drive", "Uploading", false, move |progress| {
            let result = upload.files.iter().try_for_each(|file| {
                let name = file.file_name().and_then(|name| name.to_str()).ok_or("Invalid upload file name")?;
                progress.set_name(name);
                platform::drive_upload(&upload.root, &upload.parent, file, name, progress)
            });
            // A failed batch may still have created earlier files.
            let _ = tx.send(Msg::DriveUploaded(epoch));
            result?;
            Ok(("Upload complete".into(), None))
        });
    }


}

#[derive(Clone, Debug)]
pub(super) struct DriveClipboard {
    pub(super) entries: Vec<SafEntry>,
    pub(super) cut: bool,
    source: String,
    root: String,
}

impl ArcBox {
    pub(super) fn in_drive(&self) -> bool {
        self.screen == Screen::Saf && self.browsing_drive()
    }

    pub(super) fn drive_path(&self) -> Option<(String, String)> {
        let state = self.saf.as_ref().filter(|_| self.in_drive())?;
        let title = state.stack.last()?.1.clone();
        let path = state.stack.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>().join(" / ");
        Some((title, format!("Google Drive / {path}")))
    }

    pub(super) fn drive_targets(&self) -> Vec<String> {
        self.saf.as_ref().map(|state| state.entries.iter()
            .filter(|entry| state.selected.contains(&entry.uri)).map(|entry| entry.uri.clone()).collect())
            .unwrap_or_default()
    }

    pub(super) fn toolbar_targets(&self) -> Vec<String> {
        if self.in_drive() { return self.drive_targets(); }
        self.items.iter().filter(|item| self.sel.contains(&item.name)).map(|item| item.name.clone()).collect()
    }

    pub(super) fn clear_drive_selection(&mut self) {
        if self.in_drive() {
            if let Some(state) = &mut self.saf { state.selected.clear(); }
        }
    }

    fn drive_target(&self, id: &str) -> Option<&SafEntry> {
        self.saf.as_ref().filter(|_| self.in_drive())?.entries.iter().find(|entry| entry.uri == id)
    }

    pub(super) fn drive_target_name(&self, id: &str) -> Option<&str> {
        self.drive_target(id).map(|entry| entry.name.as_str())
    }

    pub(super) fn drive_tools(&self) -> Vec<(Act, bool)> {
        vec![
            (Act::NewFolder, true), (Act::NewFile, true), (Act::NewArchive, false),
            (Act::Undo, false), (Act::Redo, false),
            (Act::Paste, matches!(self.clip, Some(Clip::Fs { cut: false, .. } | Clip::Drive(_)))),
            (Act::SelectAll, true),
        ]
    }

    pub(super) fn drive_sheet(&mut self, targets: &[String]) {
        let entries: Vec<_> = targets.iter().filter_map(|id| self.drive_target(id)).collect();
        let Some(first) = entries.first() else { return };
        let mut acts = Vec::new();
        let title = if entries.len() == 1 {
            if !first.is_dir() {
                acts.push(if archive::detect_name(&first.name).is_some() { Act::ViewArc } else { Act::Open });
            }
            acts.push(Act::Info);
            first.name.clone()
        } else {
            format!("{} items selected", entries.len())
        };
        acts.extend([Act::Copy, Act::Cut, Act::Delete]);
        if entries.len() == 1 { acts.push(Act::Rename); }
        self.dialog = Dialog::Sheet { title, targets: targets.to_vec(), acts };
        self.menu_open_time = self.ctx.input(|input| input.time);
    }

    pub(super) fn drive_action_menu(&mut self, action: Act, targets: &[String]) -> bool {
        match action {
            Act::Settings | Act::About | Act::Exit | Act::ViewMode(_) | Act::Sort(_) |
            Act::SortAsc | Act::SortDesc | Act::SortDescending | Act::ToggleHidden | Act::Search => return false,
            Act::Refresh => {
                #[cfg(all(target_os = "android", feature = "drive"))]
                self.check_drive_changes();
            }
            Act::Paste => self.paste_in_drive(),
            Act::MultiSelect => { self.multi = !self.multi; self.clear_drive_selection(); }
            Act::SelectAll | Act::SelectInvert | Act::SelectNone => {
                let entries = self.drive_entries();
                if let Some(state) = &mut self.saf {
                    match action {
                        Act::SelectAll => state.selected = entries.into_iter().map(|entry| entry.uri).collect(),
                        Act::SelectNone => state.selected.clear(),
                        _ => state.selected = entries.into_iter().filter(|entry| !state.selected.contains(&entry.uri))
                            .map(|entry| entry.uri).collect(),
                    }
                    self.multi = action != Act::SelectNone;
                }
            }
            Act::Open | Act::ViewArc => {
                if let Some(entry) = targets.first().and_then(|id| self.drive_target(id)).cloned() {
                    self.open_drive_item(entry, action == Act::ViewArc);
                }
            }
            Act::Info => {
                if let Some(entry) = targets.first().and_then(|id| self.drive_target(id)) {
                    let details = if entry.is_dir() { self.drive_cache.count(&entry.uri).map(|n| format!("{n} items")).unwrap_or_default() }
                        else { format!("{} ({} bytes)", size_short(entry.size), entry.size) };
                    self.dialog = Dialog::Info(Box::new(InfoDlg { name: entry.name.clone(),
                        rows: vec![("Location".into(), self.drive_path().unwrap().1), ("Size".into(), details)],
                        extra: Default::default(), cancel: Default::default() }));
                }
            }
            Act::Copy | Act::Cut => {
                #[cfg(all(target_os = "android", feature = "drive"))]
                self.copy_drive_items(targets, action == Act::Cut);
            }
            Act::Delete => {
                let targets: Vec<_> = targets.iter().filter(|id| self.drive_target(id).is_some()).cloned().collect();
                if !targets.is_empty() { self.dialog = Dialog::ConfirmDelete { targets }; }
            }
            Act::Rename => {
                if let Some(entry) = targets.first().and_then(|id| self.drive_target(id)) {
                    self.dialog = Dialog::Input { title: format!("Rename: {}", entry.name), text: String::new(),
                        purpose: InputFor::Rename, target: entry.uri.clone() };
                }
            }
            Act::NewFolder | Act::NewFile => {
                let (title, purpose) = if action == Act::NewFolder { ("New folder", InputFor::NewFolder) }
                    else { ("New file", InputFor::NewFile) };
                self.dialog = Dialog::Input { title: title.into(), text: String::new(), purpose, target: String::new() };
            }
            _ => self.toast("This action is unavailable in Google Drive.".into()),
        }
        true
    }

    pub(super) fn paste_drive_local(&mut self, clip: DriveClipboard, destination: PathBuf) {
        #[cfg(all(target_os = "android", feature = "drive"))]
        if !self.drive_connected || self.drive_cache.root.as_deref() != Some(&clip.root) {
            self.toast("Reconnect the Google Drive account you copied from.".into());
            self.clip = Some(Clip::Drive(clip));
            return;
        }
        self.run("Copying", "Downloading", true, move |progress| {
            clip.entries.iter().try_for_each(|entry| copy_out("drive:root", entry, &destination, progress))?;
            Ok(("Files copied".into(), None))
        });
    }

    pub(super) fn paste_in_drive(&mut self) {
        #[cfg(all(target_os = "android", feature = "drive"))]
        match self.clip.clone() {
            Some(Clip::Drive(clip)) => self.paste_drive_items(clip),
            Some(Clip::Fs { cut: false, .. }) => self.drive_paste(),
            _ => self.toast("Copy files before pasting into Google Drive.".into()),
        }
    }

    pub(super) fn drive_submit_name(&mut self, purpose: &InputFor, target: &str, name: &str) -> bool {
        let action = match purpose {
            InputFor::Rename => "rename",
            InputFor::NewFolder => "new-folder",
            InputFor::NewFile => "new-file",
            _ => return false,
        };
        if !valid_name(name) { self.toast("Invalid name".into()); return true; }
        if action == "rename" && self.drive_target(target).is_none() { return true; }
        #[cfg(all(target_os = "android", feature = "drive"))]
        self.start_drive_mutation(vec![DriveChange { action, id: target.into(), name: name.into() }], String::new(), false);
        true
    }

    pub(super) fn drive_trash(&mut self, targets: &[String]) {
        #[cfg(all(target_os = "android", feature = "drive"))]
        {
            let changes = targets.iter().filter_map(|id| self.drive_target(id)).map(|entry| DriveChange {
                action: "trash", id: entry.uri.clone(), name: entry.name.clone(),
            }).collect();
            self.start_drive_mutation(changes, String::new(), false);
        }
    }
}

#[cfg(all(target_os = "android", feature = "drive"))]
struct DriveChange {
    action: &'static str,
    id: String,
    name: String,
}

#[cfg(all(target_os = "android", feature = "drive"))]
pub(super) struct DriveMutation {
    root: String,
    source: String,
    parent: String,
    changes: Vec<DriveChange>,
    clear_clip: bool,
}

#[cfg(all(target_os = "android", feature = "drive"))]
impl ArcBox {
    fn copy_drive_items(&mut self, targets: &[String], cut: bool) {
        let Some(root) = self.drive_cache.root.clone() else {
            self.toast("Wait for Google Drive to finish connecting.".into());
            return;
        };
        let entries: Vec<_> = targets.iter().filter_map(|id| self.drive_target(id).cloned()).collect();
        if entries.is_empty() { return; }
        let source = self.saf.as_ref().unwrap().parent().to_owned();
        let count = entries.len();
        self.clip = Some(Clip::Drive(DriveClipboard { entries, cut, source, root }));
        self.multi = false;
        self.clear_drive_selection();
        self.toast(format!("{count} item(s) {}. Open a folder and choose Paste.", if cut { "cut" } else { "copied" }));
    }

    fn paste_drive_items(&mut self, clip: DriveClipboard) {
        if self.drive_cache.root.as_deref() != Some(&clip.root) {
            self.toast("Reconnect the Google Drive account you copied from.".into());
            return;
        }
        let Some(state) = &self.saf else { return };
        if clip.cut && state.parent() == clip.source {
            self.toast("Choose another Drive folder to move these items.".into());
            return;
        }
        if !clip.cut && clip.entries.iter().any(SafEntry::is_dir) {
            self.toast("To copy a Drive folder, paste it into local storage.".into());
            return;
        }
        let action = if clip.cut { "move" } else { "copy" };
        let changes = clip.entries.into_iter().map(|entry| DriveChange { action, id: entry.uri, name: entry.name }).collect();
        self.start_drive_mutation(changes, clip.source, true);
    }

    fn start_drive_mutation(&mut self, changes: Vec<DriveChange>, source: String, clear_clip: bool) {
        if changes.is_empty() || self.running.is_some() || self.drive_upload.is_some() || self.drive_mutation.is_some() { return; }
        let Some(root) = self.drive_cache.root.clone() else {
            self.toast("Wait for Google Drive to finish connecting.".into());
            return;
        };
        let Some(state) = &self.saf else { return };
        let parent = state.parent().to_owned();
        let source = if source == "root" { root.clone() } else { source };
        let parent = if parent == "root" { root.clone() } else { parent };
        match platform::drive_action("connectDriveManage") {
            Ok(()) => {
                self.drive_mutation = Some(DriveMutation { root, source, parent, changes, clear_clip });
                self.ctx.request_repaint();
            }
            Err(error) => self.toast(error),
        }
    }

    pub(super) fn poll_drive_mutation(&mut self) {
        if self.drive_mutation.is_none() { return; }
        let Some(event) = platform::drive_event() else {
            self.ctx.request_repaint_after(Duration::from_millis(250));
            return;
        };
        let operation = self.drive_mutation.take().unwrap();
        if event != "manage-ready" { self.toast(event); return; }
        if self.running.is_some() {
            self.toast("Wait for the current operation to finish, then try again.".into());
            return;
        }
        if operation.clear_clip { self.clip = None; }
        self.multi = false;
        self.clear_drive_selection();
        let epoch = self.drive_cache.epoch;
        let tx = self.tx.clone();
        self.run("Google Drive", "Working", false, move |progress| {
            platform::drive_manage_account(&operation.root)?;
            let result = operation.changes.iter().try_for_each(|change| {
                progress.check().map_err(|error| error.to_string())?;
                progress.set_name(&change.name);
                platform::drive_change(change.action, &change.id, &change.name, &operation.source, &operation.parent)
            });
            let _ = tx.send(Msg::DriveUploaded(epoch));
            result?;
            Ok(("Done".into(), None))
        });
    }
}
