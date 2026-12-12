//! Each read-only format is checked against archives made by the reference tool
//! (skipped when that tool isn't installed).
use arcbox::archive::*;
use std::path::{Path, PathBuf};
use std::process::Command;

fn have(t: &str) -> bool {
    Command::new("sh").arg("-c").arg(format!("command -v {t}")).output().map(|o| o.status.success()).unwrap_or(false)
}

fn sh(dir: &Path, cmd: &str) {
    let o = Command::new("sh").arg("-c").arg(cmd).current_dir(dir).output().unwrap();
    assert!(o.status.success(), "{cmd}\n{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}

/// Sample tree: text, semi-random binary (several chunks), nested folder, empty file.
fn sample(root: &Path) -> Vec<(String, Vec<u8>)> {
    let _ = std::fs::remove_dir_all(root);
    std::fs::create_dir_all(root.join("docs/deep")).unwrap();
    let mut x: u32 = 12345;
    let bin: Vec<u8> = (0..300_000)
        .map(|i| {
            x = x.wrapping_mul(1103515245).wrapping_add(12345);
            if i % 7 < 3 { (x >> 16) as u8 } else { (i % 61) as u8 }
        })
        .collect();
    let files = vec![
        ("readme.txt".to_string(), "Hello from ArchBox.\n".repeat(400).into_bytes()),
        ("docs/data.bin".to_string(), bin),
        ("docs/deep/note.txt".to_string(), b"deep note".to_vec()),
        ("empty.txt".to_string(), vec![]),
    ];
    for (n, d) in &files {
        std::fs::write(root.join(n), d).unwrap();
    }
    files
}

fn check(archive: &Path, files: &[(String, Vec<u8>)], prefix: &str) {
    let k = detect(archive).unwrap_or_else(|| panic!("not detected: {}", archive.display()));
    let l = list(archive, k, "").unwrap_or_else(|e| panic!("{} list: {e}", archive.display()));
    let dest = archive.with_extension("out");
    let _ = std::fs::remove_dir_all(&dest);
    extract(archive, k, &ExtractOpts { dest: &dest, pwd: "", only: None, strip: "", overwrite: Overwrite::Replace, test_only: false }, &Progress::default())
        .unwrap_or_else(|e| panic!("{} extract: {e}", archive.display()));
    for (n, d) in files {
        let p = format!("{prefix}{n}");
        assert!(l.iter().any(|e| e.path == p), "{}: {p} not listed in {:?}", archive.display(), l.iter().map(|e| &e.path).collect::<Vec<_>>());
        let got = std::fs::read(dest.join(&p)).unwrap_or_else(|e| panic!("{}: {p}: {e}", archive.display()));
        assert!(got == *d, "{}: {p} differs ({} vs {} bytes)", archive.display(), got.len(), d.len());
    }
    println!("ok: {} ({})", archive.display(), k.name());
}

fn base() -> PathBuf {
    let b = std::env::temp_dir().join("archbox_formats");
    std::fs::create_dir_all(&b).unwrap();
    b
}

#[test]
fn iso() {
    if !have("genisoimage") {
        return;
    }
    let b = base().join("iso");
    let files = sample(&b.join("src"));
    sh(&b, "genisoimage -quiet -J -R -o rr.iso src");
    check(&b.join("rr.iso"), &files, "");
    sh(&b, "genisoimage -quiet -J -o joliet.iso src");
    check(&b.join("joliet.iso"), &files, "");
}

#[test]
fn cab() {
    if !have("gcab") {
        return;
    }
    let b = base().join("cab");
    let files = sample(&b.join("src"));
    sh(&b.join("src"), "gcab -c -z ../t.cab readme.txt docs/data.bin docs/deep/note.txt empty.txt");
    check(&b.join("t.cab"), &files, "");
}

#[test]
fn lzh() {
    // lhasa (the usual "lha" on Linux) can only extract, so write a level-0 "-lh0-" archive here
    fn crc16(d: &[u8]) -> u16 {
        let mut c: u16 = 0;
        for &b in d {
            c ^= b as u16;
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xA001 } else { c >> 1 };
            }
        }
        c
    }
    let b = base().join("lzh");
    let files = sample(&b.join("src"));
    let mut out = vec![];
    for (n, d) in &files {
        let name = n.replace('/', "\\");
        let mut h = b"-lh0-".to_vec();
        h.extend_from_slice(&(d.len() as u32).to_le_bytes());
        h.extend_from_slice(&(d.len() as u32).to_le_bytes());
        h.extend_from_slice(&0x5B21_4C20u32.to_le_bytes());
        h.push(0x20);
        h.push(0);
        h.push(name.len() as u8);
        h.extend_from_slice(name.as_bytes());
        h.extend_from_slice(&crc16(d).to_le_bytes());
        let sum = h.iter().fold(0u8, |a, &x| a.wrapping_add(x));
        out.push(h.len() as u8);
        out.push(sum);
        out.extend_from_slice(&h);
        out.extend_from_slice(d);
    }
    out.push(0);
    std::fs::write(b.join("t.lzh"), out).unwrap();
    check(&b.join("t.lzh"), &files, "");
}

#[test]
fn arj() {
    if !have("arj") {
        return;
    }
    let b = base().join("arj");
    let files = sample(&b.join("src"));
    for m in [0, 1, 4] {
        sh(&b.join("src"), &format!("arj a -r -y -m{m} ../m{m}.arj \"*\" >/dev/null"));
        check(&b.join(format!("m{m}.arj")), &files, "");
    }
}

#[test]
fn cpio_ar_deb() {
    if !have("cpio") {
        return;
    }
    let b = base().join("cpio");
    let files = sample(&b.join("src"));
    sh(&b.join("src"), "find . | cpio -o -H newc --quiet > ../t.cpio && find . | cpio -o -H odc --quiet > ../odc.cpio");
    check(&b.join("t.cpio"), &files, "");
    check(&b.join("odc.cpio"), &files, "");
    sh(&b.join("src"), "ar rc ../t.a readme.txt empty.txt docs/deep/note.txt");
    let flat: Vec<(String, Vec<u8>)> = files.iter().filter(|f| f.0 != "docs/data.bin").map(|f| (f.0.rsplit('/').next().unwrap().to_string(), f.1.clone())).collect();
    check(&b.join("t.a"), &flat, "");
    if have("dpkg-deb") {
        sh(&b, "rm -rf pkg && mkdir -p pkg/DEBIAN pkg/usr/share/x && printf 'Package: x\\nVersion: 1\\nArchitecture: all\\nMaintainer: a <a@b>\\nDescription: x\\n' > pkg/DEBIAN/control && cp -r src/* pkg/usr/share/x/ && dpkg-deb -Zxz -b pkg t.deb >/dev/null");
        let k = detect(&b.join("t.deb")).unwrap();
        let l = list(&b.join("t.deb"), k, "").unwrap();
        assert!(l.iter().any(|e| e.path == "data.tar.xz"), "{l:?}");
    }
}

#[test]
fn rpm() {
    if !have("rpmbuild") {
        return;
    }
    let b = base().join("rpm");
    let files = sample(&b.join("src"));
    let spec = format!(
        "Name: t\nVersion: 1\nRelease: 1\nSummary: t\nLicense: MIT\nBuildArch: noarch\n%description\nt\n%install\nmkdir -p %{{buildroot}}/opt/t\ncp -r {}/* %{{buildroot}}/opt/t/\n%files\n/opt/t\n",
        b.join("src").display()
    );
    std::fs::write(b.join("t.spec"), spec).unwrap();
    sh(&b, &format!("rpmbuild -bb --define '_topdir {}/rb' --define '_binary_payload w9.xzdio' t.spec >/dev/null 2>&1; cp rb/RPMS/noarch/*.rpm t.rpm", b.display()));
    check(&b.join("t.rpm"), &files, "opt/t/");
}

#[test]
fn unix_compress_and_lzip() {
    let b = base().join("z");
    let files = sample(&b.join("src"));
    if have("compress") {
        sh(&b, "tar -C src -cf t.tar . && compress -c t.tar > t.tar.Z && compress -c src/docs/data.bin > data.bin.Z");
        check(&b.join("t.tar.Z"), &files, "");
        check(&b.join("data.bin.Z"), &[("data.bin".into(), files[1].1.clone())], "");
    }
    if have("lzip") {
        sh(&b, "tar -C src -cf t2.tar . && lzip -kf t2.tar");
        check(&b.join("t2.tar.lz"), &files, "");
    }
}

#[test]
fn fat_and_mbr_images() {
    if !have("mkfs.vfat") || !have("mcopy") {
        return;
    }
    let b = base().join("img");
    let files = sample(&b.join("src"));
    sh(&b, "rm -f fat.img && mkfs.vfat -C -n TEST fat.img 4096 >/dev/null && mcopy -s -i fat.img src/readme.txt src/docs src/empty.txt ::/");
    check(&b.join("fat.img"), &files, "");
    // the same file system behind an MBR partition table at 1 MiB
    let fat = std::fs::read(b.join("fat.img")).unwrap();
    let mut disk = vec![0u8; 1 << 20];
    let e = 446;
    disk[e + 4] = 0x0C;
    disk[e + 8..e + 12].copy_from_slice(&2048u32.to_le_bytes());
    disk[e + 12..e + 16].copy_from_slice(&((fat.len() / 512) as u32).to_le_bytes());
    disk[510] = 0x55;
    disk[511] = 0xAA;
    disk.extend_from_slice(&fat);
    std::fs::write(b.join("disk.img"), &disk).unwrap();
    let k = detect(&b.join("disk.img")).unwrap();
    let l = list(&b.join("disk.img"), k, "").unwrap();
    let dir = l.iter().find(|e| e.is_dir && e.path.starts_with("1 -")).expect("partition folder").path.clone();
    check(&b.join("disk.img"), &files, &format!("{dir}/"));
}

#[test]
fn ntfs_image() {
    if !have("mkntfs") || !have("ntfscp") {
        return;
    }
    let b = base().join("ntfs");
    let files = sample(&b.join("src"));
    sh(&b, "rm -f n.img && truncate -s 16M n.img && mkntfs -F -Q -q n.img && ntfscp -q n.img src/readme.txt readme.txt && ntfscp -q n.img src/empty.txt empty.txt");
    let flat: Vec<(String, Vec<u8>)> = files.iter().filter(|f| !f.0.contains('/')).cloned().collect();
    check(&b.join("n.img"), &flat, "");
}

#[test]
fn wim() {
    if !have("wimcapture") {
        return;
    }
    let b = base().join("wim");
    let files = sample(&b.join("src"));
    for c in ["none", "XPRESS", "LZX"] {
        sh(&b, &format!("rm -f {c}.wim && wimcapture src {c}.wim --compress={c} >/dev/null"));
        check(&b.join(format!("{c}.wim")), &files, "");
    }
}

#[test]
fn zipx_lzma_ppmd() {
    if !have("7z") {
        return;
    }
    let b = base().join("zipx");
    let files = sample(&b.join("src"));
    for m in ["LZMA", "PPMd", "BZip2", "Deflate64"] {
        sh(&b.join("src"), &format!("rm -f ../{m}.zipx && 7z a -tzip -mm={m} ../{m}.zipx . >/dev/null"));
        check(&b.join(format!("{m}.zipx")), &files, "");
    }
}

#[test]
fn xar_written_by_hand() {
    // minimal XAR: zlib TOC + gzip-encoded (zlib) and plain data
    use std::io::Write;
    let b = base().join("xar");
    std::fs::create_dir_all(&b).unwrap();
    let a = b"alpha alpha alpha alpha".to_vec();
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    z.write_all(&a).unwrap();
    let az = z.finish().unwrap();
    let plain = b"plain".to_vec();
    let toc = format!(
        r#"<?xml version="1.0"?><xar><toc><file id="1"><name>d</name><type>directory</type><file id="2"><name>a.txt</name><type>file</type><data><offset>0</offset><length>{}</length><size>{}</size><encoding style="application/x-gzip"/></data></file></file><file id="3"><name>p.txt</name><type>file</type><data><offset>{}</offset><length>5</length><size>5</size><encoding style="application/octet-stream"/></data></file></toc></xar>"#,
        az.len(),
        a.len(),
        az.len()
    );
    let mut tz = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    tz.write_all(toc.as_bytes()).unwrap();
    let tz = tz.finish().unwrap();
    let mut out = b"xar!".to_vec();
    out.extend_from_slice(&28u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(tz.len() as u64).to_be_bytes());
    out.extend_from_slice(&(toc.len() as u64).to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&tz);
    out.extend_from_slice(&az);
    out.extend_from_slice(&plain);
    std::fs::write(b.join("t.xar"), out).unwrap();
    check(&b.join("t.xar"), &[("d/a.txt".into(), a), ("p.txt".into(), plain)], "");
}

#[test]
fn dmg_written_by_hand() {
    // UDIF with one partition (a FAT image) split into zlib, raw and zero chunks
    if !have("mkfs.vfat") || !have("mcopy") {
        return;
    }
    use std::io::Write;
    let b = base().join("dmg");
    let files = sample(&b.join("src"));
    sh(&b, "rm -f fat.img && mkfs.vfat -C fat.img 4096 >/dev/null && mcopy -s -i fat.img src/readme.txt src/docs src/empty.txt ::/");
    let img = std::fs::read(b.join("fat.img")).unwrap();
    let mut data = vec![];
    let mut chunks = vec![];
    let csz = 512 * 256;
    for (i, c) in img.chunks(csz).enumerate() {
        let sector = (i * csz / 512) as u64;
        let n = (c.len() / 512) as u64;
        let (typ, bytes): (u32, Vec<u8>) = if c.iter().all(|&x| x == 0) {
            (2, vec![])
        } else if i % 3 == 1 {
            (1, c.to_vec())
        } else {
            let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
            z.write_all(c).unwrap();
            (0x80000005, z.finish().unwrap())
        };
        chunks.push((typ, sector, n, data.len() as u64, bytes.len() as u64));
        data.extend_from_slice(&bytes);
    }
    let mut mish = b"mish".to_vec();
    mish.extend_from_slice(&1u32.to_be_bytes());
    mish.extend_from_slice(&0u64.to_be_bytes());
    mish.extend_from_slice(&((img.len() / 512) as u64).to_be_bytes());
    mish.extend_from_slice(&0u64.to_be_bytes());
    mish.extend_from_slice(&0u32.to_be_bytes());
    mish.extend_from_slice(&0u32.to_be_bytes());
    mish.extend_from_slice(&[0u8; 24]);
    mish.extend_from_slice(&[0u8; 136]);
    mish.extend_from_slice(&((chunks.len() + 1) as u32).to_be_bytes());
    for (t, s, n, o, l) in &chunks {
        mish.extend_from_slice(&t.to_be_bytes());
        mish.extend_from_slice(&0u32.to_be_bytes());
        for v in [s, n, o, l] {
            mish.extend_from_slice(&v.to_be_bytes());
        }
    }
    mish.extend_from_slice(&0xFFFF_FFFFu32.to_be_bytes());
    mish.extend_from_slice(&[0u8; 36]);
    const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut enc = String::new();
    for c in mish.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                enc.push(B64[(v >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                enc.push('=');
            }
        }
    }
    let xml = format!("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>resource-fork</key><dict><key>blkx</key><array><dict><key>Data</key><data>{enc}</data><key>Name</key><string>disk image (DOS_FAT_32 : 1)</string></dict></array></dict></dict></plist>");
    let mut out = data.clone();
    let xml_off = out.len() as u64;
    out.extend_from_slice(xml.as_bytes());
    let mut koly = vec![0u8; 512];
    koly[0..4].copy_from_slice(b"koly");
    koly[216..224].copy_from_slice(&xml_off.to_be_bytes());
    koly[224..232].copy_from_slice(&(xml.len() as u64).to_be_bytes());
    out.extend_from_slice(&koly);
    std::fs::write(b.join("t.dmg"), out).unwrap();
    check(&b.join("t.dmg"), &files, "disk image/");
}

fn deflate_raw(d: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut z = flate2::write::DeflateEncoder::new(vec![], flate2::Compression::default());
    z.write_all(d).unwrap();
    z.finish().unwrap()
}

#[test]
fn alz_written_by_hand() {
    let b = base().join("alz");
    let files = sample(&b.join("src"));
    let mut out = b"ALZ\x01\x0a\x00\x00\x00".to_vec();
    for (k, (n, d)) in files.iter().enumerate() {
        let (method, data) = if k % 2 == 0 { (2u8, deflate_raw(d)) } else { (0u8, d.clone()) };
        out.extend_from_slice(b"BLZ\x01");
        out.extend_from_slice(&(n.len() as u16).to_le_bytes());
        out.push(0x20);
        out.extend_from_slice(&0x5B21_4C20u32.to_le_bytes());
        out.push(0x40);
        out.push(0);
        out.push(method);
        out.push(0);
        let mut c = flate2::Crc::new();
        c.update(d);
        out.extend_from_slice(&c.sum().to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(d.len() as u32).to_le_bytes());
        out.extend_from_slice(n.replace('/', "\\").as_bytes());
        out.extend_from_slice(&data);
    }
    out.extend_from_slice(b"CLZ\x01");
    std::fs::write(b.join("t.alz"), out).unwrap();
    check(&b.join("t.alz"), &files, "");
}

#[test]
fn egg_written_by_hand() {
    let b = base().join("egg");
    let files = sample(&b.join("src"));
    let end = 0x08E2_8222u32.to_le_bytes();
    let mut out = b"EGGA".to_vec();
    out.extend_from_slice(&0x0100u16.to_le_bytes());
    out.extend_from_slice(&7u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&end);
    for (k, (n, d)) in files.iter().enumerate() {
        out.extend_from_slice(&0x0A85_90E3u32.to_le_bytes());
        out.extend_from_slice(&(k as u32).to_le_bytes());
        out.extend_from_slice(&(d.len() as u64).to_le_bytes());
        out.extend_from_slice(&0x0A85_91ACu32.to_le_bytes());
        out.push(0);
        out.extend_from_slice(&(n.len() as u16).to_le_bytes());
        out.extend_from_slice(n.as_bytes());
        out.extend_from_slice(&0x2C86_950Bu32.to_le_bytes());
        out.push(0);
        out.extend_from_slice(&9u16.to_le_bytes());
        out.extend_from_slice(&133_000_000_000_000_000u64.to_le_bytes());
        out.push(0x20);
        out.extend_from_slice(&end);
        let (method, data) = if k % 2 == 0 { (1u8, deflate_raw(d)) } else { (0u8, d.clone()) };
        out.extend_from_slice(&0x02B5_0C13u32.to_le_bytes());
        out.push(method);
        out.push(0);
        out.extend_from_slice(&(d.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&end);
        out.extend_from_slice(&data);
    }
    out.extend_from_slice(&end);
    std::fs::write(b.join("t.egg"), out).unwrap();
    check(&b.join("t.egg"), &files, "");
}

#[test]
fn split_volumes_roundtrip() {
    let b = base().join("split");
    let files = sample(&b.join("src"));
    let out = b.join("t.7z");
    let _ = std::fs::remove_file(&out);
    compress(&[b.join("src/readme.txt"), b.join("src/docs"), b.join("src/empty.txt")], &out, Format::SevenZ, 0, "", false, &Progress::default()).unwrap();
    let parts = split_file(&out, 50_000, &Progress::default()).unwrap();
    assert!(parts.len() > 3 && !out.exists());
    check(&parts[0], &files, "");
}
