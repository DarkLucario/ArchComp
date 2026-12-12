use super::*;
use sevenz_rust2::{encoder_options::FastLzma2Options, ArchiveWriter};
use std::time::{Duration, Instant};

fn fixture(dir: &Path, related: bool, size: usize, families: usize) -> Vec<PathBuf> {
    (0..families * 2)
        .map(|index| {
            let family = if related { index % families } else { index };
            let mut state = 12345 + family as u32;
            let mut bytes: Vec<_> = (0..size)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    (state >> 27) as u8
                })
                .collect();
            bytes[size / 2] = index as u8;
            let path = dir.join(format!("{index:02}.bin"));
            fs::write(&path, bytes).unwrap();
            path
        })
        .collect()
}

fn encode(paths: &[PathBuf], output: &Path, grouped: bool) -> Duration {
    let start = Instant::now();
    let items = collect(paths).unwrap();
    let mut writer = ArchiveWriter::create(output).unwrap();
    writer.set_content_methods(vec![FastLzma2Options::new(5, 2).into()]);
    write_solid_7z(
        &mut writer,
        &items.iter().collect::<Vec<_>>(),
        grouped,
        &Progress::default(),
    )
    .unwrap();
    writer.finish().unwrap();
    start.elapsed()
}

fn verify(paths: &[PathBuf], output: &Path) {
    let dest = tempfile::tempdir().unwrap();
    let options = ExtractOpts {
        dest: dest.path(),
        pwd: "",
        only: None,
        strip: "",
        overwrite: Overwrite::Replace,
        test_only: false,
    };
    extract(output, Kind::SevenZ, &options, &Progress::default()).unwrap();
    for path in paths {
        assert!(
            fs::read(path).unwrap()
                == fs::read(dest.path().join(path.file_name().unwrap())).unwrap()
        );
    }
}

#[test]
fn related_members_keep_names_and_contents() {
    let dir = tempfile::tempdir().unwrap();
    let paths = fixture(dir.path(), true, 128 << 10, 2);
    let out = dir.path().join("grouped.7z");
    encode(&paths, &out, true);
    let reader = sevenz_rust2::ArchiveReader::new(
        File::open(&out).unwrap(),
        sevenz_rust2::Password::empty(),
    )
    .unwrap();
    let names: Vec<_> = reader
        .archive()
        .files
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["00.bin", "02.bin", "01.bin", "03.bin"]);
    verify(&paths, &out);
}

#[test]
#[ignore = "manual compression benchmark, run in release mode with --nocapture"]
fn benchmark_solid_grouping() {
    for related in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let paths = fixture(dir.path(), related, 1 << 20, 8);
        for trial in 0..3 {
            for grouped in [trial % 2 == 1, trial % 2 == 0] {
                let out = dir.path().join("result.7z");
                let elapsed = encode(&paths, &out, grouped);
                let size = fs::metadata(&out).unwrap().len();
                println!(
                    "related={related} grouped={grouped} trial={trial} {elapsed:.3?} {size} bytes"
                );
                verify(&paths, &out);
            }
        }
    }
}
