//! XAR archives (macOS .pkg / .xip): zlib-compressed XML table of contents + heap.
use super::*;

#[derive(Default, Debug)]
pub(crate) struct Node {
    pub tag: String,
    attrs: Vec<(String, String)>,
    pub text: String,
    pub kids: Vec<Node>,
}

impl Node {
    pub fn kid(&self, t: &str) -> Option<&Node> {
        self.kids.iter().find(|k| k.tag == t)
    }
    pub fn val(&self, t: &str) -> Option<&str> {
        self.kid(t).map(|k| k.text.trim())
    }
    fn attr(&self, a: &str) -> Option<&str> {
        self.attrs.iter().find(|x| x.0 == a).map(|x| x.1.as_str())
    }
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Minimal XML parser (elements, attributes, text; enough for XAR TOCs and plists).
pub(crate) fn parse_xml(s: &str) -> Res<Node> {
    let b = s.as_bytes();
    let mut stack: Vec<Node> = vec![Node { tag: "#root".into(), ..Default::default() }];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' {
            if s[i..].starts_with("<!--") {
                i = s[i..].find("-->").map(|k| i + k + 3).unwrap_or(b.len());
                continue;
            }
            if s[i..].starts_with("<?") || s[i..].starts_with("<!") {
                i = s[i..].find('>').map(|k| i + k + 1).unwrap_or(b.len());
                continue;
            }
            let end = s[i..].find('>').map(|k| i + k).ok_or_else(|| bad("bad XML"))?;
            let inner = &s[i + 1..end];
            if let Some(t) = inner.strip_prefix('/') {
                let n = stack.pop().ok_or_else(|| bad("bad XML"))?;
                if n.tag != t.trim() {
                    return Err(bad("bad XML nesting"));
                }
                stack.last_mut().ok_or_else(|| bad("bad XML"))?.kids.push(n);
            } else {
                let self_close = inner.ends_with('/');
                let inner = inner.trim_end_matches('/');
                let mut parts = inner.splitn(2, |c: char| c.is_whitespace());
                let tag = parts.next().unwrap_or("").to_string();
                let mut node = Node { tag, ..Default::default() };
                let mut rest = parts.next().unwrap_or("");
                while let Some(eq) = rest.find('=') {
                    let key = rest[..eq].trim().to_string();
                    let r2 = rest[eq + 1..].trim_start();
                    let q = r2.chars().next().unwrap_or('"');
                    let r3 = &r2[1..];
                    let close = r3.find(q).unwrap_or(r3.len());
                    node.attrs.push((key, unescape(&r3[..close])));
                    rest = &r3[(close + 1).min(r3.len())..];
                }
                if self_close {
                    stack.last_mut().unwrap().kids.push(node);
                } else {
                    stack.push(node);
                }
            }
            i = end + 1;
        } else {
            let end = s[i..].find('<').map(|k| i + k).unwrap_or(b.len());
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&unescape(&s[i..end]));
            }
            i = end;
        }
    }
    while stack.len() > 1 {
        let n = stack.pop().unwrap();
        stack.last_mut().unwrap().kids.push(n);
    }
    Ok(stack.pop().unwrap())
}

fn iso_time(s: &str) -> Option<i64> {
    // 2024-01-31T12:34:56Z
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let n = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    Some(crate::archive::unix_from_civil(n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?))
}

pub fn walk<R: Read + Seek>(f: &mut R, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    let h = read_at(f, 0, 28)?;
    if &h[0..4] != b"xar!" {
        return Err(bad("not a XAR archive"));
    }
    let hsize = be16(&h, 4) as u64;
    let toc_len = be64(&h, 8);
    let toc = read_at(f, hsize, toc_len as usize)?;
    let mut xml = String::new();
    flate2::read::ZlibDecoder::new(&toc[..]).read_to_string(&mut xml).map_err(|e| bad(format!("XAR table of contents: {e}")))?;
    let root = parse_xml(&xml)?;
    let toc = root.kid("xar").and_then(|x| x.kid("toc")).ok_or_else(|| bad("XAR: no toc"))?;
    let heap = hsize + toc_len;
    fn rec<R: Read + Seek>(n: &Node, prefix: &str, f: &mut R, heap: u64, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
        for k in n.kids.iter().filter(|k| k.tag == "file") {
            let name = k.val("name").unwrap_or("");
            let path = crate::archive::clean_path(&join(prefix, name));
            let mtime = k.val("mtime").and_then(iso_time);
            match k.val("type").unwrap_or("file") {
                "directory" => {
                    visit(&dir_entry(path.clone(), mtime), None)?;
                    rec(k, &path, f, heap, want, visit)?;
                }
                "file" => {
                    let d = k.kid("data");
                    let off = d.and_then(|d| d.val("offset")).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                    let len = d.and_then(|d| d.val("length")).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                    let size = d.and_then(|d| d.val("size")).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                    let style = d.and_then(|d| d.kid("encoding")).and_then(|e| e.attr("style")).unwrap_or("application/octet-stream").to_string();
                    let e = file_entry(path, size, Some(len), mtime);
                    if want(&e) {
                        let raw: Box<dyn Read + '_> = Box::new(BufReader::new(Sub::new(&mut *f, heap + off, len)));
                        let mut r: Box<dyn Read + '_> = match style.as_str() {
                            "application/x-gzip" | "application/zlib" => Box::new(flate2::read::ZlibDecoder::new(raw)),
                            "application/x-bzip2" => Box::new(bzip2::read::BzDecoder::new(raw)),
                            "application/x-xz" | "application/x-lzma" => super::unix::sniff_decoder(raw)?,
                            _ => raw,
                        };
                        visit(&e, Some(&mut r))?;
                    } else {
                        visit(&e, None)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    rec(toc, "", f, heap, want, visit)
}
