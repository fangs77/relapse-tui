use serde_json::{json, Map, Value};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs, io::Write};

pub struct Game {
    pub place: String,
    pub name: String,
    pub last: u64,
    pub total: u64,
    pub sessions: u64,
    pub by_profile: Vec<(String, u64)>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn file() -> PathBuf {
    env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| crate::settings::home().join(".local/state")).join("relapse-tui/history.json")
}

fn read() -> Map<String, Value> {
    fs::read_to_string(file()).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

pub fn load() -> Vec<Game> {
    let mut games: Vec<Game> = read().iter().map(|(place, entry)| Game {
        place: place.clone(),
        name: entry["name"].as_str().unwrap_or("").to_string(),
        last: entry["last"].as_u64().unwrap_or(0),
        total: entry["total"].as_u64().unwrap_or(0),
        sessions: entry["sessions"].as_u64().unwrap_or(0),
        by_profile: entry["profiles"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_u64().unwrap_or(0))).collect()).unwrap_or_default(),
    }).collect();
    games.sort_by(|a, b| b.last.cmp(&a.last));
    games
}

pub fn record(place: &str, name: &str, profile: &str, start: u64, end: u64) {
    let seconds = end.saturating_sub(start);
    if seconds < 5 {
        return;
    }
    let mut all = read();
    let entry = all.entry(place.to_string()).or_insert_with(|| json!({}));
    if !name.is_empty() {
        entry["name"] = json!(name);
    }
    entry["last"] = json!(end);
    entry["total"] = json!(entry["total"].as_u64().unwrap_or(0) + seconds);
    entry["sessions"] = json!(entry["sessions"].as_u64().unwrap_or(0) + 1);
    let spent = entry["profiles"][profile].as_u64().unwrap_or(0) + seconds;
    entry["profiles"][profile] = json!(spent);
    let path = file();
    if let Some(parent) = path.parent() {
        let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(parent);
    }
    let temporary = path.with_extension("tmp");
    if let Ok(mut out) = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&temporary) {
        if out.write_all(Value::Object(all).to_string().as_bytes()).is_ok() {
            let _ = fs::rename(&temporary, &path);
        }
    }
}

pub fn span(seconds: u64) -> String {
    match seconds {
        0..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m", seconds / 60),
        _ => format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60),
    }
}

pub fn ago(then: u64) -> String {
    let gap = now().saturating_sub(then);
    match gap {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", gap / 60),
        3600..=86399 => format!("{} h ago", gap / 3600),
        _ => format!("{} d ago", gap / 86400),
    }
}

pub fn label(game: &Game) -> String {
    if game.name.is_empty() { format!("place {}", game.place) } else { game.name.clone() }
}

fn recent_file() -> PathBuf {
    file().with_file_name("recent.json")
}

pub fn recent() -> Vec<(String, String)> {
    let saved: Vec<(String, String)> = fs::read_to_string(recent_file()).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).and_then(|value| value.as_array().map(|list| list.iter().filter_map(|e| Some((e[0].as_str()?.to_string(), e[1].as_str()?.to_string()))).collect())).unwrap_or_default();
    if !saved.is_empty() { saved.into_iter().take(3).collect() } else { load().into_iter().take(3).map(|game| (game.place, String::new())).collect() }
}

pub fn remember(place: &str, job: &str) {
    let mut list: Vec<(String, String)> = recent().into_iter().filter(|(p, j)| p != place || j != job).collect();
    list.insert(0, (place.to_string(), job.to_string()));
    list.truncate(3);
    let path = recent_file();
    if let Some(parent) = path.parent() {
        let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(parent);
    }
    let value: Vec<Value> = list.iter().map(|(p, j)| json!([p, j])).collect();
    let _ = fs::write(path, Value::Array(value).to_string());
}

pub fn describe(place: &str, job: &str, games: &[Game]) -> String {
    let name = games.iter().find(|g| g.place == place).map_or_else(|| format!("place {place}"), label);
    if ["access:", "link:", "share:"].iter().any(|kind| job.starts_with(kind)) {
        format!("private server in {name}")
    } else if job.is_empty() {
        name
    } else {
        format!("{name} (same server)")
    }
}
