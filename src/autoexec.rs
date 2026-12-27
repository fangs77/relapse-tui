use crate::config::{self, config_dir};
use serde_json::json;
use std::collections::BTreeMap;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::{fs, io::Write};

pub struct Script {
    pub name: String,
    pub scope: Option<Vec<String>>,
}

fn store() -> PathBuf {
    config_dir().join("autoexec-store")
}


fn is_script(name: &str) -> bool {
    let lower = name.to_lowercase();
    !name.starts_with('.') && !name.contains('/') && [".lua", ".luau", ".txt"].iter().any(|end| lower.ends_with(end))
}

fn files(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries.flatten().filter(|e| fs::symlink_metadata(e.path()).is_ok_and(|m| m.is_file())).filter_map(|e| e.file_name().into_string().ok()).filter(|n| is_script(n)).collect();
    names.sort();
    names
}

fn scopes() -> BTreeMap<String, Vec<String>> {
    let text = fs::read_to_string(store().join("scopes.json")).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

fn private_dir(path: &Path) -> Result<(), String> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(path).map_err(|e| e.to_string())
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let temporary = path.with_extension(format!("tmp.{}", std::process::id()));
    let mut file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&temporary).map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    fs::rename(&temporary, path).map_err(|e| e.to_string())
}

fn save_scopes(map: &BTreeMap<String, Vec<String>>) -> Result<(), String> {
    private_dir(&store())?;
    write_file(&store().join("scopes.json"), (json!(map).to_string() + "\n").as_bytes())
}

pub fn list(profiles: &[String]) -> Vec<Script> {
    let map = scopes();
    let mut out: Vec<Script> = files(&store()).into_iter().map(|name| {
        let scope = map.get(&name).map(|l| l.iter().filter(|p| profiles.contains(p)).cloned().collect()).unwrap_or_default();
        Script { name, scope: Some(scope) }
    }).collect();
    let taken: Vec<String> = out.iter().map(|s| s.name.clone()).collect();
    out.extend(files(&config::global_autoexec()).into_iter().filter(|n| !taken.contains(n)).map(|name| Script { name, scope: None }));
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn path_of(script: &Script) -> PathBuf {
    if script.scope.is_some() { store().join(&script.name) } else { config::global_autoexec().join(&script.name) }
}

pub fn create(name: &str) -> Result<PathBuf, String> {
    let name = if name.contains('.') { name.to_string() } else { format!("{name}.luau") };
    if !is_script(&name) {
        return Err("autoexec scripts end in .lua, .luau or .txt".into());
    }
    if store().join(&name).exists() || config::global_autoexec().join(&name).exists() {
        return Err("an autoexec script with that name already exists".into());
    }
    let dir = config::global_autoexec();
    private_dir(&dir)?;
    let path = dir.join(&name);
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

fn relocate(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        private_dir(parent)?;
    }
    fs::copy(from, to).map_err(|e| e.to_string())?;
    fs::remove_file(from).map_err(|e| e.to_string())
}

pub fn set_scope(name: &str, scope: Option<Vec<String>>, profiles: &[String]) -> Result<String, String> {
    let (global, kept) = (config::global_autoexec().join(name), store().join(name));
    let mut map = scopes();
    match scope {
        None => {
            if kept.is_file() {
                relocate(&kept, &global)?;
            }
            map.remove(name);
        }
        Some(list) => {
            if list.is_empty() {
                return Err("pick at least one profile".into());
            }
            if global.is_file() && !kept.is_file() {
                relocate(&global, &kept)?;
            }
            map.insert(name.to_string(), list);
        }
    }
    save_scopes(&map)?;
    sync(profiles)
}

pub fn delete(name: &str, profiles: &[String]) -> Result<String, String> {
    for path in [store().join(name), config::global_autoexec().join(name)] {
        if path.is_file() {
            fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
    }
    let mut map = scopes();
    map.remove(name);
    save_scopes(&map)?;
    sync(profiles)
}

fn accounts_file() -> PathBuf {
    store().join("accounts.json")
}

fn learned() -> BTreeMap<String, String> {
    serde_json::from_str(&fs::read_to_string(accounts_file()).unwrap_or_default()).unwrap_or_default()
}

pub fn learn(profile: &str, user: &str, profiles: &[String]) {
    let mut map = learned();
    if user.is_empty() || map.get(profile).is_some_and(|known| known == user) {
        return;
    }
    map.insert(profile.to_string(), user.to_string());
    if private_dir(&store()).is_ok() && write_file(&accounts_file(), json!(map).to_string().as_bytes()).is_ok() && !scopes().is_empty() {
        let _ = sync(profiles);
    }
}

fn identities(profile: &str) -> (Vec<String>, Option<i64>) {
    let mut names = vec![profile.to_lowercase()];
    names.extend(learned().get(profile).map(|n| n.to_lowercase()));
    let saved: serde_json::Value = config::resolve(Some(profile)).ok().and_then(|info| fs::read_to_string(Path::new(&info.data_dir).join("account.json")).ok()).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    names.extend(saved["username"].as_str().map(str::to_lowercase));
    names.retain(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')));
    names.sort();
    names.dedup();
    (names, saved["user_id"].as_i64().filter(|id| *id > 0))
}

fn guarded(source: &str, profiles: &[String]) -> String {
    let (mut names, mut ids) = (Vec::new(), Vec::new());
    for profile in profiles {
        let (known, id) = identities(profile);
        names.extend(known.into_iter().map(|n| format!("[\"{n}\"] = true")));
        ids.extend(id.map(|id| format!("[{id}] = true")));
    }
    format!("local players = game:GetService(\"Players\")\nlocal player = players.LocalPlayer\nwhile not player do\n    task.wait()\n    player = players.LocalPlayer\nend\nif not ({{ {} }})[player.UserId] and not ({{ {} }})[string.lower(player.Name)] then\n    return\nend\n{source}", ids.join(", "), names.join(", "))
}

pub fn sync(profiles: &[String]) -> Result<String, String> {
    let (global, map) = (config::global_autoexec(), scopes());
    let old = config_dir().join("autoexec-profiles");
    let mut notes = Vec::new();
    for profile in profiles {
        let current = config::autoexec_override(profile).unwrap_or(None);
        match current {
            Some(folder) if Path::new(&folder).starts_with(&old) => config::set_autoexec_override(profile, None)?,
            Some(folder) if !map.is_empty() && Path::new(&folder) != global => notes.push(format!("{profile} uses its own autoexec folder, so these don't reach it")),
            _ => {}
        }
    }
    if old.is_dir() {
        fs::remove_dir_all(&old).map_err(|e| e.to_string())?;
    }
    for name in files(&store()).into_iter().filter(|n| map.contains_key(n)) {
        let chosen: Vec<String> = map[&name].iter().filter(|p| profiles.contains(p)).cloned().collect();
        let source = fs::read_to_string(store().join(&name)).map_err(|e| e.to_string())?;
        let target = global.join(&name);
        if chosen.is_empty() {
            let _ = fs::remove_file(&target);
            continue;
        }
        private_dir(&global)?;
        write_file(&target, guarded(&source, &chosen).as_bytes())?;
    }
    Ok(notes.join(", "))
}

pub fn add(source: &Path) -> Result<String, String> {
    let name = source.file_name().and_then(|n| n.to_str()).filter(|n| is_script(n)).ok_or("autoexec scripts end in .lua, .luau or .txt")?.to_string();
    let text = fs::read(source).map_err(|e| e.to_string())?;
    let (kept, global) = (store().join(&name), config::global_autoexec().join(&name));
    let target = if kept.is_file() { kept } else { global };
    if let Some(parent) = target.parent() {
        private_dir(parent)?;
    }
    write_file(&target, &text)?;
    Ok(name)
}

pub fn describe(script: &Script) -> String {
    match &script.scope {
        None => "every profile".to_string(),
        Some(list) if list.is_empty() => "no profile left, it's idle".to_string(),
        Some(list) => list.join(", "),
    }
}


pub fn renamed(old: &str, new: &str) -> Result<(), String> {
    let mut map = scopes();
    for list in map.values_mut() {
        list.iter_mut().filter(|p| *p == old).for_each(|p| *p = new.to_string());
    }
    save_scopes(&map)?;
    sync(&config::list()).map(|_| ())
}
