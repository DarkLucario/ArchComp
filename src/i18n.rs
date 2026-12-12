//! Offline localization. File names, paths and user input never pass through this catalog.
use std::{borrow::Cow,collections::HashMap,sync::{LazyLock,OnceLock,atomic::{AtomicUsize,Ordering}}};
struct Locale {code:&'static str,name:&'static str,messages:HashMap<&'static str,&'static str>}
static LOCALES:LazyLock<Vec<Locale>>=LazyLock::new(||{
 let keys:Vec<&str>=include_str!("../assets/locales/keys.txt").trim_start_matches('\u{feff}').trim().split('|').collect();
 include_str!("../assets/locales/catalog.txt").trim_start_matches('\u{feff}').lines().map(|line|{let mut fields=line.split('|');let code=fields.next().unwrap();let name=fields.next().unwrap();let values:Vec<_>=fields.collect();assert_eq!(values.len(),keys.len(),"Incomplete locale {code}");{
 let mut messages:HashMap<_,_>=keys.iter().copied().zip(values).collect();
 let extra_keys:Vec<_>=include_str!("../assets/locales/extra-keys.txt").trim_start_matches('\u{feff}').trim().split('|').collect();
 let line=include_str!("../assets/locales/extra-catalog.txt").trim_start_matches('\u{feff}').lines().find(|line|line.split('|').next()==Some(code)).expect("Missing extended locale");
 let values:Vec<_>=line.split('|').skip(1).collect();assert_eq!(values.len(),extra_keys.len());messages.extend(extra_keys.into_iter().zip(values));
 Locale{code,name,messages}
}}).collect()
});
static CURRENT:AtomicUsize=AtomicUsize::new(0);
static SYSTEM:OnceLock<String>=OnceLock::new();
pub fn names()->Vec<&'static str>{std::iter::once("Default").chain(LOCALES.iter().map(|l|l.name)).collect()}
pub fn count()->usize{LOCALES.len()}
fn locale_index(code:&str)->usize{
 let code=code.replace('_',"-");let code=if code=="in"{"id"}else{&code};
 LOCALES.iter().position(|l|l.code.eq_ignore_ascii_case(code)).or_else(||{
 if code.starts_with("zh"){return LOCALES.iter().position(|l|l.code==if code.contains("TW")||code.contains("Hant")||code.contains("HK"){"zh-TW"}else{"zh-CN"});}
 LOCALES.iter().position(|l|l.code.split('-').next()==code.split('-').next())
 }).unwrap_or(0)
}
pub fn set_language(selection:u8){let index=if selection==0{locale_index(SYSTEM.get_or_init(crate::platform::system_language))}else{(selection as usize-1).min(LOCALES.len()-1)};CURRENT.store(index,Ordering::Relaxed);}
pub fn translation<'a>(code:&str,text:&'a str)->Cow<'a,str>{lookup(locale_index(code),text)}
fn lookup(index:usize,text:&str)->Cow<'_,str>{
 if index==0{return Cow::Borrowed(text);}
 let messages=&LOCALES[index].messages;
 if let Some(value)=messages.get(text){return Cow::Borrowed(value);}
 let word=|key:&str|messages.get(key).copied().unwrap_or(key).to_string();
 let phrase=match text {
  "ZIP encryption"=>Some(format!("ZIP — {}",word("Encryption"))),
  "Encrypt 7z file names"=>Some(format!("7z — {}",word("Encrypt names"))),
  "7z archive solid mode"=>Some(format!("7z — {}",word("Solid mode"))),
  "7z compression level"=>Some(format!("7z — {}",word("Compression level"))),
  "ZIP compression level"=>Some(format!("ZIP — {}",word("Compression level"))),
  "7z archive compression method"=>Some(format!("7z — {}",word("Compression method"))),
  "Direct open files from archives"=>Some(format!("{} — {}",word("Direct open"),word("In archives"))),
  "Force allow all compression levels"=>Some(format!("{} — {}",word("Compression"),word("All levels"))),
  "Combine operations by pipe"=>Some(word("Combined TAR streams")),
  "Default character encoding"=>Some(format!("{} — {}",word("Default"),word("Encoding"))),
  "Type of root access"|"Root mode"=>Some(word("Root access")),
  "Use for Android/[data|obb]"=>Some(format!("{} — Android/data, Android/obb",word("Root access"))),
  "Fix SELinux context"=>Some(word("SELinux context")),
  "Show \"..\""=>Some("..".into()),
  "APK file icons"=>Some(format!("APK — {}",word("Icons"))),
  "Square thumbnails"=>Some(format!("{} — {}",word("Thumbnails"),word("Square"))),
  "Thumbnails in archives"=>Some(format!("{} — {}",word("Thumbnails"),word("In archives"))),
  "Filesystem icon theme"|"File System Icon Theme"=>Some(format!("{} — {}",word("Icons"),word("Interface"))),
  "Custom background"=>Some(format!("{} — {}",word("Custom"),word("Background"))),
  "Hide status bar"=>Some(format!("{} — {}",word("Hide"),word("Status bar"))),
  "Semi-transparent FAB"=>Some(format!("{} — {}",word("Semi-transparent"),word("Floating action button"))),
  "Reset settings"=>Some(format!("{} — {}",word("Reset"),word("Settings"))),
  "Folder operation"=>Some(word("File operations")),
  _=>None,
 };
 if let Some(value)=phrase{return Cow::Owned(value);}
 if let Some(kind)=text.strip_suffix(" icon color") {return Cow::Owned(format!("{} — {} — {}",word(kind),word("Icons"),word("Color")));}
 if text=="Toolbar color"{return Cow::Owned(format!("{} — {}",word("Toolbar"),word("Color")));}
 if let Some(kind)=text.strip_prefix("Custom ").and_then(|s|s.strip_suffix(" icon")){return Cow::Owned(format!("{} — {} — {}",word("Custom"),word(kind),word("Icons")));}
 if let Some(kind)=text.strip_prefix("Reset ").and_then(|s|s.strip_suffix(" icon")){return Cow::Owned(format!("{} — {} — {}",word("Reset"),word(kind),word("Icons")));}
 if let Some(label)=text.strip_suffix(':'){if let Some(value)=messages.get(label){return Cow::Owned(format!("{value}:"));}}
 if text.len()>1 && text.bytes().all(|c|!c.is_ascii_lowercase()) {let title=text.to_ascii_lowercase();if let Some((_,value))=messages.iter().find(|(key,_)|key.to_ascii_lowercase()==title){return Cow::Borrowed(value);}}
 for prefix in ["Rename: ","Search: "]{if let Some(rest)=text.strip_prefix(prefix){let label=prefix.trim_end_matches(": ");if let Some(value)=messages.get(label){return Cow::Owned(format!("{value}: {rest}"));}}}
 for (prefix,key) in [("PDF ","Thumbnails"),("Video ","Thumbnails")] {if text==format!("{prefix}{key}"){if let Some(value)=messages.get(key){return Cow::Owned(format!("{} — {value}",word(prefix.trim())));}}}
 if text=="Root"{if let Some(value)=messages.get("ROOT"){return Cow::Borrowed(value);}}
 Cow::Borrowed(text)
}
pub fn visual(text:&str)->Cow<'_,str>{
 if text.chars().any(|c|matches!(c as u32,0xfb50..=0xfdff|0xfe70..=0xfeff)){return Cow::Borrowed(text);}
 if !text.chars().any(|c|matches!(c as u32,0x0600..=0x08ff)){return Cow::Borrowed(text);}
 let shaped=arabic_reshaper::arabic_reshape(text);
 let bidi=unicode_bidi::BidiInfo::new(&shaped,None);
 let result=bidi.paragraphs.iter().map(|p|bidi.reorder_line(p,p.range.clone()).into_owned()).collect::<String>();
 Cow::Owned(result)
}
pub fn tr(text:&str)->Cow<'_,str>{let translated=lookup(CURRENT.load(Ordering::Relaxed),text);match visual(&translated){Cow::Owned(s)=>Cow::Owned(s),Cow::Borrowed(_)=>translated}}
#[cfg(test)]mod tests{use super::*;#[test]fn all_reference_languages_have_core_catalogs(){assert_eq!(count(),34);assert!(LOCALES.iter().all(|l|l.messages.len()==105));assert_eq!(translation("fr","Settings"),"Paramètres");assert_eq!(translation("zh-Hant","Open"),"開啟");assert_eq!(translation("in","Copy"),"Salin");assert_eq!(translation("de","untouched-file.zip"),"untouched-file.zip");assert_eq!(translation("es","Rename: my file.txt"),"Renombrar: my file.txt");}}

#[cfg(test)]mod rtl_tests{use super::*;#[test]fn rtl_is_for_display_only(){let input="مرحبا ZIP 123";let display=visual(input);assert_ne!(display,input);assert!(display.contains("ZIP 123"));assert_eq!(visual("sample-file.zip"),"sample-file.zip");assert_eq!(visual(&display),display);assert_eq!(input,"مرحبا ZIP 123");}}

/// Title case for English UI headings only; filenames and descriptions use tr directly.
pub fn title(text:&str)->Cow<'_,str>{
 let translated=tr(text);
 if CURRENT.load(Ordering::Relaxed)!=0{return translated;}
 let (heading,suffix)=translated.split_once(':').map(|(a,b)|(a,format!(":{b}"))).unwrap_or((&translated,String::new()));
 let mut boundary=true;let mut result=String::new();
 for c in heading.chars(){
  if boundary && c.is_ascii_lowercase(){result.push(c.to_ascii_uppercase());}else{result.push(c);}
  boundary=c.is_whitespace() || c=='-';
 }
 result.push_str(&suffix);Cow::Owned(result)
}
