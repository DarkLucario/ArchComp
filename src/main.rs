use rom_compressor::{encode, Format};
use std::{env, io, path::Path, process::ExitCode};

fn run() -> io::Result<()> {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let [format, input, output] = arguments.as_slice() else {
        return Err(io::Error::other(
            "Usage: rom-compressor <zip|7z|cso|chd-cd|chd-dvd|rvz> <input> <output>",
        ));
    };
    encode(Format::parse(&format.to_string_lossy())?, Path::new(input), Path::new(output))
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
