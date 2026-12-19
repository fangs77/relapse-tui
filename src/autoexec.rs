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

fn managed(profile: &str) -> PathBuf {
    config_dir().join("autoexec-profiles").join(profile)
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
            if global.is_file() {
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

pub fn sync(profiles: &[String]) -> Result<String, String> {
    let (global, map) = (config::global_autoexec(), scopes());
    let mut notes = Vec::new();
    for profile in profiles {
        let wanted: Vec<&String> = map.iter().filter(|(name, list)| list.contains(profile) && store().join(name).is_file()).map(|(name, _)| name).collect();
        let folder = managed(profile);
        let folder_text = folder.to_string_lossy().into_owned();
        let current = config::autoexec_override(profile).unwrap_or(None);
        if wanted.is_empty() {
            if current.as_deref() == Some(folder_text.as_str()) {
                config::set_autoexec_override(profile, None)?;
            }
            if folder.is_dir() {
                fs::remove_dir_all(&folder).map_err(|e| e.to_string())?;
            }
            continue;
        }
        if current.as_ref().is_some_and(|c| *c != folder_text) {
            notes.push(format!("{profile} uses its own autoexec folder, skipped"));
            continue;
        }
        if folder.is_dir() {
            fs::remove_dir_all(&folder).map_err(|e| e.to_string())?;
        }
        private_dir(&folder)?;
        for name in files(&global).iter().filter(|n| !wanted.contains(n)) {
            fs::copy(global.join(name), folder.join(name)).map_err(|e| e.to_string())?;
        }
        for name in wanted {
            fs::copy(store().join(name), folder.join(name)).map_err(|e| e.to_string())?;
        }
        if current.is_none() {
            config::set_autoexec_override(profile, Some(&folder_text))?;
        }
    }
    Ok(notes.join(", "))
}

pub fn describe(script: &Script) -> String {
    match &script.scope {
        None => "every profile".to_string(),
        Some(list) if list.is_empty() => "no profile left, it's idle".to_string(),
        Some(list) => list.join(", "),
    }
}

