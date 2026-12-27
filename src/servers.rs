use crate::config;
use crate::links;
use crate::friends;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

pub fn cookie(profile: &str) -> String {
    let Ok(info) = config::resolve(Some(profile)) else { return String::new() };
    let text = fs::read_to_string(PathBuf::from(info.data_dir).join("state/app/data/sober/cookies")).unwrap_or_default();
    let value = text.split(';').map(str::trim).find_map(|p| p.strip_prefix(".ROBLOSECURITY=")).map_or_else(|| text.trim().to_string(), str::to_string);
    if value.chars().any(|c| c.is_control() || c == '"' || c == '\\') { String::new() } else { value }
}

fn ping(server: &Value) -> String {
    server["ping"].as_u64().map_or("ping ?".to_string(), |p| format!("{p} ms"))
}

pub fn list(profile: &str, place: &str, private: bool) -> Result<Value, String> {
    let saved: Vec<Value> = if private { links::load().into_iter().filter(|s| s.place == place).map(|s| json!({"label": format!("★ saved · {}", s.name), "job": s.job})).collect() } else { Vec::new() };
    let remove = (!saved.is_empty()).then(|| json!({"label": "✕ delete a saved server…", "job": "delete:"}));
    match fetch_list(profile, place, private) {
        Ok(found) => Ok(json!({"place": place, "private": private, "servers": saved.into_iter().chain(found).chain(remove).collect::<Vec<_>>()})),
        Err(_) if !saved.is_empty() => Ok(json!({"place": place, "private": private, "servers": saved.into_iter().chain(remove).collect::<Vec<_>>()})),
        Err(error) => Err(error),
    }
}

fn fetch_list(profile: &str, place: &str, private: bool) -> Result<Vec<Value>, String> {
    let cookie = cookie(profile);
    if private && cookie.is_empty() {
        return Err("this profile isn't logged in yet".into());
    }
    let url = if private {
        format!("https://games.roblox.com/v1/games/{place}/private-servers?limit=50")
    } else {
        format!("https://games.roblox.com/v1/games/{place}/servers/Public?sortOrder=Desc&excludeFullGames=true&limit=100")
    };
    let body = friends::fetch(&url, &cookie)?;
    let found: Vec<Value> = body["data"].as_array().cloned().unwrap_or_default().iter().filter_map(|server| {
        let players = format!("{}/{}", server["playing"].as_u64().unwrap_or_else(|| server["players"].as_array().map_or(0, |p| p.len() as u64)), server["maxPlayers"].as_u64().unwrap_or(0));
        if private {
            let code = server["accessCode"].as_str()?;
            let name = server["name"].as_str().unwrap_or("private server");
            let owner = server["owner"]["name"].as_str().unwrap_or("?");
            Some(json!({"label": format!("{name} · by {owner} · {players} · {}", ping(server)), "job": format!("access:{code}")}))
        } else {
            let id = server["id"].as_str()?;
            Some(json!({"label": format!("{players:<7} {:<8} {}", ping(server), &id[..8.min(id.len())]), "job": id}))
        }
    }).collect();
    Ok(found)
}
