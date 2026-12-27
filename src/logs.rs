use crate::client::Event;
use crate::config;
use crate::settings;
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::Duration;
use std::{fs, thread};

#[derive(Clone)]
pub struct Line {
    pub time: u64,
    pub level: String,
    pub source: String,
    pub text: String,
}

pub fn dir() -> PathBuf {
    settings::state_dir().join("relapse-tui/logs")
}

fn ensure() {
    let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(dir());
}

pub fn out_path(profile: &str) -> PathBuf {
    ensure();
    let path = dir().join(format!("{profile}.out"));
    if fs::metadata(&path).is_ok_and(|m| m.len() > 10 * 1024 * 1024) {
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(offset_path(profile));
    }
    path
}

fn offset_path(profile: &str) -> PathBuf {
    dir().join(format!("{profile}.offset"))
}

fn history_path(profile: &str) -> PathBuf {
    dir().join(format!("{profile}.log"))
}

fn tidy(text: &str) -> String {
    text.replace('\t', "    ").chars().filter(|c| !c.is_control()).collect()
}

pub fn append(line: &Line) {
    if !config::valid_name(&line.source) {
        return;
    }
    ensure();
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).mode(0o600).open(history_path(&line.source)) {
        let _ = writeln!(file, "{}\t{}\t{}", line.time, line.level, tidy(&line.text));
    }
}

pub fn load(profiles: &[String]) -> Vec<Line> {
    let mut all = Vec::new();
    for profile in profiles {
        let path = history_path(profile);
        if fs::metadata(&path).is_ok_and(|m| m.len() > 20 * 1024 * 1024) {
            if let Ok(mut file) = fs::File::open(&path) {
                let mut tail = Vec::new();
                if file.seek(SeekFrom::End(-(5 * 1024 * 1024))).is_ok() && file.read_to_end(&mut tail).is_ok() {
                    let _ = fs::write(&path, tail);
                }
            }
        }
        let text = fs::read_to_string(&path).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        for raw in &lines[lines.len().saturating_sub(3000)..] {
            let mut parts = raw.splitn(3, '\t');
            if let (Some(time), Some(level), Some(text)) = (parts.next().and_then(|t| t.parse().ok()), parts.next(), parts.next()) {
                all.push(Line { time, level: level.to_string(), source: profile.clone(), text: text.to_string() });
            }
        }
    }
    all.sort_by_key(|line| line.time);
    all
}

pub fn stamp(time: u64) -> String {
    unsafe {
        let moment = time as libc::time_t;
        let mut parts: libc::tm = std::mem::zeroed();
        libc::localtime_r(&moment, &mut parts);
        format!("{:02}-{:02} {:02}:{:02}:{:02}", parts.tm_mon + 1, parts.tm_mday, parts.tm_hour, parts.tm_min, parts.tm_sec)
    }
}

pub fn format(line: &Line) -> String {
    format!("{}  {:<5}  {}  {}", stamp(line.time), line.level, line.source, line.text)
}

pub fn classify(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    if ["error", "fatal", "exception", "panic"].iter().any(|word| lower.contains(word)) {
        "error"
    } else if lower.contains("warn") {
        "warn"
    } else {
        "out"
    }
}

fn saved_offset(profile: &str) -> Option<u64> {
    fs::read_to_string(offset_path(profile)).ok()?.trim().parse().ok()
}

pub fn watch(events: Sender<Event>) {
    thread::spawn(move || {
        let mut offsets: HashMap<String, u64> = HashMap::new();
        loop {
            for entry in fs::read_dir(dir()).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Some(profile) = name.strip_suffix(".out") else { continue };
                if !config::valid_name(profile) {
                    continue;
                }
                let Ok(size) = entry.metadata().map(|m| m.len()) else { continue };
                let known = *offsets.entry(profile.to_string()).or_insert_with(|| saved_offset(profile).unwrap_or_else(|| size.saturating_sub(262_144)));
                let offset = if size < known { 0 } else { known };
                if size == offset {
                    offsets.insert(profile.to_string(), offset);
                    continue;
                }
                let Ok(mut file) = fs::File::open(entry.path()) else { continue };
                if file.seek(SeekFrom::Start(offset)).is_err() {
                    continue;
                }
                let mut chunk = Vec::new();
                let _ = file.take(1 << 20).read_to_end(&mut chunk);
                let mut usable = chunk.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
                if usable == 0 && chunk.len() >= 65_536 {
                    usable = chunk.len();
                }
                if usable == 0 {
                    continue;
                }
                let text = String::from_utf8_lossy(&chunk[..usable]).into_owned();
                let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
                let next = offset + usable as u64;
                offsets.insert(profile.to_string(), next);
                let _ = fs::write(offset_path(profile), next.to_string());
                if events.send((PathBuf::from(format!("logs:{profile}")), Some(json!({"lines": lines})))).is_err() {
                    return;
                }
            }
            thread::sleep(Duration::from_millis(500));
        }
    });
}
