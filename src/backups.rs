//! Installed-app package backups. APK/split files only; never claims private-data access.
use super::*;
#[derive(Clone,Debug)]pub struct App {pub package:String,pub label:String,pub version:String,pub apks:Vec<PathBuf>,pub system:bool}
#[derive(Default)]pub struct State {pub requested:bool,pub apps:Vec<App>,pub error:Option<String>,pub query:String,pub show_system:bool}
pub fn write(app:&App,dir:&Path,p:&Progress)->Result<PathBuf,String>{
 use std::io::{Read,Write};
 if app.apks.is_empty(){return Err("This app has no readable APK files".into());}
 std::fs::create_dir_all(dir).map_err(|e|e.to_string())?;
 let pkg=app.package.chars().map(|c|if c.is_ascii_alphanumeric()||c=='.'||c=='_'{c}else{'_'}).collect::<String>();
 let dest=archive::unique_path(&dir.join(format!("{pkg}.apks")));let tmp=dest.with_extension("apks.partial");
 let result=(||{
  let total=app.apks.iter().try_fold(0u64,|n,f|std::fs::metadata(f).map(|m|n+m.len())).map_err(|e|e.to_string())?;
  p.total.store(total,Ordering::Relaxed);p.done.store(0,Ordering::Relaxed);
  let f=std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(|e|e.to_string())?;
  let mut zip=zip::ZipWriter::new(f);let options=zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
  let mut buf=vec![0;256*1024];
  for (k,apk) in app.apks.iter().enumerate(){p.check().map_err(|e|e.to_string())?;let name=if k==0{"base.apk".to_string()}else{format!("split_{k}.apk")};p.set_name(&name);zip.start_file(name,options).map_err(|e|e.to_string())?;let mut f=std::fs::File::open(apk).map_err(|e|e.to_string())?;
   loop{p.check().map_err(|e|e.to_string())?;let n=f.read(&mut buf).map_err(|e|e.to_string())?;if n==0{break;}zip.write_all(&buf[..n]).map_err(|e|e.to_string())?;p.done.fetch_add(n as u64,Ordering::Relaxed);}
  }
  zip.start_file("archbox-backup.txt",options).map_err(|e|e.to_string())?;write!(zip,"ArchComp app package backup\nPackage: {}\nLabel: {}\nVersion: {}\nPrivate app data is not included.\n",app.package,app.label,app.version).map_err(|e|e.to_string())?;
  zip.finish().map_err(|e|e.to_string())?.sync_all().map_err(|e|e.to_string())?;
  std::fs::rename(&tmp,&dest).map_err(|e|e.to_string())?;Ok(dest.clone())
 })();if result.is_err(){let _=std::fs::remove_file(&tmp);}result
}
impl ArcBox {
 pub(crate) fn backups_screen(&mut self,ui:&mut Ui,t:&Theme){
  if pref(ui,t,"Back up settings","Export interface and controller settings",None){let dest=PathBuf::from(&self.s.backup_dir);match backup_settings(&self.s,&dest){Ok(p)=>self.toast(format!("Settings saved: {}",p.display())),Err(e)=>self.toast(e)}}
  if pref(ui,t,"App package backups","Enable backups of installed APKs and splits",Some(self.s.app_backups)){self.s.app_backups=!self.s.app_backups;self.s.save();}
  if !self.s.app_backups {return;}
  if !self.backups.requested {self.backups.requested=true;let tx=self.tx.clone();let ctx=self.ctx.clone();std::thread::spawn(move||{let _=tx.send(Msg::InstalledApps(platform::installed_apps()));ctx.request_repaint();});}

  let dir=self.s.backup_dir.clone();
  if pref(ui,t,"Backup folder",&dir,None){let mut cur=PathBuf::from(&dir);while !cur.is_dir() && cur.pop(){}if !cur.is_dir(){cur=PathBuf::from(STORAGE);}self.dialog=Dialog::Pick(Box::new(FolderPick{cur,then:PickFor::BackupDirectory}));}
  if pref(ui,t,"Browse saved backups","Install, share or delete saved backups using the file list",None){let path=PathBuf::from(&dir);let _=std::fs::create_dir_all(&path);self.screen=Screen::Browser;self.navigate(Loc::Fs(path));}
  if pref(ui,t,"Refresh installed apps","Reload apps installed on this device",None){self.backups.requested=false;}
  if pref(ui,t,"Show system apps","Include packages supplied with Android",Some(self.backups.show_system)){self.backups.show_system=!self.backups.show_system;}
  if pref(ui,t,"Find an app",if self.backups.query.is_empty(){"App name or package"}else{&self.backups.query},None){self.menu_open_time=ui.input(|i|i.time);self.dialog=Dialog::Input{title:"Find an app".into(),text:self.backups.query.clone(),purpose:InputFor::AppFilter,target:String::new()};}
  if let Some(e)=&self.backups.error {pref(ui,t,"Cannot list installed apps",e,None);}
  if self.backups.apps.is_empty() && self.backups.error.is_none(){pref(ui,t,"Loading apps","",None);}
  let query=self.backups.query.to_lowercase();let mut backup=None;
  for app in &self.backups.apps {
   if !self.backups.show_system && app.system {continue;}if !app.label.to_lowercase().contains(&query)&&!app.package.to_lowercase().contains(&query){continue;}
   if pref(ui,t,&app.label,&format!("{} · {} · Back up",app.package,app.version),None){backup=Some(app.clone());}
  }
  if let Some(app)=backup {let dest=PathBuf::from(dir);self.run("Backing up app","Copying app packages",false,move|p|{let out=write(&app,&dest,p)?;Ok((format!("Backup saved: {}",out.display()),None))});}
 }
}
#[cfg(test)]mod tests {use super::*;#[test]fn backs_up_all_splits_and_can_restore_plan(){let dir=std::env::temp_dir().join("arcbox-app-backup-test");std::fs::create_dir_all(&dir).unwrap();let base=dir.join("base.apk");let split=dir.join("config.apk");std::fs::write(&base,b"base").unwrap();std::fs::write(&split,b"split").unwrap();let app=App{package:"org.example.app".into(),label:"Example".into(),version:"1".into(),apks:vec![base,split],system:false};let out=write(&app,&dir,&Progress::default()).unwrap();let plan=bundle::plan(&out,&["arm64-v8a".into()]).unwrap();assert_eq!(plan.parts.len(),2);assert_eq!(plan.base,"base.apk");let mut z=zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();let mut b=String::new();std::io::Read::read_to_string(&mut z.by_name("split_1.apk").unwrap(),&mut b).unwrap();assert_eq!(b,"split");let _=std::fs::remove_file(out);}}
