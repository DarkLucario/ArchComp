//! Android platform calls via JNI (no Java code shipped).
use jni::objects::{JObject, JString, JValue};
use jni::{JNIEnv, JavaVM};

type JR<T> = Result<T, jni::errors::Error>;

fn vm() -> JavaVM {
    let ctx = ndk_context::android_context();
    unsafe { JavaVM::from_raw(ctx.vm().cast()) }.expect("vm")
}
fn activity<'a>() -> JObject<'a> {
    crate::android_app().map(|app|unsafe{JObject::from_raw(app.activity_as_ptr().cast())}).unwrap_or_else(JObject::null)
}

fn with_env<T>(f: impl FnOnce(&mut JNIEnv) -> JR<T>) -> Result<T, String> {
    let _app_guard=crate::android_app();
    let vm = vm();
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let r = env.with_local_frame(64, |env| f(env));
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    r.map_err(|e| e.to_string())
}

fn jstring(env: &mut JNIEnv, o: JObject) -> JR<String> {
    if o.is_null() {
        return Ok(String::new());
    }
    let s = JString::from(o);
    let r: String = env.get_string(&s)?.into();
    Ok(r)
}

fn pkg_name(env: &mut JNIEnv) -> JR<String> {
    let n = env.call_method(activity(), "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
    jstring(env, n)
}

pub fn has_storage_access() -> bool {
    with_env(|env| env.call_static_method("android/os/Environment", "isExternalStorageManager", "()Z", &[])?.z()).unwrap_or(false)
}

fn start(env: &mut JNIEnv, intent: &JObject) -> JR<()> {
    env.call_method(intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1000_0000)])?;
    env.call_method(activity(), "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(intent)])?;
    Ok(())
}

fn intent<'a>(env: &mut JNIEnv<'a>, action: &str) -> JR<JObject<'a>> {
    let a = env.new_string(action)?;
    env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&a)])
}

fn parse_uri<'a>(env: &mut JNIEnv<'a>, s: &str) -> JR<JObject<'a>> {
    let js = env.new_string(s)?;
    env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&js)])?.l()
}

pub fn request_storage_access() {
    let ok = with_env(|env| {
        let p = pkg_name(env)?;
        let i = intent(env, "android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION")?;
        let u = parse_uri(env, &format!("package:{p}"))?;
        env.call_method(&i, "setData", "(Landroid/net/Uri;)Landroid/content/Intent;", &[JValue::Object(&u)])?;
        start(env, &i)
    });
    if ok.is_err() {
        let _ = with_env(|env| {
            let i = intent(env, "android.settings.MANAGE_ALL_FILES_ACCESS_PERMISSION")?;
            start(env, &i)
        });
    }
}

pub fn mime_for(path: &str) -> String {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    with_env(|env| {
        let m = env.call_static_method("android/webkit/MimeTypeMap", "getSingleton", "()Landroid/webkit/MimeTypeMap;", &[])?.l()?;
        let e = env.new_string(&ext)?;
        let t = env.call_method(&m, "getMimeTypeFromExtension", "(Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&e)])?.l()?;
        jstring(env, t)
    })
    .ok()
    .filter(|s| !s.is_empty())
    .unwrap_or_else(|| "*/*".into())
}

/// Find a content:// URI for a file path through MediaStore (works with all-files access).
fn content_uri<'a>(env: &mut JNIEnv<'a>, path: &str) -> JR<JObject<'a>> {
    let vol = env.new_string("external")?;
    let base = env
        .call_static_method("android/provider/MediaStore$Files", "getContentUri", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&vol)])?
        .l()?;
    let resolver = env.call_method(activity(), "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
    let id_col = env.new_string("_id")?;
    let proj = env.new_object_array(1, "java/lang/String", &id_col)?;
    let sel = env.new_string("_data=?")?;
    let p = env.new_string(path)?;
    let args = env.new_object_array(1, "java/lang/String", &p)?;
    let null = JObject::null();
    let cur = env
        .call_method(
            &resolver,
            "query",
            "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;",
            &[JValue::Object(&base), JValue::Object(&proj), JValue::Object(&sel), JValue::Object(&args), JValue::Object(&null)],
        )?
        .l()?;
    let mut id: i64 = -1;
    if !cur.is_null() {
        if env.call_method(&cur, "moveToFirst", "()Z", &[])?.z()? {
            id = env.call_method(&cur, "getLong", "(I)J", &[JValue::Int(0)])?.j()?;
        }
        env.call_method(&cur, "close", "()V", &[])?;
    }
    if id >= 0 {
        return env.call_static_method("android/content/ContentUris", "withAppendedId", "(Landroid/net/Uri;J)Landroid/net/Uri;", &[JValue::Object(&base), JValue::Long(id)])?.l();
    }
    // insert into MediaStore so other apps can be granted access
    let cv = env.new_object("android/content/ContentValues", "()V", &[])?;
    let k = env.new_string("_data")?;
    env.call_method(&cv, "put", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&k), JValue::Object(&p)])?;
    let ins = env.call_method(&resolver, "insert", "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;", &[JValue::Object(&base), JValue::Object(&cv)]);
    match ins.and_then(|v| v.l()) {
        Ok(u) if !u.is_null() => Ok(u),
        _ => {
            let _ = env.exception_clear();
            // last resort: file:// with StrictMode file-uri checks relaxed
            let lax = env.get_static_field("android/os/StrictMode$VmPolicy", "LAX", "Landroid/os/StrictMode$VmPolicy;")?.l()?;
            env.call_static_method("android/os/StrictMode", "setVmPolicy", "(Landroid/os/StrictMode$VmPolicy;)V", &[JValue::Object(&lax)])?;
            parse_uri(env, &format!("file://{path}"))
        }
    }
}

pub fn open_file(path: &str) -> Result<(), String> {
    let mime = mime_for(path);
    with_env(|env| {
        let i = intent(env, "android.intent.action.VIEW")?;
        let u = content_uri(env, path)?;
        let m = env.new_string(&mime)?;
        env.call_method(&i, "setDataAndType", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&u), JValue::Object(&m)])?;
        env.call_method(&i, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(1)])?;
        let t = env.new_string("Open with")?;
        let c = env
            .call_static_method("android/content/Intent", "createChooser", "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;", &[JValue::Object(&i), JValue::Object(&t)])?
            .l()?;
        start(env, &c)
    })
}

pub fn share_files(paths: &[String]) -> Result<(), String> {
    with_env(|env| {
        let multi = paths.len() > 1;
        let i = intent(env, if multi { "android.intent.action.SEND_MULTIPLE" } else { "android.intent.action.SEND" })?;
        let mime = if multi { "*/*".to_string() } else { mime_for(&paths[0]) };
        let m = env.new_string(&mime)?;
        env.call_method(&i, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&m)])?;
        let key = env.new_string("android.intent.extra.STREAM")?;
        if multi {
            let list = env.new_object("java/util/ArrayList", "()V", &[])?;
            for p in paths {
                let u = content_uri(env, p)?;
                env.call_method(&list, "add", "(Ljava/lang/Object;)Z", &[JValue::Object(&u)])?;
            }
            env.call_method(&i, "putParcelableArrayListExtra", "(Ljava/lang/String;Ljava/util/ArrayList;)Landroid/content/Intent;", &[JValue::Object(&key), JValue::Object(&list)])?;
        } else {
            let u = content_uri(env, &paths[0])?;
            env.call_method(&i, "putExtra", "(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;", &[JValue::Object(&key), JValue::Object(&u)])?;
        }
        env.call_method(&i, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(1)])?;
        let t = env.new_string("Share")?;
        let c = env
            .call_static_method("android/content/Intent", "createChooser", "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;", &[JValue::Object(&i), JValue::Object(&t)])?
            .l()?;
        start(env, &c)
    })
}

pub fn finish() {
    if let Some(app)=crate::android_app(){app.run_on_java_main_thread(Box::new(||{if let Err(e)=with_env(|env|{env.call_method(activity(),"finishAndRemoveTask","()V",&[])?;Ok(())}){log::error!("Cannot close Activity: {e}");}}));}
}

pub fn version_name() -> String {
    with_env(|env| {
        let pm = env.call_method(activity(), "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
        let n = env.call_method(activity(), "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
        let pi = env.call_method(&pm, "getPackageInfo", "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;", &[JValue::Object(&n), JValue::Int(0)])?.l()?;
        let v = env.get_field(&pi, "versionName", "Ljava/lang/String;")?.l()?;
        jstring(env, v)
    })
    .unwrap_or_default()
}

/// Path passed in by another app ("Open with"), copying content:// streams into the cache dir.
pub fn launch_file(cache: &std::path::Path) -> Option<String> {
    let (scheme, path, uri_s, name) = with_env(|env| {
        let i = env.call_method(activity(), "getIntent", "()Landroid/content/Intent;", &[])?.l()?;
        if i.is_null() {
            return Ok((String::new(), String::new(), String::new(), String::new()));
        }
        let u = env.call_method(&i, "getData", "()Landroid/net/Uri;", &[])?.l()?;
        if u.is_null() {
            return Ok((String::new(), String::new(), String::new(), String::new()));
        }
        let sch = env.call_method(&u, "getScheme", "()Ljava/lang/String;", &[])?.l()?;
        let sch = jstring(env, sch)?;
        let p = env.call_method(&u, "getPath", "()Ljava/lang/String;", &[])?.l()?;
        let p = jstring(env, p)?;
        let us = env.call_method(&u, "toString", "()Ljava/lang/String;", &[])?.l()?;
        let us = jstring(env, us)?;
        let ls = env.call_method(&u, "getLastPathSegment", "()Ljava/lang/String;", &[])?.l()?;
        let ls = jstring(env, ls)?;
        Ok((sch, p, us, ls))
    })
    .ok()?;
    if scheme == "file" {
        return Some(path);
    }
    if scheme != "content" {
        return None;
    }
    // try to resolve to a real path first
    if let Some(i) = path.find("/storage/") {
        let p = &path[i..];
        if std::path::Path::new(p).exists() {
            return Some(p.to_string());
        }
    }
    let fd = with_env(|env| {
        let resolver = env.call_method(activity(), "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
        let u = parse_uri(env, &uri_s)?;
        let mode = env.new_string("r")?;
        let pfd = env
            .call_method(&resolver, "openFileDescriptor", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;", &[JValue::Object(&u), JValue::Object(&mode)])?
            .l()?;
        env.call_method(&pfd, "detachFd", "()I", &[])?.i()
    })
    .ok()?;
    use std::os::fd::FromRawFd;
    let mut src = unsafe { std::fs::File::from_raw_fd(fd) };
    let name = name.rsplit('/').next().unwrap_or("archive").replace(':', "_");
    let _ = std::fs::create_dir_all(cache);
    let dst = cache.join(if name.is_empty() { "archive".into() } else { name });
    let mut out = std::fs::File::create(&dst).ok()?;
    std::io::copy(&mut src, &mut out).ok()?;
    Some(dst.to_string_lossy().to_string())
}

// ------------------------------------------------------------------ system bars

/// System bar insets in pixels (left, top, right, bottom) for the activity window.
pub fn insets() -> Option<(f32, f32, f32, f32)> {
    with_env(|env| {
        let win = env.call_method(activity(), "getWindow", "()Landroid/view/Window;", &[])?.l()?;
        let decor = env.call_method(&win, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
        let wi = env.call_method(&decor, "getRootWindowInsets", "()Landroid/view/WindowInsets;", &[])?.l()?;
        if wi.is_null() {
            return Ok(None);
        }
        let l = env.call_method(&wi, "getSystemWindowInsetLeft", "()I", &[])?.i()?;
        let t = env.call_method(&wi, "getSystemWindowInsetTop", "()I", &[])?.i()?;
        let r = env.call_method(&wi, "getSystemWindowInsetRight", "()I", &[])?.i()?;
        let b = env.call_method(&wi, "getSystemWindowInsetBottom", "()I", &[])?.i()?;
        Ok(Some((l as f32, t as f32, r as f32, b as f32)))
    })
    .ok()
    .flatten()
}

// ------------------------------------------------------------------ APK files

pub struct ApkInfo {
    pub pkg: String,
    pub version: String,
    pub label: String,
    pub rgba: Vec<u8>,
    pub px: usize,
}

/// Read an APK file's package name, version, label and (if px > 0) its icon as premultiplied RGBA.
pub fn apk_info(path:&str,px:i32)->Option<ApkInfo>{apk_info_with_splits(path,px,&[])}
pub fn apk_info_with_splits(path: &str, px: i32,splits:&[String]) -> Option<ApkInfo> {
    with_env(|env| {
        let pm = env.call_method(activity(), "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
        let p = env.new_string(path)?;
        let pi = env
            .call_method(&pm, "getPackageArchiveInfo", "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;", &[JValue::Object(&p), JValue::Int(0)])?
            .l()?;
        if pi.is_null() {
            return Ok(None);
        }
        let pkg = env.get_field(&pi, "packageName", "Ljava/lang/String;")?.l()?;
        let pkg = jstring(env, pkg)?;
        let vn = env.get_field(&pi, "versionName", "Ljava/lang/String;")?.l()?;
        let version = jstring(env, vn)?;
        let ai = env.get_field(&pi, "applicationInfo", "Landroid/content/pm/ApplicationInfo;")?.l()?;
        let mut label = String::new();
        let mut rgba = vec![];
        if !ai.is_null() {
            // point the ApplicationInfo at the file so resources (icon, label) load from it
            env.set_field(&ai, "sourceDir", "Ljava/lang/String;", JValue::Object(&p))?;
            env.set_field(&ai, "publicSourceDir", "Ljava/lang/String;", JValue::Object(&p))?;
            if !splits.is_empty(){
                let a=env.new_object_array(splits.len() as i32,"java/lang/String",JObject::null())?;
                for (k,s) in splits.iter().enumerate(){let p=env.new_string(s)?;env.set_object_array_element(&a,k as i32,&p)?;}
                env.set_field(&ai,"splitSourceDirs","[Ljava/lang/String;",JValue::Object(&a))?;
                env.set_field(&ai,"splitPublicSourceDirs","[Ljava/lang/String;",JValue::Object(&a))?;
            }
            let l = env.call_method(&ai, "loadLabel", "(Landroid/content/pm/PackageManager;)Ljava/lang/CharSequence;", &[JValue::Object(&pm)])?.l()?;
            if !l.is_null() {
                let s = env.call_method(&l, "toString", "()Ljava/lang/String;", &[])?.l()?;
                label = jstring(env, s)?;
            }
            if px > 0 {
                let d = env.call_method(&ai, "loadIcon", "(Landroid/content/pm/PackageManager;)Landroid/graphics/drawable/Drawable;", &[JValue::Object(&pm)])?.l()?;
                if !d.is_null() {
                    let cfg = env.get_static_field("android/graphics/Bitmap$Config", "ARGB_8888", "Landroid/graphics/Bitmap$Config;")?.l()?;
                    let bmp = env
                        .call_static_method("android/graphics/Bitmap", "createBitmap", "(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;", &[JValue::Int(px), JValue::Int(px), JValue::Object(&cfg)])?
                        .l()?;
                    let canvas = env.new_object("android/graphics/Canvas", "(Landroid/graphics/Bitmap;)V", &[JValue::Object(&bmp)])?;
                    env.call_method(&d, "setBounds", "(IIII)V", &[JValue::Int(0), JValue::Int(0), JValue::Int(px), JValue::Int(px)])?;
                    env.call_method(&d, "draw", "(Landroid/graphics/Canvas;)V", &[JValue::Object(&canvas)])?;
                    let mut buf = vec![0u8; (px * px * 4) as usize];
                    let bb = unsafe { env.new_direct_byte_buffer(buf.as_mut_ptr(), buf.len())? };
                    env.call_method(&bmp, "copyPixelsToBuffer", "(Ljava/nio/Buffer;)V", &[JValue::Object(&bb)])?;
                    env.call_method(&bmp, "recycle", "()V", &[])?;
                    rgba = buf;
                }
            }
        }
        Ok(Some(ApkInfo { pkg, version, label, rgba, px: px.max(0) as usize }))
    })
    .ok()
    .flatten()
}

pub fn is_installed(pkg: &str) -> bool {
    with_env(|env| {
        let pm = env.call_method(activity(), "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
        let p = env.new_string(pkg)?;
        env.call_method(&pm, "getPackageInfo", "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;", &[JValue::Object(&p), JValue::Int(0)])?.l()?;
        Ok(())
    })
    .is_ok()
}

/// Hand an APK to the system package installer. If ArchBox is not yet allowed to
/// install apps, opens that settings page instead and returns an explanation.
pub fn install_apk(path: &str) -> Result<(), String> {
    let allowed = with_env(|env| {
        let pm = env.call_method(activity(), "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
        env.call_method(&pm, "canRequestPackageInstalls", "()Z", &[])?.z()
    })
    .unwrap_or(true);
    if !allowed {
        let _ = with_env(|env| {
            let p = pkg_name(env)?;
            let i = intent(env, "android.settings.MANAGE_UNKNOWN_APP_SOURCES")?;
            let u = parse_uri(env, &format!("package:{p}"))?;
            env.call_method(&i, "setData", "(Landroid/net/Uri;)Landroid/content/Intent;", &[JValue::Object(&u)])?;
            start(env, &i)
        });
        return Err("Allow ArchComp to install unknown apps on the screen that just opened, then tap Install again.".into());
    }
    with_env(|env| {
        let i = intent(env, "android.intent.action.VIEW")?;
        let u = content_uri(env, path)?;
        let m = env.new_string("application/vnd.android.package-archive")?;
        env.call_method(&i, "setDataAndType", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&u), JValue::Object(&m)])?;
        env.call_method(&i, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(1)])?;
        start(env, &i)
    })
}

pub fn uninstall(pkg: &str) -> Result<(), String> {
    with_env(|env| {
        let i = intent(env, "android.intent.action.DELETE")?;
        let u = parse_uri(env, &format!("package:{pkg}"))?;
        env.call_method(&i, "setData", "(Landroid/net/Uri;)Landroid/content/Intent;", &[JValue::Object(&u)])?;
        start(env, &i)
    })
}

// ------------------------------------------------------------------ split APK install (PackageInstaller session)

fn exc_msg(env: &mut JNIEnv) -> String {
    if env.exception_check().unwrap_or(false) {
        if let Ok(ex) = env.exception_occurred() {
            let _ = env.exception_clear();
            if let Ok(s) = env.call_method(&ex, "toString", "()Ljava/lang/String;", &[]).and_then(|v| v.l()) {
                if let Ok(m) = jstring(env, s) {
                    return m;
                }
            }
        }
        let _ = env.exception_clear();
    }
    "unknown error".into()
}

pub fn can_install() -> bool {
    with_env(|env| {
        let pm = env.call_method(activity(), "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
        env.call_method(&pm, "canRequestPackageInstalls", "()Z", &[])?.z()
    })
    .unwrap_or(true)
}

pub fn open_unknown_sources() {
    let _ = with_env(|env| {
        let p = pkg_name(env)?;
        let i = intent(env, "android.settings.MANAGE_UNKNOWN_APP_SOURCES")?;
        let u = parse_uri(env, &format!("package:{p}"))?;
        env.call_method(&i, "setData", "(Landroid/net/Uri;)Landroid/content/Intent;", &[JValue::Object(&u)])?;
        start(env, &i)
    });
}

/// Device ABIs in preference order, e.g. ["arm64-v8a", "armeabi-v7a", "armeabi"].
pub fn supported_abis() -> Vec<String> {
    with_env(|env| {
        let arr = env.get_static_field("android/os/Build", "SUPPORTED_ABIS", "[Ljava/lang/String;")?.l()?;
        let arr = jni::objects::JObjectArray::from(arr);
        let n = env.get_array_length(&arr)?;
        let mut v = vec![];
        for i in 0..n {
            let e = env.get_object_array_element(&arr, i)?;
            v.push(jstring(env, e)?);
        }
        Ok(v)
    })
    .unwrap_or_else(|_| vec!["arm64-v8a".into()])
}

/// Package name and version code of an APK file.
pub fn apk_id(path: &str) -> Option<(String, i64)> {
    with_env(|env| {
        let pm = env.call_method(activity(), "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
        let p = env.new_string(path)?;
        let pi = env
            .call_method(&pm, "getPackageArchiveInfo", "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;", &[JValue::Object(&p), JValue::Int(0)])?
            .l()?;
        if pi.is_null() {
            return Ok(None);
        }
        let pkg = env.get_field(&pi, "packageName", "Ljava/lang/String;")?.l()?;
        let pkg = jstring(env, pkg)?;
        let vc = env.call_method(&pi, "getLongVersionCode", "()J", &[])?.j()?;
        Ok(Some((pkg, vc)))
    })
    .ok()
    .flatten()
}

/// Installed version code of a package, if installed.
pub fn installed_version(pkg: &str) -> Option<i64> {
    with_env(|env| {
        let pm = env.call_method(activity(), "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
        let p = env.new_string(pkg)?;
        let pi = env.call_method(&pm, "getPackageInfo", "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;", &[JValue::Object(&p), JValue::Int(0)])?.l()?;
        env.call_method(&pi, "getLongVersionCode", "()J", &[])?.j()
    })
    .ok()
}

/// Create an install session, stream every part into it and commit it.
/// `feed(i, write)` must write part i's bytes through `write`.
/// Returns the session id; the user still has to confirm (see `confirm_session`).
pub fn session_install(parts: &[(String, u64)], feed: &mut dyn FnMut(usize, &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<(), String>) -> Result<i32, String> {
    let vm = vm();
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let env = &mut *env;
    macro_rules! tryj {
        ($e:expr) => {
            match $e {
                Ok(v) => v,
                Err(_) => return Err(exc_msg(env)),
            }
        };
    }
    let pm = tryj!(env.call_method(activity(), "getPackageManager", "()Landroid/content/pm/PackageManager;", &[]).and_then(|v| v.l()));
    let installer = tryj!(env.call_method(&pm, "getPackageInstaller", "()Landroid/content/pm/PackageInstaller;", &[]).and_then(|v| v.l()));
    let params = tryj!(env.new_object("android/content/pm/PackageInstaller$SessionParams", "(I)V", &[JValue::Int(1)]));
    let total: i64 = parts.iter().map(|p| p.1 as i64).sum();
    let _ = env.call_method(&params, "setSize", "(J)V", &[JValue::Long(total)]);
    let id = tryj!(env.call_method(&installer, "createSession", "(Landroid/content/pm/PackageInstaller$SessionParams;)I", &[JValue::Object(&params)]).and_then(|v| v.i()));
    let session = tryj!(env.call_method(&installer, "openSession", "(I)Landroid/content/pm/PackageInstaller$Session;", &[JValue::Int(id)]).and_then(|v| v.l()));
    let abandon = |env: &mut JNIEnv, session: &JObject| {
        let _ = env.exception_clear();
        let _ = env.call_method(session, "abandon", "()V", &[]);
        let _ = env.exception_clear();
    };
    for (i, (name, size)) in parts.iter().enumerate() {
        let jn = tryj!(env.new_string(name));
        let os = match env.call_method(&session, "openWrite", "(Ljava/lang/String;JJ)Ljava/io/OutputStream;", &[JValue::Object(&jn), JValue::Long(0), JValue::Long(*size as i64)]).and_then(|v| v.l()) {
            Ok(o) => o,
            Err(_) => {
                let m = exc_msg(env);
                abandon(env, &session);
                return Err(m);
            }
        };
        let mut werr: Option<String> = None;
        {
            let mut write = |chunk: &[u8]| -> Result<(), String> {
                let arr = env.byte_array_from_slice(chunk).map_err(|e| e.to_string())?;
                let r = env.call_method(&os, "write", "([BII)V", &[JValue::Object(&arr), JValue::Int(0), JValue::Int(chunk.len() as i32)]);
                let _ = env.delete_local_ref(arr);
                r.map(|_| ()).map_err(|_| exc_msg(env))
            };
            if let Err(e) = feed(i, &mut write) {
                werr = Some(e);
            }
        }
        if werr.is_none() {
            if env.call_method(&session, "fsync", "(Ljava/io/OutputStream;)V", &[JValue::Object(&os)]).is_err() {
                werr = Some(exc_msg(env));
            }
        }
        let _ = env.call_method(&os, "close", "()V", &[]);
        let _ = env.exception_clear();
        let _ = env.delete_local_ref(os);
        let _ = env.delete_local_ref(jn);
        if let Some(e) = werr {
            abandon(env, &session);
            return Err(e);
        }
    }
    // status goes to a broadcast nobody listens to; we poll the session instead
    let pkg = tryj!(env.call_method(activity(), "getPackageName", "()Ljava/lang/String;", &[]).and_then(|v| v.l()));
    let act = tryj!(env.new_string("org.archcomp.archbox.INSTALL_STATUS"));
    let it = tryj!(env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&act)]));
    tryj!(env.call_method(&it, "setPackage", "(Ljava/lang/String;)Landroid/content/Intent;", &[JValue::Object(&pkg)]));
    let flags = 0x0200_0000 | 0x0800_0000; // FLAG_MUTABLE | FLAG_UPDATE_CURRENT
    let pi = tryj!(env
        .call_static_method("android/app/PendingIntent", "getBroadcast", "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;", &[JValue::Object(&activity()), JValue::Int(id), JValue::Object(&it), JValue::Int(flags)])
        .and_then(|v| v.l()));
    let sender = tryj!(env.call_method(&pi, "getIntentSender", "()Landroid/content/IntentSender;", &[]).and_then(|v| v.l()));
    if env.call_method(&session, "commit", "(Landroid/content/IntentSender;)V", &[JValue::Object(&sender)]).is_err() {
        let m = exc_msg(env);
        abandon(env, &session);
        return Err(m);
    }
    let _ = env.call_method(&session, "close", "()V", &[]);
    let _ = env.exception_clear();
    Ok(id)
}

/// Show the system "Install?" confirmation for a committed session.
pub fn confirm_session(id: i32) -> Result<(), String> {
    let vm = vm();
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let env = &mut *env;
    let r = (|| -> JR<()> {
        let i = intent(env, "android.content.pm.action.CONFIRM_INSTALL")?;
        let k = env.new_string("android.content.pm.extra.SESSION_ID")?;
        env.call_method(&i, "putExtra", "(Ljava/lang/String;I)Landroid/content/Intent;", &[JValue::Object(&k), JValue::Int(id)])?;
        start(env, &i)
    })();
    r.map_err(|_| exc_msg(env))
}

/// Whether an install session still exists (false once installed, failed or cancelled).
pub fn session_alive(id: i32) -> bool {
    with_env(|env| {
        let pm = env.call_method(activity(), "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
        let installer = env.call_method(&pm, "getPackageInstaller", "()Landroid/content/pm/PackageInstaller;", &[])?.l()?;
        let info = env.call_method(&installer, "getSessionInfo", "(I)Landroid/content/pm/PackageInstaller$SessionInfo;", &[JValue::Int(id)])?.l()?;
        Ok(!info.is_null())
    })
    .unwrap_or(false)
}

/// Reapply immersive flags after Android temporarily reveals system bars.
pub fn set_system_bars_hidden(hidden: bool) {
    if let Some(app) = crate::android_app() {
        app.run_on_java_main_thread(Box::new(move || {
            let result = with_env(|env| {
                let win = env.call_method(activity(), "getWindow", "()Landroid/view/Window;", &[])?.l()?;
                let decor = env.call_method(&win, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
                let controller = env.call_method(&win, "getInsetsController", "()Landroid/view/WindowInsetsController;", &[])?.l()?;
                if !controller.is_null() {
                    env.call_method(&controller, "setSystemBarsBehavior", "(I)V", &[JValue::Int(2)])?;
                    env.call_method(&controller, if hidden { "hide" } else { "show" }, "(I)V", &[JValue::Int(3)])?;
                }
                env.call_method(&decor, "setSystemUiVisibility", "(I)V", &[JValue::Int(if hidden { 0x1706 } else { 0 })])?;
                Ok(())
            });
            if let Err(e) = result { log::warn!("Cannot update system bars: {e}"); }
        }));
    }
}

/// Render small previews on the thumbnail worker, keeping the UI responsive.
pub fn media_thumbnail(path: &str, px: u32) -> Option<eframe::egui::ColorImage> {
    with_env(|env| {
        let name = env.new_string(path)?;
        if path.to_ascii_lowercase().ends_with(".pdf") {
            let file = env.new_object("java/io/File", "(Ljava/lang/String;)V", &[JValue::Object(&name)])?;
            let fd = env.call_static_method("android/os/ParcelFileDescriptor", "open", "(Ljava/io/File;I)Landroid/os/ParcelFileDescriptor;", &[JValue::Object(&file), JValue::Int(0x10000000)])?.l()?;
            let renderer = env.new_object("android/graphics/pdf/PdfRenderer", "(Landroid/os/ParcelFileDescriptor;)V", &[JValue::Object(&fd)]);
            let result = if let Ok(renderer) = renderer {
                let result = (|| {
                    let page = env.call_method(&renderer, "openPage", "(I)Landroid/graphics/pdf/PdfRenderer$Page;", &[JValue::Int(0)])?.l()?;
                    let result = (|| {
                        let width = env.call_method(&page, "getWidth", "()I", &[])?.i()?.max(1);
                        let height = env.call_method(&page, "getHeight", "()I", &[])?.i()?.max(1);
                        let scale = px as f32 / width.max(height) as f32;
                        let w = (width as f32 * scale).ceil() as i32;
                        let h = (height as f32 * scale).ceil() as i32;
                        let cfg = env.get_static_field("android/graphics/Bitmap$Config", "ARGB_8888", "Landroid/graphics/Bitmap$Config;")?.l()?;
                        let bmp = env.call_static_method("android/graphics/Bitmap", "createBitmap", "(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;", &[JValue::Int(w), JValue::Int(h), JValue::Object(&cfg)])?.l()?;
                        env.call_method(&bmp, "eraseColor", "(I)V", &[JValue::Int(-1)])?;
                        let result = (|| {
                            env.call_method(&page, "render", "(Landroid/graphics/Bitmap;Landroid/graphics/Rect;Landroid/graphics/Matrix;I)V", &[JValue::Object(&bmp), JValue::Object(&JObject::null()), JValue::Object(&JObject::null()), JValue::Int(1)])?;
                            bitmap_image(env, &bmp)
                        })();
                        let _ = env.call_method(&bmp, "recycle", "()V", &[]);
                        result
                    })();
                    if env.exception_check().unwrap_or(false) { let _ = env.exception_clear(); }
                    let _ = env.call_method(&page, "close", "()V", &[]);
                    result
                })();
                if env.exception_check().unwrap_or(false) { let _ = env.exception_clear(); }
                let _ = env.call_method(&renderer, "close", "()V", &[]);
                result
            } else { Ok(None) };
            if env.exception_check().unwrap_or(false) { let _ = env.exception_clear(); }
            let _ = env.call_method(&fd, "close", "()V", &[]);
            result
        } else {
            let retriever = env.new_object("android/media/MediaMetadataRetriever", "()V", &[])?;
            let result = (|| {
                env.call_method(&retriever, "setDataSource", "(Ljava/lang/String;)V", &[JValue::Object(&name)])?;
                let audio = matches!(crate::icons::classify(path, false, false), crate::icons::FileIcon::Audio);
                if audio {
                    let data = env.call_method(&retriever, "getEmbeddedPicture", "()[B", &[])?.l()?;
                    if data.is_null() { return Ok(None); }
                    let data = jni::objects::JByteArray::from(data);
                    if env.get_array_length(&data)? > 20 * 1024 * 1024 { return Ok(None); }
                    let bytes = env.convert_byte_array(data)?;
                    Ok(image::load_from_memory(&bytes).ok().map(|img| {
                        let rgba = img.thumbnail(px,px).to_rgba8();
                        eframe::egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw())
                    }))
                } else {
                    let bmp = env.call_method(&retriever, "getScaledFrameAtTime", "(JIII)Landroid/graphics/Bitmap;", &[JValue::Long(-1), JValue::Int(2), JValue::Int(px as i32), JValue::Int(px as i32)])?.l()?;
                    if bmp.is_null() { return Ok(None); }
                    let result = bitmap_image(env, &bmp);
                    let _ = env.call_method(&bmp, "recycle", "()V", &[]);
                    result
                }
            })();
            if env.exception_check().unwrap_or(false) { let _ = env.exception_clear(); }
            let _ = env.call_method(&retriever, "release", "()V", &[]);
            result
        }
    }).ok().flatten()
}
fn bitmap_image(env: &mut JNIEnv, bmp: &JObject) -> JR<Option<eframe::egui::ColorImage>> {
    let w = env.call_method(bmp, "getWidth", "()I", &[])?.i()?;
    let h = env.call_method(bmp, "getHeight", "()I", &[])?.i()?;
    if w <= 0 || h <= 0 || w as i64 * h as i64 > 1024 * 1024 { return Ok(None); }
    let array = env.new_int_array(w*h)?;
    env.call_method(bmp, "getPixels", "([IIIIIII)V", &[JValue::Object(&array), JValue::Int(0), JValue::Int(w), JValue::Int(0), JValue::Int(0), JValue::Int(w), JValue::Int(h)])?;
    let mut pixels = vec![0i32; (w*h) as usize];
    env.get_int_array_region(&array, 0, &mut pixels)?;
    let rgba: Vec<u8> = pixels.into_iter().flat_map(|c| [(c>>16) as u8, (c>>8) as u8, c as u8, (c>>24) as u8]).collect();
    Ok(Some(eframe::egui::ColorImage::from_rgba_unmultiplied([w as usize,h as usize], &rgba)))
}

pub fn show_keyboard() { if let Some(app) = crate::android_app() { app.show_soft_input(false); } }
// Secret data is encrypted by a non-exportable Android Keystore AES-GCM key.
fn vault_key<'a>(env: &mut JNIEnv<'a>, create: bool) -> JR<JObject<'a>> {
    let provider=env.new_string("AndroidKeyStore")?;
    let store=env.call_static_method("java/security/KeyStore","getInstance","(Ljava/lang/String;)Ljava/security/KeyStore;",&[JValue::Object(&provider)])?.l()?;
    env.call_method(&store,"load","(Ljava/security/KeyStore$LoadStoreParameter;)V",&[JValue::Object(&JObject::null())])?;
    let alias=env.new_string("archbox.passwords.v1")?;
    let exists=env.call_method(&store,"containsAlias","(Ljava/lang/String;)Z",&[JValue::Object(&alias)])?.z()?;
    if !exists && create {
        let algorithm=env.new_string("AES")?;
        let generator=env.call_static_method("javax/crypto/KeyGenerator","getInstance","(Ljava/lang/String;Ljava/lang/String;)Ljavax/crypto/KeyGenerator;",&[JValue::Object(&algorithm),JValue::Object(&provider)])?.l()?;
        let builder=env.new_object("android/security/keystore/KeyGenParameterSpec$Builder","(Ljava/lang/String;I)V",&[JValue::Object(&alias),JValue::Int(3)])?;
        for (method,value) in [("setBlockModes","GCM"),("setEncryptionPaddings","NoPadding")] {
            let array=env.new_object_array(1,"java/lang/String",JObject::null())?;let value=env.new_string(value)?;env.set_object_array_element(&array,0,&value)?;
            env.call_method(&builder,method,"([Ljava/lang/String;)Landroid/security/keystore/KeyGenParameterSpec$Builder;",&[JValue::Object(&array)])?;
        }
        env.call_method(&builder,"setKeySize","(I)Landroid/security/keystore/KeyGenParameterSpec$Builder;",&[JValue::Int(256)])?;
        let spec=env.call_method(&builder,"build","()Landroid/security/keystore/KeyGenParameterSpec;",&[])?.l()?;
        env.call_method(&generator,"init","(Ljava/security/spec/AlgorithmParameterSpec;)V",&[JValue::Object(&spec)])?;
        return env.call_method(&generator,"generateKey","()Ljavax/crypto/SecretKey;",&[])?.l();
    }
    env.call_method(&store,"getKey","(Ljava/lang/String;[C)Ljava/security/Key;",&[JValue::Object(&alias),JValue::Object(&JObject::null())])?.l()
}
pub fn seal_secret(plain: &[u8]) -> Result<Vec<u8>,String> {
    with_env(|env| {
        let key=vault_key(env,true)?;let algorithm=env.new_string("AES/GCM/NoPadding")?;
        let cipher=env.call_static_method("javax/crypto/Cipher","getInstance","(Ljava/lang/String;)Ljavax/crypto/Cipher;",&[JValue::Object(&algorithm)])?.l()?;
        env.call_method(&cipher,"init","(ILjava/security/Key;)V",&[JValue::Int(1),JValue::Object(&key)])?;
        let input=env.byte_array_from_slice(plain)?;
        let output=jni::objects::JByteArray::from(env.call_method(&cipher,"doFinal","([B)[B",&[JValue::Object(&input)])?.l()?);
        let iv=jni::objects::JByteArray::from(env.call_method(&cipher,"getIV","()[B",&[])?.l()?);
        let iv=env.convert_byte_array(iv)?;let encrypted=env.convert_byte_array(output)?;
        let mut result=b"ABK1".to_vec();result.push(iv.len() as u8);result.extend(iv);result.extend(encrypted);Ok(result)
    })
}
pub fn open_secret(sealed: &[u8]) -> Result<Vec<u8>,String> {
    if sealed.len()<5 || &sealed[..4]!=b"ABK1" {return Err("Unknown password vault format".into());}
    let iv_len=sealed[4] as usize;
    if iv_len!=12 || sealed.len()<5+iv_len+16 {return Err("Invalid password vault".into());}
    with_env(|env| {
        let key=vault_key(env,false)?;let algorithm=env.new_string("AES/GCM/NoPadding")?;
        let cipher=env.call_static_method("javax/crypto/Cipher","getInstance","(Ljava/lang/String;)Ljavax/crypto/Cipher;",&[JValue::Object(&algorithm)])?.l()?;
        let iv=env.byte_array_from_slice(&sealed[5..5+iv_len])?;
        let spec=env.new_object("javax/crypto/spec/GCMParameterSpec","(I[B)V",&[JValue::Int(128),JValue::Object(&iv)])?;
        env.call_method(&cipher,"init","(ILjava/security/Key;Ljava/security/spec/AlgorithmParameterSpec;)V",&[JValue::Int(2),JValue::Object(&key),JValue::Object(&spec)])?;
        let input=env.byte_array_from_slice(&sealed[5+iv_len..])?;
        let output=jni::objects::JByteArray::from(env.call_method(&cipher,"doFinal","([B)[B",&[JValue::Object(&input)])?.l()?);
        env.convert_byte_array(output)
    })
}
#[derive(Clone,Debug)]
pub struct SafEntry { pub uri:String,pub name:String,pub mime:String,pub size:u64,pub flags:i32 }
impl SafEntry { pub fn is_dir(&self)->bool {self.mime=="vnd.android.document/directory"} }
static SAF_RESULT:std::sync::Mutex<Option<Result<String,String>>>=std::sync::Mutex::new(None);
pub fn saf_take_result()->Option<Result<String,String>> {SAF_RESULT.lock().unwrap().take()}
pub fn saf_pick_folder()->Result<(),String>{
    let app=crate::android_app().ok_or("Android activity is not ready")?;
    app.run_on_java_main_thread(Box::new(|| {
        let result=with_env(|env| {
            let class = env.get_object_class(activity())?;
            env.register_native_methods(class, &[jni::NativeMethod {
                name: if cfg!(feature = "drive") { "onFolderResult" } else { "onActivityResult" }.into(),
                sig: "(IILandroid/content/Intent;)V".into(),
                fn_ptr: saf_activity_result as *mut std::ffi::c_void,
            }])?;
            let i=intent(env,"android.intent.action.OPEN_DOCUMENT_TREE")?;
            env.call_method(&i,"addFlags","(I)Landroid/content/Intent;",&[JValue::Int(1|2|64|128)])?;
            env.call_method(activity(),"startActivityForResult","(Landroid/content/Intent;I)V",&[JValue::Object(&i),JValue::Int(4101)])?;Ok(())
        });
        if let Err(e)=result{*SAF_RESULT.lock().unwrap()=Some(Err(e));}
    }));Ok(())
}
extern "system" fn saf_activity_result(mut env:JNIEnv,_activity:JObject,request:i32,result:i32,data:JObject){
    if request!=4101{return;}
    if result!=-1 || data.is_null(){return;}
    let result=(||->JR<String>{
        let uri=env.call_method(&data,"getData","()Landroid/net/Uri;",&[])?.l()?;
        let flags=env.call_method(&data,"getFlags","()I",&[])?.i()?&3;
        let resolver=env.call_method(activity(),"getContentResolver","()Landroid/content/ContentResolver;",&[])?.l()?;
        env.call_method(&resolver,"takePersistableUriPermission","(Landroid/net/Uri;I)V",&[JValue::Object(&uri),JValue::Int(flags)])?;
        let text=env.call_method(&uri,"toString","()Ljava/lang/String;",&[])?.l()?;jstring(&mut env,text)
    })().map_err(|e|e.to_string());
    if env.exception_check().unwrap_or(false){let _=env.exception_clear();}
    *SAF_RESULT.lock().unwrap()=Some(result);
}
pub fn saf_roots()->Vec<(String,String)> {
    with_env(|env|{
        let resolver=env.call_method(activity(),"getContentResolver","()Landroid/content/ContentResolver;",&[])?.l()?;
        let grants=env.call_method(&resolver,"getPersistedUriPermissions","()Ljava/util/List;",&[])?.l()?;
        let count=env.call_method(&grants,"size","()I",&[])?.i()?;let mut result=vec![];
        for index in 0..count {
            let grant=env.call_method(&grants,"get","(I)Ljava/lang/Object;",&[JValue::Int(index)])?.l()?;
            let uri=env.call_method(&grant,"getUri","()Landroid/net/Uri;",&[])?.l()?;
            let text=env.call_method(&uri,"toString","()Ljava/lang/String;",&[])?.l()?;let text=jstring(env,text)?;
            let id=env.call_static_method("android/provider/DocumentsContract","getTreeDocumentId","(Landroid/net/Uri;)Ljava/lang/String;",&[JValue::Object(&uri)])?.l()?;
            let id = jstring(env, id)?;
            let name = if text.starts_with("content://com.android.externalstorage.documents/") {
                let path = id.split_once(':').map_or(id.as_str(), |(_, path)| path);
                path.rsplit('/').next().filter(|name| !name.is_empty()).unwrap_or("Selected folder")
            } else {
                "Selected folder"
            };
            result.push((text, name.to_owned()));
            env.delete_local_ref(uri)?;env.delete_local_ref(grant)?;
        }Ok(result)
    }).unwrap_or_default()
}
pub fn saf_forget(tree:&str)->Result<(),String>{with_env(|env|{let resolver=env.call_method(activity(),"getContentResolver","()Landroid/content/ContentResolver;",&[])?.l()?;let uri=parse_uri(env,tree)?;env.call_method(&resolver,"releasePersistableUriPermission","(Landroid/net/Uri;I)V",&[JValue::Object(&uri),JValue::Int(3)])?;Ok(())})}
pub fn saf_document(tree:&str)->Result<String,String>{with_env(|env|{
    let tree=parse_uri(env,tree)?;let id=env.call_static_method("android/provider/DocumentsContract","getTreeDocumentId","(Landroid/net/Uri;)Ljava/lang/String;",&[JValue::Object(&tree)])?.l()?;
    let uri=env.call_static_method("android/provider/DocumentsContract","buildDocumentUriUsingTree","(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;",&[JValue::Object(&tree),JValue::Object(&id)])?.l()?;
    let text=env.call_method(&uri,"toString","()Ljava/lang/String;",&[])?.l()?;jstring(env,text)
})}
pub fn saf_list(tree:&str,parent:&str)->Result<Vec<SafEntry>,String>{with_env(|env|{
    let tree=parse_uri(env,tree)?;let parent=parse_uri(env,parent)?;
    let id=env.call_static_method("android/provider/DocumentsContract","getDocumentId","(Landroid/net/Uri;)Ljava/lang/String;",&[JValue::Object(&parent)])?.l()?;
    let children=env.call_static_method("android/provider/DocumentsContract","buildChildDocumentsUriUsingTree","(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;",&[JValue::Object(&tree),JValue::Object(&id)])?.l()?;
    let resolver=env.call_method(activity(),"getContentResolver","()Landroid/content/ContentResolver;",&[])?.l()?;
    let columns=["document_id","_display_name","mime_type","_size","flags"];
    let projection=env.new_object_array(columns.len() as i32,"java/lang/String",JObject::null())?;
    for(i,name)in columns.iter().enumerate(){let value=env.new_string(name)?;env.set_object_array_element(&projection,i as i32,&value)?;}
    let cursor=env.call_method(&resolver,"query","(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;",&[JValue::Object(&children),JValue::Object(&projection),JValue::Object(&JObject::null()),JValue::Object(&JObject::null()),JValue::Object(&JObject::null())])?.l()?;
    if cursor.is_null(){return Ok(vec![]);}
    let result=(||{
        let mut output=vec![];
        while env.call_method(&cursor,"moveToNext","()Z",&[])?.z()? {
            let mut strings=vec![];
            for i in 0..3 {let text=env.call_method(&cursor,"getString","(I)Ljava/lang/String;",&[JValue::Int(i)])?.l()?;strings.push(jstring(env,text)?);}
            let size=env.call_method(&cursor,"getLong","(I)J",&[JValue::Int(3)])?.j()?.max(0) as u64;
            let flags=env.call_method(&cursor,"getInt","(I)I",&[JValue::Int(4)])?.i()?;
            let id=env.new_string(&strings[0])?;
            let uri=env.call_static_method("android/provider/DocumentsContract","buildDocumentUriUsingTree","(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;",&[JValue::Object(&tree),JValue::Object(&id)])?.l()?;
            let text=env.call_method(&uri,"toString","()Ljava/lang/String;",&[])?.l()?;let text=jstring(env,text)?;
            output.push(SafEntry{uri:text,name:strings[1].clone(),mime:strings[2].clone(),size,flags});env.delete_local_ref(uri)?;env.delete_local_ref(id)?;
        }Ok(output)
    })();
    if env.exception_check().unwrap_or(false){let _=env.exception_clear();}
    let _=env.call_method(&cursor,"close","()V",&[]);result
})}
fn saf_file(uri:&str,mode:&str)->Result<std::fs::File,String>{with_env(|env|{
    use std::os::fd::FromRawFd;
    let resolver=env.call_method(activity(),"getContentResolver","()Landroid/content/ContentResolver;",&[])?.l()?;let uri=parse_uri(env,uri)?;let mode=env.new_string(mode)?;
    let descriptor=env.call_method(&resolver,"openFileDescriptor","(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;",&[JValue::Object(&uri),JValue::Object(&mode)])?.l()?;
    let fd=env.call_method(&descriptor,"detachFd","()I",&[])?.i()?;
    if fd<0{return Err(jni::errors::Error::NullPtr("Provider returned no file descriptor"));}
    Ok(unsafe{std::fs::File::from_raw_fd(fd)})
})}
pub fn saf_download(uri:&str,dest:&std::path::Path,p:&crate::archive::Progress)->Result<(),String>{
    let mut input=saf_file(uri,"r")?;let mut output=std::fs::File::create(dest).map_err(|e|e.to_string())?;
    crate::archive::pcopy(&mut input,&mut output,p).map(|_|()).map_err(|e|e.to_string())
}
pub fn saf_upload(parent:&str,name:&str,mime:&str,source:&std::path::Path,p:&crate::archive::Progress)->Result<(),String>{
    let uri=saf_create(parent,name,mime)?;
    let result=(||{let mut input=std::fs::File::open(source).map_err(|e|e.to_string())?;let mut output=saf_file(&uri,"w")?;crate::archive::pcopy(&mut input,&mut output,p).map(|_|()).map_err(|e|e.to_string())})();
    if result.is_err(){let _=saf_delete(&uri);}result
}
pub fn saf_create(parent:&str,name:&str,mime:&str)->Result<String,String>{with_env(|env|{
    let resolver=env.call_method(activity(),"getContentResolver","()Landroid/content/ContentResolver;",&[])?.l()?;let parent=parse_uri(env,parent)?;let name=env.new_string(name)?;let mime=env.new_string(mime)?;
    let uri=env.call_static_method("android/provider/DocumentsContract","createDocument","(Landroid/content/ContentResolver;Landroid/net/Uri;Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri;",&[JValue::Object(&resolver),JValue::Object(&parent),JValue::Object(&mime),JValue::Object(&name)])?.l()?;
    let text=env.call_method(&uri,"toString","()Ljava/lang/String;",&[])?.l()?;jstring(env,text)
})}
pub fn saf_rename(uri:&str,name:&str)->Result<(),String>{with_env(|env|{
    let resolver=env.call_method(activity(),"getContentResolver","()Landroid/content/ContentResolver;",&[])?.l()?;let uri=parse_uri(env,uri)?;let name=env.new_string(name)?;
    env.call_static_method("android/provider/DocumentsContract","renameDocument","(Landroid/content/ContentResolver;Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;",&[JValue::Object(&resolver),JValue::Object(&uri),JValue::Object(&name)])?;Ok(())
})}
pub fn saf_delete(uri:&str)->Result<(),String>{with_env(|env|{
    let resolver=env.call_method(activity(),"getContentResolver","()Landroid/content/ContentResolver;",&[])?.l()?;let uri=parse_uri(env,uri)?;
    let deleted=env.call_static_method("android/provider/DocumentsContract","deleteDocument","(Landroid/content/ContentResolver;Landroid/net/Uri;)Z",&[JValue::Object(&resolver),JValue::Object(&uri)])?.z()?;
    Ok(deleted)
}).and_then(|ok|if ok{Ok(())}else{Err("Provider could not delete this document".into())})}
pub fn saf_open(uri:&str,mime:&str)->Result<(),String>{with_env(|env|{
    let i=intent(env,"android.intent.action.VIEW")?;let uri=parse_uri(env,uri)?;let mime=env.new_string(mime)?;
    env.call_method(&i,"setDataAndType","(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;",&[JValue::Object(&uri),JValue::Object(&mime)])?;
    env.call_method(&i,"addFlags","(I)Landroid/content/Intent;",&[JValue::Int(1)])?;start(env,&i)
})}
pub fn system_language()->String {with_env(|env|{let locale=env.call_static_method("java/util/Locale","getDefault","()Ljava/util/Locale;",&[])?.l()?;let text=env.call_method(&locale,"toLanguageTag","()Ljava/lang/String;",&[])?.l()?;jstring(env,text)}).unwrap_or_else(|_|"en".into())}
pub fn installed_apps()->Result<Vec<crate::backups::App>,String>{
 with_env(|env|{
  let pm=env.call_method(activity(),"getPackageManager","()Landroid/content/pm/PackageManager;",&[])?.l()?;
  let list=env.call_method(&pm,"getInstalledPackages","(I)Ljava/util/List;",&[JValue::Int(0)])?.l()?;let n=env.call_method(&list,"size","()I",&[])?.i()?;let mut out=vec![];
  for k in 0..n {let app=env.with_local_frame(32,|env|->JR<Option<crate::backups::App>>{
   let pi=env.call_method(&list,"get","(I)Ljava/lang/Object;",&[JValue::Int(k)])?.l()?;let ai=env.get_field(&pi,"applicationInfo","Landroid/content/pm/ApplicationInfo;")?.l()?;if ai.is_null(){return Ok(None);}
   let pkg=env.get_field(&pi,"packageName","Ljava/lang/String;")?.l()?;let pkg=jstring(env,pkg)?;let version=env.get_field(&pi,"versionName","Ljava/lang/String;")?.l()?;let version=jstring(env,version)?;
   let l=env.call_method(&ai,"loadLabel","(Landroid/content/pm/PackageManager;)Ljava/lang/CharSequence;",&[JValue::Object(&pm)])?.l()?;let label=env.call_method(l,"toString","()Ljava/lang/String;",&[])?.l()?;let label=jstring(env,label)?;
   let source=env.get_field(&ai,"publicSourceDir","Ljava/lang/String;")?.l()?;let source=jstring(env,source)?;let mut apks=vec![];if !source.is_empty(){apks.push(std::path::PathBuf::from(source));}
   let splits=env.get_field(&ai,"splitPublicSourceDirs","[Ljava/lang/String;")?.l()?;if !splits.is_null(){let splits=jni::objects::JObjectArray::from(splits);for i in 0..env.get_array_length(&splits)? {let p=env.get_object_array_element(&splits,i)?;apks.push(std::path::PathBuf::from(jstring(env,p)?));}}
   let flags=env.get_field(&ai,"flags","I")?.i()?;
   Ok(Some(crate::backups::App{package:pkg,label,version,apks,system:flags&1!=0}))
  });match app {Ok(Some(a))=>out.push(a),Ok(None)=>{},Err(_)=>{let _=env.exception_clear();}}}
  out.sort_by_cached_key(|a|a.label.to_lowercase());Ok(out)
 })
}
// Android drag-and-drop is handled in Rust via an InvocationHandler proxy.
static DROP_TARGET:std::sync::Mutex<Option<std::path::PathBuf>>=std::sync::Mutex::new(None);
static DROP_QUEUE:std::sync::Mutex<Vec<DropTransfer>>=std::sync::Mutex::new(Vec::new());
pub struct DropTransfer {dest:std::path::PathBuf,uris:Vec<String>,permission:Option<jni::objects::GlobalRef>}
pub fn set_drop_target(dest:Option<std::path::PathBuf>){let mut target=DROP_TARGET.lock().unwrap();if *target!=dest{*target=dest;}}
pub fn take_drop()->Option<DropTransfer>{let mut queue=DROP_QUEUE.lock().unwrap();if queue.is_empty(){None}else{Some(queue.remove(0))}}
fn decor<'a>(env:&mut JNIEnv<'a>)->JR<JObject<'a>>{let win=env.call_method(activity(),"getWindow","()Landroid/view/Window;",&[])?.l()?;env.call_method(win,"getDecorView","()Landroid/view/View;",&[])?.l()}
static DRAG_CTX:std::sync::Mutex<Option<eframe::egui::Context>>=std::sync::Mutex::new(None);
pub fn init_drag_drop(ctx:&eframe::egui::Context){*DRAG_CTX.lock().unwrap()=Some(ctx.clone());if let Some(app)=crate::android_app(){app.run_on_java_main_thread(Box::new(||{
 let _=with_env(|env|{
  let listener=env.find_class("android/view/View$OnDragListener")?;let loader=env.call_method(&listener,"getClassLoader","()Ljava/lang/ClassLoader;",&[])?.l()?;
  let interfaces=env.new_object_array(1,"java/lang/Class",&listener)?;
  let proxy=env.call_static_method("java/lang/reflect/Proxy","newProxyInstance","(Ljava/lang/ClassLoader;[Ljava/lang/Class;Ljava/lang/reflect/InvocationHandler;)Ljava/lang/Object;",&[JValue::Object(&loader),JValue::Object(&interfaces),JValue::Object(&activity())])?.l()?;
  let view=decor(env)?;env.call_method(view,"setOnDragListener","(Landroid/view/View$OnDragListener;)V",&[JValue::Object(&proxy)])?;Ok(())
 });
}));}}
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_archcomp_archbox_ArchBoxActivity_invoke(mut env:JNIEnv,_this:JObject,_proxy:JObject,method:JObject,args:jni::objects::JObjectArray)->jni::sys::jobject {
 let result=(||->JR<JObject>{
  let name=env.call_method(method,"getName","()Ljava/lang/String;",&[])?.l()?;let name=jstring(&mut env,name)?;
  if name=="toString" {return Ok(env.new_string("ArchComp drag listener")?.into());}
  if name=="hashCode" {return env.call_static_method("java/lang/Integer","valueOf","(I)Ljava/lang/Integer;",&[JValue::Int(1)])?.l();}
  let mut accepted=false;
  if name=="onDrag" && !args.is_null() {
   let event=env.get_object_array_element(&args,1)?;let action=env.call_method(&event,"getAction","()I",&[])?.i()?;
   if action==1 {accepted=DROP_TARGET.lock().unwrap().is_some();}
   else if action==3 {
    let dest=DROP_TARGET.lock().unwrap().clone();
    if let Some(dest)=dest {
     let permission=env.call_method(activity(),"requestDragAndDropPermissions","(Landroid/view/DragEvent;)Landroid/view/DragAndDropPermissions;",&[JValue::Object(&event)])?.l()?;
     let permission=if permission.is_null(){None}else{Some(env.new_global_ref(permission)?)};
     let clip=env.call_method(&event,"getClipData","()Landroid/content/ClipData;",&[])?.l()?;let n=env.call_method(&clip,"getItemCount","()I",&[])?.i()?;let mut uris=vec![];
     for k in 0..n.min(1024) {let item=env.call_method(&clip,"getItemAt","(I)Landroid/content/ClipData$Item;",&[JValue::Int(k)])?.l()?;let uri=env.call_method(item,"getUri","()Landroid/net/Uri;",&[])?.l()?;if uri.is_null(){continue;}let s=env.call_method(uri,"toString","()Ljava/lang/String;",&[])?.l()?;let s=jstring(&mut env,s)?;if s.starts_with("content://")||s.starts_with("file://"){uris.push(s);}}
     accepted=!uris.is_empty();if accepted {DROP_QUEUE.lock().unwrap().push(DropTransfer{dest,uris,permission});if let Some(ctx)=DRAG_CTX.lock().unwrap().as_ref(){ctx.request_repaint();}}
    }
   } else {accepted=true;}
  }
  env.call_static_method("java/lang/Boolean","valueOf","(Z)Ljava/lang/Boolean;",&[JValue::Bool(accepted as u8)])?.l()
 })();match result {Ok(o)=>o.into_raw(),Err(_)=>{let _=env.exception_clear();JObject::null().into_raw()}}
}
pub fn start_drag(paths:Vec<String>)->Result<(),String>{
 if paths.is_empty(){return Err("Select a file to drag".into());}
 let app=crate::android_app().ok_or("Android activity is not ready")?;
 app.run_on_java_main_thread(Box::new(move||{let _=with_env(|env|{
  let resolver=env.call_method(activity(),"getContentResolver","()Landroid/content/ContentResolver;",&[])?.l()?;let label=env.new_string("ArchComp files")?;let uri=content_uri(env,&paths[0])?;
  let clip=env.call_static_method("android/content/ClipData","newUri","(Landroid/content/ContentResolver;Ljava/lang/CharSequence;Landroid/net/Uri;)Landroid/content/ClipData;",&[JValue::Object(&resolver),JValue::Object(&label),JValue::Object(&uri)])?.l()?;
  for path in paths.iter().skip(1){let uri=content_uri(env,path)?;let item=env.new_object("android/content/ClipData$Item","(Landroid/net/Uri;)V",&[JValue::Object(&uri)])?;env.call_method(&clip,"addItem","(Landroid/content/ClipData$Item;)V",&[JValue::Object(&item)])?;}
  let view=decor(env)?;let shadow=env.new_object("android/view/View$DragShadowBuilder","()V",&[])?;
  env.call_method(&view,"startDragAndDrop","(Landroid/content/ClipData;Landroid/view/View$DragShadowBuilder;Ljava/lang/Object;I)Z",&[JValue::Object(&clip),JValue::Object(&shadow),JValue::Object(&JObject::null()),JValue::Int(256|1)])?;Ok(())
 });}));Ok(())
}
pub fn import_drop(drop:DropTransfer,p:&crate::archive::Progress)->Result<String,String>{
 let result=(||{let mut count=0;for uri in &drop.uris {
  p.check().map_err(|e|e.to_string())?;
  let name=with_env(|env|{
   let resolver=env.call_method(activity(),"getContentResolver","()Landroid/content/ContentResolver;",&[])?.l()?;let u=parse_uri(env,uri)?;let column=env.new_string("_display_name")?;let cols=env.new_object_array(1,"java/lang/String",&column)?;
   let null=JObject::null();let c=env.call_method(resolver,"query","(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;",&[JValue::Object(&u),JValue::Object(&cols),JValue::Object(&null),JValue::Object(&null),JValue::Object(&null)])?.l()?;
   if c.is_null(){return Ok(String::new());}let name=if env.call_method(&c,"moveToFirst","()Z",&[])?.z()?{let s=env.call_method(&c,"getString","(I)Ljava/lang/String;",&[JValue::Int(0)])?.l()?;jstring(env,s)?}else{String::new()};env.call_method(c,"close","()V",&[])?;Ok(name)
  }).unwrap_or_default();
  let name=if name.is_empty(){with_env(|env|{let uri=parse_uri(env,uri)?;let s=env.call_method(uri,"getLastPathSegment","()Ljava/lang/String;",&[])?.l()?;jstring(env,s)}).ok().filter(|n|!n.is_empty()).unwrap_or_else(||"Dropped file".into())}else{name};let name=name.replace(['/', '\\', '\0'],"_");if name=="."||name==".."{return Err("Invalid dropped filename".into());}
  let dest=crate::archive::unique_path(&drop.dest.join(&name));p.set_name(&name);let tmp=crate::archive::unique_path(&dest.with_extension(format!("{}.partial",dest.extension().unwrap_or_default().to_string_lossy())));
  let copied=(||{let mut input=if let Some(path)=uri.strip_prefix("file://"){std::fs::File::open(path).map_err(|e|e.to_string())?}else{saf_file(uri,"r")?};let mut out=std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(|e|e.to_string())?;crate::archive::pcopy(&mut input,&mut out,p).map(|_|()).map_err(|e|e.to_string())})();
  if let Err(e)=copied {let _=std::fs::remove_file(&tmp);return Err(e);}std::fs::rename(&tmp,&dest).map_err(|e|e.to_string())?;count+=1;
 }Ok(format!("Copied {count} dropped file(s)"))})();
 if let Some(permission)=drop.permission {let _=with_env(|env|{env.call_method(permission.as_obj(),"release","()V",&[])?;Ok(())});}result
}

pub fn hide_keyboard(){if let Some(app)=crate::android_app(){app.hide_soft_input(false);}}

pub fn storage_space(path:&str)->Option<(u64,u64)>{with_env(|env|{let path=env.new_string(path)?;let stat=env.new_object("android/os/StatFs","(Ljava/lang/String;)V",&[JValue::Object(&path)])?;let free=env.call_method(&stat,"getAvailableBytes","()J",&[])?.j()?;let total=env.call_method(&stat,"getTotalBytes","()J",&[])?.j()?;Ok((free.max(0)as u64,total.max(0)as u64))}).ok()}

#[cfg(feature = "drive")]
pub fn drive_connected() -> bool {
    with_env(|env| env.call_method(activity(), "driveConnected", "()Z", &[])?.z()).unwrap_or(false)
}

#[cfg(feature = "drive")]
pub fn drive_action(method: &str) -> Result<(), String> {
    with_env(|env| {
        env.call_method(activity(), method, "()V", &[])?;
        Ok(())
    })
}

#[cfg(feature = "drive")]
pub fn drive_event() -> Option<String> {
    let event = with_env(|env| {
        let event = env.call_method(activity(), "takeDriveEvent", "()Ljava/lang/String;", &[])?.l()?;
        jstring(env, event)
    }).ok()?;
    (!event.is_empty()).then_some(event)
}

#[cfg(feature = "drive")]
pub fn drive_list(parent: &str) -> Result<Vec<SafEntry>, String> {
    with_env(|env| {
        let parent = env.new_string(parent)?;
        let result = env.call_method(activity(), "listDrive", "(Ljava/lang/String;)[Ljava/lang/String;", &[JValue::Object(&parent)])?.l()?;
        let values = jni::objects::JObjectArray::from(result);
        let count = env.get_array_length(&values)?;
        let mut entries = Vec::new();
        for offset in (0..count).step_by(4) {
            let mut get = |index| env.with_local_frame(4, |env| {
                let value = env.get_object_array_element(&values, index)?;
                jstring(env, value)
            });
            let uri = get(offset)?;
            let name = get(offset + 1)?;
            let mut mime = get(offset + 2)?;
            let size = get(offset + 3)?.parse().unwrap_or(0);
            if mime == "application/vnd.google-apps.folder" {
                mime = "vnd.android.document/directory".into();
            }
            entries.push(SafEntry { uri, name, mime, size, flags: 0 });
        }
        Ok(entries)
    }).map_err(|_| "Could not list Google Drive files. Check your connection and Drive authorization.".into())
}

#[cfg(feature = "drive")]
pub fn drive_download(id: &str, size: u64, destination: &std::path::Path, progress: &crate::archive::Progress) -> Result<(), String> {
    use std::io::Write;
    use std::sync::atomic::Ordering::Relaxed;

    progress.check().map_err(|error| error.to_string())?;
    progress.done.store(0, Relaxed);
    progress.total.store(size, Relaxed);
    let mut output = std::fs::File::create(destination).map_err(|error| error.to_string())?;
    with_env(|env| {
        let id = env.new_string(id)?;
        let buffer = env.new_byte_array(65536)?;
        let stream = env.call_method(activity(), "openDriveDownload", "(Ljava/lang/String;)Ljava/io/InputStream;",
            &[JValue::Object(&id)])?.l()?;
        let copy = (|| -> JR<Result<(), String>> {
            let mut bytes = vec![0u8; 65536];
            while progress.check().is_ok() {
                let count = env.call_method(&stream, "read", "([B)I", &[JValue::Object(&buffer)])?.i()?;
                if count < 0 { return Ok(output.flush().map_err(|error| error.to_string())); }
                let count = count as usize;
                // JNI byte arrays use signed bytes with the same bit representation.
                let signed = unsafe { std::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast::<i8>(), count) };
                env.get_byte_array_region(&buffer, 0, signed)?;
                if let Err(error) = output.write_all(&bytes[..count]) { return Ok(Err(error.to_string())); }
                progress.add(count as u64);
            }
            Ok(Err("Download canceled".into()))
        })();
        if env.exception_check()? { env.exception_clear()?; }
        let close = env.call_method(&stream, "close", "()V", &[]);
        let result = copy?;
        close?;
        Ok(result)
    }).map_err(|_| "Could not download this Google Drive file.".to_owned())?
}

#[cfg(feature = "drive")]
pub fn drive_changes(include_quota: bool) -> Result<Vec<String>, String> {
    with_env(|env| {
        let result = env.call_method(activity(), "checkDriveChanges", "(Z)[Ljava/lang/String;",
            &[JValue::Bool(include_quota.into())])?.l()?;
        let values = jni::objects::JObjectArray::from(result);
        let count = env.get_array_length(&values)?;
        (0..count).map(|index| env.with_local_frame(4, |env| {
            let value = env.get_object_array_element(&values, index)?;
            jstring(env, value)
        })).collect()
    })
}

#[cfg(feature = "drive")]
pub fn drive_upload(root: &str, parent: &str, path: &std::path::Path, name: &str, progress: &crate::archive::Progress) -> Result<(), String> {
    use std::io::Read;
    use std::sync::atomic::Ordering::Relaxed;

    progress.check().map_err(|error| error.to_string())?;
    let mut input = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let size = input.metadata().map_err(|error| error.to_string())?.len();
    let length = i64::try_from(size).map_err(|_| "Upload is too large")?;
    progress.done.store(0, Relaxed);
    progress.total.store(size, Relaxed);
    with_env(|env| {
        let root = env.new_string(root)?;
        let parent = env.new_string(parent)?;
        let filename = env.new_string(name)?;
        let mime = env.new_string(mime_for(name))?;
        let buffer = env.new_byte_array(65536)?;
        let stream = env.call_method(activity(), "openDriveUpload",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;J)Lorg/archcomp/archbox/ArchBoxActivity$DriveUpload;",
            &[JValue::Object(&root), JValue::Object(&parent), JValue::Object(&filename), JValue::Object(&mime), JValue::Long(length)])?.l()?;
        let copy = (|| -> JR<Result<i32, String>> {
            let mut bytes = [0u8; 65536];
            while progress.check().is_ok() {
                let count = match input.read(&mut bytes) {
                    Ok(count) => count,
                    Err(error) => return Ok(Err(error.to_string())),
                };
                if count == 0 {
                    let status = env.call_method(&stream, "finish", "()I", &[])?.i()?;
                    return Ok(Ok(status));
                }
                // JNI byte arrays use signed bytes with the same bit representation.
                let signed = unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast::<i8>(), count) };
                env.set_byte_array_region(&buffer, 0, signed)?;
                env.call_method(&stream, "write", "([BI)V", &[JValue::Object(&buffer), JValue::Int(count as i32)])?;
                progress.add(count as u64);
            }
            Ok(Err("Upload canceled".into()))
        })();
        if env.exception_check()? { env.exception_clear()?; }
        env.call_method(&stream, "close", "()V", &[])?;
        let status = match copy {
            Ok(Ok(200..=299)) => return Ok(Ok(())),
            Ok(Ok(status)) => status,
            Ok(Err(error)) => return Ok(Err(error)),
            Err(jni::errors::Error::JavaException) => -1,
            Err(error) => return Err(error),
        };
        if status == -1 || status == 408 || status == 429 || status >= 500 {
            if env.call_method(&stream, "confirmed", "()Z", &[])?.z()? {
                return Ok(Ok(()));
            }
            return Ok(Err("Google Drive did not confirm the upload. Check the destination folder before trying again.".into()));
        }
        Ok(Err(format!("Google Drive rejected the upload (HTTP {status}).")))
    }).map_err(|_| "Could not upload to this Google Drive folder. Check the connection and your permission to add files.".to_owned())?
}

#[cfg(feature = "drive")]
pub fn drive_manage_account(root: &str) -> Result<(), String> {
    with_env(|env| {
        let root = env.new_string(root)?;
        env.call_method(activity(), "checkDriveManageAccount", "(Ljava/lang/String;)V", &[JValue::Object(&root)])?;
        Ok(())
    }).map_err(|_| "Could not confirm the Google Drive account. Use the same account for browsing and file management.".into())
}

#[cfg(feature = "drive")]
pub fn drive_change(operation: &str, id: &str, name: &str, source: &str, parent: &str) -> Result<(), String> {
    let status = with_env(|env| {
        let operation = env.new_string(operation)?;
        let id = env.new_string(id)?;
        let name = env.new_string(name)?;
        let source = env.new_string(source)?;
        let parent = env.new_string(parent)?;
        env.call_method(activity(), "changeDriveItem",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
            &[JValue::Object(&operation), JValue::Object(&id), JValue::Object(&name), JValue::Object(&source), JValue::Object(&parent)])?.i()
    })?;
    if (200..300).contains(&status) { Ok(()) } else { Err(format!("Google Drive rejected the operation (HTTP {status}).")) }
}
