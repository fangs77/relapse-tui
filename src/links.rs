use crate::settings;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use crate::{config, friends, servers};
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

fn post(code: &str, cookie: &str, token: &str) -> Option<String> {
    let request = format!("url = \"https://apis.roblox.com/sharelinks/v1/resolve-link\"\nrequest = \"POST\"\nheader = \"Cookie: .ROBLOSECURITY={cookie}\"\nheader = \"Content-Type: application/json\"\nheader = \"x-csrf-token: {token}\"\ndata = \"{{\\\"linkId\\\":\\\"{code}\\\",\\\"linkType\\\":\\\"Server\\\"}}\"\n");
    let mut child = Command::new("curl").args(["-sS", "-i", "--max-time", "8", "-K", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    child.stdin.take()?.write_all(request.as_bytes()).ok()?;
    Some(String::from_utf8_lossy(&child.wait_with_output().ok()?.stdout).into_owned())
}

fn answer(reply: &str) -> Result<(Option<String>, Option<u64>, String), String> {
    let body: Value = reply.rsplit("\r\n\r\n").next().and_then(|text| serde_json::from_str(text).ok()).ok_or("roblox sent something unexpected")?;
    let data = &body["privateServerInviteData"];
    let code = data["linkCode"].as_str().filter(|c| !c.is_empty() && c.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))).ok_or_else(|| body["errors"][0]["message"].as_str().or(data["status"].as_str()).unwrap_or("the link didn't resolve").to_string())?;
    let place = data["placeId"].as_u64().filter(|p| *p > 0).map(|p| p.to_string());
    Ok((place, data["universeId"].as_u64(), format!("link:{code}")))
}

fn any_cookie(preferred: &str) -> String {
    std::iter::once(preferred.to_string()).chain(config::list()).map(|name| servers::cookie(&name)).find(|c| !c.is_empty()).unwrap_or_default()
}

fn game(universe: u64, cookie: &str) -> Option<Value> {
    friends::fetch(&format!("https://games.roblox.com/v1/games?universeIds={universe}"), cookie).ok().map(|body| body["data"][0].clone())
}

pub fn game_name(place: &str) -> Option<String> {
    let cookie = any_cookie("");
    let universe = friends::fetch(&format!("https://apis.roblox.com/universes/v1/places/{place}/universe"), &cookie).ok()?["universeId"].as_u64()?;
    game(universe, &cookie)?["name"].as_str().map(str::to_string)
}

pub fn resolve(code: &str, preferred: &str) -> Result<(String, String), String> {
    let cookie = any_cookie(preferred);
    if cookie.is_empty() {
        return Err("no profile is logged in".into());
    }
    let run = |token: &str| post(code, &cookie, token).ok_or_else(|| "couldn't reach roblox".to_string());
    let first = run("")?;
    let token = first.lines().find_map(|line| line.split_once(':').filter(|(key, _)| key.eq_ignore_ascii_case("x-csrf-token")).map(|(_, value)| value.trim().to_string()));
    let (place, universe, job) = match token {
        Some(token) => answer(&run(&token)?)?,
        None => answer(&first)?,
    };
    let place = place.or_else(|| game(universe?, &cookie)?["rootPlaceId"].as_u64().map(|p| p.to_string())).ok_or("couldn't tell which game it's for")?;
    Ok((place, job))
}

pub fn games() -> Vec<(String, String)> {
    let value: Value = serde_json::from_str(&fs::read_to_string(settings::state_dir().join("relapse-tui/games.json")).unwrap_or_default()).unwrap_or_default();
    value.as_array().map(|list| list.iter().filter_map(|e| Some((e[0].as_str()?.to_string(), e[1].as_str()?.to_string()))).collect()).unwrap_or_default()
}

pub fn store_games(list: &[(String, String)]) -> std::io::Result<()> {
    let folder = settings::state_dir().join("relapse-tui");
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder)?;
    let value: Vec<Value> = list.iter().map(|(place, name)| json!([place, name])).collect();
    fs::write(folder.join("games.json"), Value::Array(value).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_resolved_share_link() {
        let reply = "HTTP/2 200\r\ncontent-type: application/json\r\n\r\n{\"privateServerInviteData\":{\"placeId\":92988546226876,\"linkCode\":\"334259\"}}";
        assert_eq!(answer(reply), Ok((Some("92988546226876".into()), None, "link:334259".into())));
        let given = "https://www.roblox.com/games/92988546226876/Roll-a-Username?privateServerLinkCode=33425947337971748120978070272761";
        assert_eq!(parse(given), Some((Some("92988546226876".into()), "link:33425947337971748120978070272761".into())));
        assert_eq!(parse("https://www.roblox.com/share?code=7ea7931e1ad55f4ca34a4db4877fd0dd&type=Server"), Some((None, "share:7ea7931e1ad55f4ca34a4db4877fd0dd".into())));
    }

    #[test]
    fn reads_link_forms() {
        assert_eq!(parse("https://www.roblox.com/games/123/name?privateServerLinkCode=abc9"), Some((Some("123".into()), "link:abc9".into())));
        assert_eq!(parse("https://www.roblox.com/share?code=f00&type=Server"), Some((None, "share:f00".into())));
        assert_eq!(parse("https://www.roblox.com/games/123/name"), None);
    }
}
