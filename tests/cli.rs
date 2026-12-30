//! Command-line regression tests. `tests/roundtrip.py` decodes the output independently.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn compress(format: &str, input: &Path, output: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rom-compressor-cli"))
        .arg(format)
        .arg(input)
        .arg(output)
        .output()
        .unwrap()
}

fn assert_rejected(result: Output, message: &str) {
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(!result.status.success(), "expected a failure");
    assert!(stderr.contains(message), "unexpected error: {stderr}");
}

#[test]
fn solid_7z_rejects_an_output_inside_its_input_folder() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("rom.bin"), b"rom").unwrap();
    let output = folder.path().join("roms.7z");
    assert_rejected(compress("7z", folder.path(), &output), "outside the input folder");
    assert!(!output.exists());
}

#[test]
fn solid_7z_accepts_an_output_beside_its_input_folder() {
    let folder = tempfile::tempdir().unwrap();
    let roms = folder.path().join("roms");
    fs::create_dir(&roms).unwrap();
    fs::write(roms.join("rom.bin"), b"rom").unwrap();
    let output = folder.path().join("roms.7z");
    assert!(compress("7z", &roms, &output).status.success());
    assert!(output.is_file());
}

#[test]
fn existing_output_is_kept() {
    let folder = tempfile::tempdir().unwrap();
    let input = folder.path().join("rom.bin");
    let output = folder.path().join("rom.zip");
    fs::write(&input, b"rom").unwrap();
    fs::write(&output, b"keep").unwrap();
    assert!(!compress("zip", &input, &output).status.success());
    assert_eq!(fs::read(&output).unwrap(), b"keep");
}

#[test]
fn failed_conversion_leaves_no_output() {
    let folder = tempfile::tempdir().unwrap();
    let input = folder.path().join("disc.iso");
    fs::write(&input, [1; 2049]).unwrap();
    for (format, message) in [
        ("cso", "whole 2048-byte sectors"),
        ("chd-dvd", "whole 2048-byte sectors"),
        ("rvz", "disc signature"),
    ] {
        let output = folder.path().join(format);
        assert_rejected(compress(format, &input, &output), message);
        assert!(!output.exists());
    }
}

#[test]
fn unknown_format_is_rejected() {
    assert_rejected(compress("rar", Path::new("in"), Path::new("out")), "Choose zip");
}

#[test]
fn cue_sheets_list_tracks_and_reject_paths_outside_the_folder() {
    let folder = tempfile::tempdir().unwrap();
    let cue = folder.path().join("game.cue");
    fs::write(
        &cue,
        "\u{feff}FILE \"a.bin\" BINARY\r\n TRACK 01 MODE2/2352\r\n INDEX 01 00:00:00\r\n \
         TRACK 02 AUDIO\r\n INDEX 01 00:01:00\r\nFILE b.bin BINARY\r\n TRACK 03 AUDIO\r\n \
         INDEX 01 00:00:00\r\n",
    )
    .unwrap();
    assert_eq!(rom_compressor::cue_files(&cue).unwrap(), ["a.bin", "b.bin"]);

    for name in ["../a.bin", "/a.bin", "C:\\a.bin", ".."] {
        let text = format!("FILE \"{name}\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n");
        fs::write(&cue, text).unwrap();
        assert!(rom_compressor::cue_files(&cue).is_err(), "accepted {name}");
    }
}
