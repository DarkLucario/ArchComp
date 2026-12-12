use arcbox::archive::{
    compress, extract, list, ExtractOpts, Format, Kind, Overwrite, Progress, METHOD_7Z,
};
use std::{fs, sync::atomic::Ordering};

#[test]
fn standard_7z_groups_only_solid_compressed_members() {
    let root = tempfile::tempdir().unwrap();
    let inputs = root.path().join("inputs");
    fs::create_dir(&inputs).unwrap();
    let names = ["01.bin", "02.bin", "03.bin", "04.bin", "05.bin"];
    for (index, name) in names.iter().enumerate() {
        let mut data = match index {
            0 | 3 => (0..131072).map(|i| (i % 251) as u8).collect::<Vec<_>>(),
            1 | 4 => vec![0; 131072],
            _ => b"tiny".to_vec(),
        };
        data[0] = index as u8;
        fs::write(inputs.join(name), data).unwrap();
    }

    METHOD_7Z.store(2, Ordering::Relaxed);
    for (solid, level, password) in [(true, 3, "secret"), (false, 3, ""), (true, 0, "")] {
        let output = root.path().join(format!("{solid}-{level}.7z"));
        compress(
            std::slice::from_ref(&inputs),
            &output,
            Format::SevenZ,
            level,
            password,
            solid,
            &Progress::default(),
        )
        .unwrap();
        let entries = list(&output, Kind::SevenZ, password).unwrap();
        let file_order: Vec<_> = entries
            .iter()
            .filter(|e| !e.is_dir)
            .map(|e| e.path.strip_prefix("inputs/").unwrap())
            .collect();
        let expected = if solid && level > 0 {
            [names[0], names[3], names[1], names[2], names[4]]
        } else {
            names
        };
        assert_eq!(file_order, expected);
        let dest = tempfile::tempdir().unwrap();
        let options = ExtractOpts {
            dest: dest.path(),
            pwd: password,
            only: None,
            strip: "",
            overwrite: Overwrite::Replace,
            test_only: false,
        };
        extract(&output, Kind::SevenZ, &options, &Progress::default()).unwrap();
        for name in names {
            assert!(
                fs::read(dest.path().join("inputs").join(name)).unwrap()
                    == fs::read(inputs.join(name)).unwrap()
            );
        }
    }
}
