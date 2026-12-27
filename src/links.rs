use crate::settings;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::io::Write;

#[derive(Clone)]
pub struct Saved {
    pub name: String,
    pub place: String,
    pub job: String,
}

fn file() -> PathBuf {
    settings::state_dir().join("relapse-tui/private.json")
}

pub fn load() -> Vec<Saved> {
    let value: Value = serde_json::from_str(&fs::read_to_string(file()).unwrap_or_default()).unwrap_or_default();
    value.as_array().map(|list| list.iter().filter_map(|e| Some(Saved { name: e["name"].as_str()?.to_string(), place: e["place"].as_str()?.to_string(), job: e["job"].as_str()?.to_string() })).collect()).unwrap_or_default()
}

pub fn store(list: &[Saved]) -> std::io::Result<()> {
    if let Some(parent) = file().parent() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(parent)?;
    }
    let value: Vec<Value> = list.iter().map(|s| json!({"name": s.name, "place": s.place, "job": s.job})).collect();
    let mut out = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(file())?;
    out.write_all(Value::Array(value).to_string().as_bytes())
}

fn param(link: &str, name: &str) -> Option<String> {
    let query = link.split_once('?')?.1;
    let value = query.split(['&', '#']).find_map(|part| part.strip_prefix(name)?.strip_prefix('='))?;
    (!value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))).then(|| value.to_string())
}

pub fn parse(link: &str) -> Option<(Option<String>, String)> {
    let link = link.trim();
    if let Some(code) = param(link, "privateServerLinkCode").or_else(|| param(link, "linkCode")) {
        let from_path: Option<String> = link.split_once("/games/").map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect());
        let place = from_path.or_else(|| param(link, "placeId")).filter(|p| !p.is_empty());
        return Some((place, format!("link:{code}")));
    }
    if link.contains("share") {
        return param(link, "code").map(|code| (None, format!("share:{code}")));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_link_forms() {
        assert_eq!(parse("https://www.roblox.com/games/123/name?privateServerLinkCode=abc9"), Some((Some("123".into()), "link:abc9".into())));
        assert_eq!(parse("https://www.roblox.com/share?code=f00&type=Server"), Some((None, "share:f00".into())));
        assert_eq!(parse("https://www.roblox.com/games/123/name"), None);
    }
}
