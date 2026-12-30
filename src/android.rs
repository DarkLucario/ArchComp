//! JNI entry points for `com.romcomp.app.NativeEncoder`.
//!
//! Every function returns an empty or plain result string. Failures start with `error: `.

use std::{io, path::Path};

use jni::{
    objects::{JClass, JObject, JString, JValue},
    sys::jstring,
    JNIEnv,
};

use crate::{cue_files, encode_with_progress, progress::ProgressCallback, Format};

fn text(env: &mut JNIEnv, input: &JString) -> io::Result<String> {
    env.get_string(input).map(Into::into).map_err(|error| io::Error::other(error.to_string()))
}

fn response(mut env: JNIEnv, result: io::Result<String>) -> jstring {
    let message = match result {
        Ok(value) => value,
        Err(error) => format!("error: {error}"),
    };
    match env.new_string(message) {
        Ok(value) => value.into_raw(),
        Err(error) => {
            let _ = env.throw_new("java/io/IOException", error.to_string());
            std::ptr::null_mut()
        }
    }
}

fn with_progress(
    mut env: JNIEnv,
    progress: JObject,
    encode: impl FnOnce(ProgressCallback<'_>) -> io::Result<()>,
) -> jstring {
    let mut callback_failed = false;
    let result = encode(&mut |pass, passes, done, total| {
        if !callback_failed {
            callback_failed = env
                .call_method(
                    &progress,
                    "onProgress",
                    "(IIJJ)V",
                    &[
                        JValue::Int(pass as i32),
                        JValue::Int(passes as i32),
                        JValue::Long(done as i64),
                        JValue::Long(total as i64),
                    ],
                )
                .is_err();
        }
    })
    .map(|()| String::new());
    if env.exception_check().unwrap_or(true) {
        std::ptr::null_mut()
    } else {
        response(env, result)
    }
}

#[no_mangle]
pub extern "system" fn Java_com_romcomp_app_NativeEncoder_encodeRom(
    mut env: JNIEnv,
    _: JClass,
    format: JString,
    input: JString,
    output: JString,
    progress: JObject,
) -> jstring {
    let arguments = (|| {
        Ok((
            Format::parse(&text(&mut env, &format)?)?,
            text(&mut env, &input)?,
            text(&mut env, &output)?,
        ))
    })();
    match arguments {
        Ok((format, input, output)) => with_progress(env, progress, |report| {
            encode_with_progress(format, Path::new(&input), Path::new(&output), Some(report))
        }),
        Err(error) => response(env, Err(error)),
    }
}

#[cfg(feature = "direct-read-probe")]
#[no_mangle]
pub extern "system" fn Java_com_romcomp_app_DirectReadProbe_encodeDescriptor(
    mut env: JNIEnv,
    _: JClass,
    fd: jni::sys::jint,
    output: JString,
    progress: JObject,
) -> jstring {
    use std::{fs::File, os::fd::BorrowedFd};

    let output = match text(&mut env, &output) {
        Ok(output) => output,
        Err(error) => return response(env, Err(error)),
    };
    with_progress(env, progress, |report| {
        // The Java probe keeps the descriptor open for this synchronous call.
        let file = unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned()?;
        crate::encode_rvz_file(File::from(file), Path::new(&output), report)
    })
}

#[no_mangle]
pub extern "system" fn Java_com_romcomp_app_NativeEncoder_cueFiles(
    mut env: JNIEnv,
    _: JClass,
    input: JString,
) -> jstring {
    let result = text(&mut env, &input)
        .and_then(|input| cue_files(Path::new(&input)).map(|names| names.join("\n")));
    response(env, result)
}
