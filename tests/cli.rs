//! Command-line regression tests. `tests/roundtrip.py` decodes the output independently.

use std::{
    fs,
    io::{Cursor, Read, Write},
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

/// Files that exercise empty, stored, small and multi-segment data, and names beyond ASCII.
fn sample_files() -> Vec<(&'static str, Vec<u8>)> {
    let mut state = 1u32;
    let mut noise = |size: usize| -> Vec<u8> {
        let next = |_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (state >> 16) as u8
        };
        (0..size).map(next).collect()
    };
    let mut large = noise(700_000);
    large.extend(b"A line of game text that repeats. ".repeat(40_000));
    large.extend(vec![0; 600_000]);
    large.extend_from_within(..300_000);
    vec![
        ("a empty.bin", Vec::new()),
        ("b noise.bin", noise(5000)),
        ("c text.txt", b"small".to_vec()),
        ("d \u{30dd}\u{30b1}.rom", large),
        ("e empty.bin", Vec::new()),
    ]
}

fn read_zip(path: &Path) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let mut files = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        files.push((entry.name().unwrap().into_owned(), bytes));
    }
    files
}

#[test]
fn zip_files_decode_to_their_input() {
    let folder = tempfile::tempdir().unwrap();
    for (index, (name, bytes)) in sample_files().into_iter().enumerate() {
        let input = folder.path().join(name);
        let output = folder.path().join(format!("{index}.zip"));
        fs::write(&input, &bytes).unwrap();
        assert!(compress("zip", &input, &output).status.success());
        assert_eq!(read_zip(&output), [(name.to_owned(), bytes)]);
    }
}

#[test]
fn zip_archives_keep_every_entry_and_never_grow() {
    let folder = tempfile::tempdir().unwrap();
    let input = folder.path().join("in.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&input).unwrap());
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    writer.add_directory("folder", options).unwrap();
    for (name, bytes) in sample_files() {
        writer.start_file(format!("folder/{name}"), options).unwrap();
        writer.write_all(&bytes).unwrap();
    }
    writer.finish().unwrap();
    let output = folder.path().join("out.zip");
    assert!(compress("zip", &input, &output).status.success());
    assert_eq!(read_zip(&output), read_zip(&input));
    assert!(fs::metadata(&output).unwrap().len() < fs::metadata(&input).unwrap().len());

    let again = folder.path().join("again.zip");
    assert!(compress("zip", &output, &again).status.success());
    assert!(fs::metadata(&again).unwrap().len() <= fs::metadata(&output).unwrap().len());
}

#[test]
fn solid_7z_archives_decode_to_their_input() {
    let folder = tempfile::tempdir().unwrap();
    let all = sample_files();
    let empty = all.iter().filter(|(_, bytes)| bytes.is_empty()).cloned().collect();
    let single = all[2..3].to_vec();
    for (index, files) in [all, empty, single].into_iter().enumerate() {
        let roms = folder.path().join(format!("roms{index}"));
        fs::create_dir(&roms).unwrap();
        for (name, bytes) in &files {
            fs::write(roms.join(name), bytes).unwrap();
        }
        let output = folder.path().join(format!("{index}.7z"));
        assert!(compress("7z", &roms, &output).status.success());
        let archive = Cursor::new(fs::read(&output).unwrap());
        let mut reader =
            sevenz_rust2::ArchiveReader::new(archive, sevenz_rust2::Password::empty()).unwrap();
        let mut found = Vec::new();
        reader
            .for_each_entries(|entry, data| {
                let mut bytes = Vec::new();
                data.read_to_end(&mut bytes)?;
                assert!(!entry.is_directory());
                found.push((entry.name().to_owned(), bytes));
                Ok(true)
            })
            .unwrap();
        found.sort();
        let expected: Vec<_> =
            files.into_iter().map(|(name, bytes)| (name.to_owned(), bytes)).collect();
        assert_eq!(found, expected);
    }
}
