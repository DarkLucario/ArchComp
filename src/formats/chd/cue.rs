//! CUE sheet parsing for BINARY tracks that have a single INDEX 01.

use std::{fs, io, path::Path};

use crate::invalid;

pub(super) struct Track {
    pub(super) file: String,
    pub(super) mode: &'static str,
    pub(super) sector: usize,
    pub(super) index: Option<u64>,
}

fn timestamp(value: &str) -> Option<u64> {
    let mut items = value.split(':');
    let minutes: u64 = items.next()?.parse().ok()?;
    let seconds: u64 = items.next()?.parse().ok()?;
    let frames: u64 = items.next()?.parse().ok()?;
    if items.next().is_some() || seconds >= 60 || frames >= 75 {
        return None;
    }
    minutes.checked_mul(4500)?.checked_add(seconds * 75 + frames)
}

pub(super) fn parse(path: &Path) -> io::Result<Vec<Track>> {
    if fs::metadata(path)?.len() > 256 * 1024 {
        return Err(invalid("CUE file exceeds 256 KiB."));
    }
    let text = fs::read_to_string(path)?;
    let mut tracks: Vec<Track> = Vec::new();
    let mut file = "";
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        let mut words = line.split_ascii_whitespace();
        match words.next().unwrap_or("").to_ascii_uppercase().as_str() {
            "FILE" => {
                let value = line[4..].trim();
                let (name, kind) = if let Some(quoted) = value.strip_prefix('"') {
                    quoted.split_once('"').ok_or_else(|| invalid("Unclosed CUE filename."))?
                } else {
                    value
                        .split_once(char::is_whitespace)
                        .ok_or_else(|| invalid("Invalid CUE FILE."))?
                };
                if name.is_empty()
                    || name == "."
                    || name == ".."
                    || name.contains(['/', '\\', ':', '\0', '\n', '\r'])
                    || !kind.trim().eq_ignore_ascii_case("BINARY")
                {
                    return Err(invalid("CUE needs local BINARY tracks in the same folder."));
                }
                file = name;
            }
            "TRACK" => {
                let number = words.next().and_then(|word| word.parse::<usize>().ok());
                if file.is_empty() || number != Some(tracks.len() + 1) || tracks.len() >= 99 {
                    return Err(invalid("CUE track numbers must start at 01 and follow in order."));
                }
                let (mode, sector) = match words.next().unwrap_or("").to_ascii_uppercase().as_str()
                {
                    "MODE1/2048" => ("MODE1", 2048),
                    "MODE1/2352" => ("MODE1_RAW", 2352),
                    "MODE2/2336" => ("MODE2", 2336),
                    "MODE2/2352" => ("MODE2_RAW", 2352),
                    "AUDIO" => ("AUDIO", 2352),
                    _ => return Err(invalid("Unsupported CUE track mode.")),
                };
                tracks.push(Track { file: file.to_owned(), mode, sector, index: None });
            }
            "INDEX" => {
                let track = tracks.last_mut().ok_or_else(|| invalid("INDEX without TRACK."))?;
                let index = words.next();
                let frames = words.next().and_then(timestamp);
                if index != Some("01") || frames.is_none() || track.index.is_some() {
                    return Err(invalid("This build supports INDEX 01 only. Tracks with additional indexes need chdman."));
                }
                track.index = frames;
            }
            "" | "REM" | "TITLE" | "PERFORMER" | "SONGWRITER" | "CATALOG" | "ISRC" => {}
            _ => return Err(invalid(format!("Unsupported CUE directive: {line}"))),
        }
    }
    if tracks.is_empty() || tracks.iter().any(|track| track.index.is_none()) {
        return Err(invalid("Every CUE track must have an INDEX 01."));
    }
    Ok(tracks)
}

pub fn cue_files(path: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for track in parse(path)? {
        if !names.contains(&track.file) {
            names.push(track.file);
        }
    }
    Ok(names)
}
