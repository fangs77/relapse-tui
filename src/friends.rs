use crate::config;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::fs;

fn cookie(data: &Path) -> Result<String, String> {
    let text = fs::read_to_string(data.join("state/app/data/sober/cookies")).map_err(|_| "this profile isn't logged in yet, open it once and log in".to_string())?;
    let value = text.split(';').map(str::trim).find_map(|part| part.strip_prefix(".ROBLOSECURITY=")).map_or_else(|| text.trim().to_string(), str::to_string);
    if value.is_empty() || value.chars().any(|c| c.is_control() || c == '"' || c == '\\') {
        return Err("the saved account cookie looks wrong".into());
    }
    Ok(value)
}

pub fn fetch(url: &str, cookie: &str) -> Result<Value, String> {
    let request = format!("url = \"{url}\"\nheader = \"Cookie: .ROBLOSECURITY={cookie}\"\nheader = \"Accept: application/json\"\n");
    let mut child = Command::new("curl").args(["-sS", "--max-time", "12", "-K", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_| "curl isn't installed".to_string())?;
    let mut stdin = child.stdin.take().ok_or("couldn't talk to curl")?;
    stdin.write_all(request.as_bytes()).map_err(|e| e.to_string())?;
    drop(stdin);
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let body: Value = serde_json::from_slice(&output.stdout).map_err(|_| "roblox sent something unexpected".to_string())?;
    match body["errors"][0]["message"].as_str() {
        Some(message) => Err(message.to_string()),
        None => Ok(body),
    }
}

pub fn online(profile: &str) -> Result<Value, String> {
    let data = PathBuf::from(config::resolve(Some(profile))?.data_dir);
    let cookie = cookie(&data)?;
    let saved: Option<i64> = fs::read_to_string(data.join("account.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|a| a["user_id"].as_i64()).filter(|n| *n > 0);
    let id = match saved {
        Some(id) => id,
        None => fetch("https://users.roblox.com/v1/users/authenticated", &cookie)?["id"].as_i64().ok_or("that account isn't logged in any more")?,
    };
    let body = fetch(&format!("https://friends.roblox.com/v1/users/{id}/friends/online"), &cookie)?;
    let friends: Vec<Value> = body["data"].as_array().cloned().unwrap_or_default().iter().filter_map(|friend| {
        let presence = &friend["userPresence"];
        let place = presence["placeId"].as_u64().or_else(|| presence["rootPlaceId"].as_u64())?;
        let job = presence["gameInstanceId"].as_str()?;
        Some(json!({"name": friend["name"], "display": friend["displayName"], "place": place.to_string(), "job": job, "location": presence["lastLocation"]}))
    }).collect();
    Ok(json!({"friends": friends}))
}
