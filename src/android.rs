use std::{io, path::Path};

use jni::{
    objects::{JClass, JString},
    sys::jstring,
    JNIEnv,
};

use crate::{cue_files, encode, Format};

fn text(env: &mut JNIEnv, input: &JString) -> io::Result<String> {
    env.get_string(input)
        .map(Into::into)
        .map_err(|error| io::Error::other(error.to_string()))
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

#[no_mangle]
pub extern "system" fn Java_com_romcomp_app_MainActivity_encodeRom(
    mut env: JNIEnv,
    _: JClass,
    format: JString,
    input: JString,
    output: JString,
) -> jstring {
    let result = (|| {
        let format = Format::parse(&text(&mut env, &format)?)?;
        let input = text(&mut env, &input)?;
        let output = text(&mut env, &output)?;
        encode(format, Path::new(&input), Path::new(&output))?;
        Ok(String::new())
    })();
    response(env, result)
}

#[no_mangle]
pub extern "system" fn Java_com_romcomp_app_MainActivity_cueFiles(
    mut env: JNIEnv,
    _: JClass,
    input: JString,
) -> jstring {
    let result = text(&mut env, &input)
        .and_then(|input| cue_files(Path::new(&input)).map(|names| names.join("\n")));
    response(env, result)
}
