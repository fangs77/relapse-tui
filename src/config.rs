use crate::settings::home;
use serde_json::{json, Map, Value};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::{env, fs, io::Write};

pub struct Resolved {
    pub data_dir: String,
    pub workspace: String,
    pub autoexec: String,
    pub autolaunch: Option<Vec<String>>,
    pub environment: Vec<(String, String)>,
}

pub fn config_dir() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("relapse")
}

pub fn data_dir() -> PathBuf {
    env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".local/share")).join("relapse")
}

pub fn profile_path(name: &str) -> PathBuf {
    config_dir().join("profiles").join(name).join("config.json")
}

pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) && name != "." && name != ".."
}

fn strip_comments(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut quoted, mut escaped, mut line, mut block) = (String::new(), false, false, false, false);
    let mut index = 0;
    while index < chars.len() {
        let (c, next) = (chars[index], chars.get(index + 1).copied());
        if line {
            line = c != '\n';
            out.push(if c == '\n' { c } else { ' ' });
        } else if block {
            if c == '*' && next == Some('/') {
                out.push_str("  ");
                index += 1;
                block = false;
            } else {
                out.push(if c == '\n' { c } else { ' ' });
            }
        } else if quoted {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quoted = false;
            }
        } else if c == '"' {
            out.push(c);
            quoted = true;
        } else if c == '/' && next == Some('/') {
            out.push_str("  ");
            index += 1;
            line = true;
        } else if c == '/' && next == Some('*') {
            out.push_str("  ");
            index += 1;
            block = true;
        } else {
            out.push(c);
        }
        index += 1;
    }
    out
}

fn read_object(path: &Path) -> Result<Map<String, Value>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(error.to_string()),
    };
    if text.len() > 1 << 20 || text.contains('\0') {
        return Err("configuration must be utf-8 json smaller than 1 mib".into());
    }
    match serde_json::from_str(&strip_comments(&text)).map_err(|error| error.to_string())? {
        Value::Object(map) => Ok(map),
        _ => Err("configuration must be a json object".into()),
    }
}

fn absolute(value: Option<&Value>, key: &str) -> Result<(), String> {
    match value {
        None => Ok(()),
        Some(Value::String(path)) if !path.is_empty() && Path::new(path).is_absolute() => Ok(()),
        _ => Err(format!("{key} must be an absolute path")),
    }
}

fn autolaunch(value: Option<&Value>) -> Result<Option<Vec<String>>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) if !items.is_empty() && items.iter().all(Value::is_string) && items[0] != "" => Ok(Some(items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())),
        _ => Err("autolaunch must be null or a nonempty string array".into()),
    }
}

fn merge(target: &mut Map<String, Value>, overrides: &Map<String, Value>) {
    for (key, value) in overrides {
        match (target.get_mut(key), value) {
            (Some(Value::Object(current)), Value::Object(over)) => merge(current, over),
            _ => {
                target.insert(key.clone(), value.clone());
            }
        }
    }
}

fn flatten(object: &Map<String, Value>, prefix: &str, out: &mut Vec<(String, String)>) -> Result<(), String> {
    for (key, value) in object {
        let path = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
        let encoded = match value {
            Value::Object(inner) => {
                flatten(inner, &path, out)?;
                continue;
            }
            Value::Bool(flag) => if *flag { "1" } else { "0" }.to_string(),
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            _ => return Err(format!("executor configuration values must be scalar: {path}")),
        };
        let mut name = String::from("RELAPSE_");
        for c in path.chars() {
            match c {
                '.' | '-' => name.push('_'),
                c if c.is_ascii_alphanumeric() || c == '_' => name.push(c.to_ascii_uppercase()),
                _ => return Err(format!("executor configuration key has unsupported characters: {path}")),
            }
        }
        out.push((name, encoded));
    }
    Ok(())
}

pub fn resolve(requested: Option<&str>) -> Result<Resolved, String> {
    let global = read_object(&config_dir().join("config.json"))?;
    let profile = match (requested, global.get("defaultProfile")) {
        (Some(name), _) => name.to_string(),
        (None, None) => "Default".to_string(),
        (None, Some(Value::String(name))) => name.clone(),
        _ => return Err("defaultProfile must be a string".into()),
    };
    if !valid_name(&profile) {
        return Err("invalid profile name".into());
    }
    let selected = read_object(&profile_path(&profile))?;
    let overrides = match selected.get("override") {
        None => Map::new(),
        Some(Value::Object(map)) => map.clone(),
        _ => return Err("profile override must be an object".into()),
    };
    absolute(selected.get("dataDir"), "dataDir")?;
    let data = selected.get("dataDir").and_then(Value::as_str).map_or_else(|| data_dir().join("profiles").join(&profile).to_string_lossy().into_owned(), str::to_string);
    let mut merged = global;
    merge(&mut merged, &overrides);
    merged.shift_remove("defaultProfile");
    absolute(merged.get("workspace"), "workspace")?;
    absolute(merged.get("autoexec"), "autoexec")?;
    let workspace = merged.get("workspace").and_then(Value::as_str).map_or_else(|| data_dir().join("workspace").to_string_lossy().into_owned(), str::to_string);
    let autoexec = merged.get("autoexec").and_then(Value::as_str).map_or_else(|| config_dir().join("autoexec").to_string_lossy().into_owned(), str::to_string);
    let command = autolaunch(merged.get("autolaunch"))?;
    for key in ["workspace", "autoexec", "dataDir", "autolaunch"] {
        merged.shift_remove(key);
    }
    let mut environment = Vec::new();
    flatten(&merged, "", &mut environment)?;
    Ok(Resolved { data_dir: data, workspace, autoexec, autolaunch: command, environment })
}

pub fn lines(info: &Resolved) -> Vec<String> {
    let mut out = vec![
        format!("data       {}", info.data_dir),
        format!("workspace  {}", info.workspace),
        format!("autoexec   {}", info.autoexec),
        format!("autolaunch {}", info.autolaunch.as_ref().map_or("off".to_string(), |a| a.join(" "))),
    ];
    for (key, value) in &info.environment {
        let name = key.strip_prefix("RELAPSE_").unwrap_or(key).to_lowercase();
        let (name, value) = match name.strip_suffix("_enabled") {
            Some(base) if value == "1" || value == "0" => (base.to_string(), (value == "1").to_string()),
            _ => (name, value.clone()),
        };
        out.push(if name.chars().count() <= 10 { format!("{name:<11}{value}") } else { format!("{:<11}{key}={value}", "env") });
    }
    out
}

pub fn list() -> Vec<String> {
    let Ok(entries) = fs::read_dir(config_dir().join("profiles")) else { return Vec::new() };
    let mut names: Vec<String> = entries.flatten().filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| valid_name(name) && fs::symlink_metadata(profile_path(name)).is_ok_and(|m| m.is_file())).collect();
    names.sort();
    names
}

pub fn check(name: Option<&str>) -> Result<(), String> {
    read_object(&name.map_or_else(|| config_dir().join("config.json"), profile_path))?;
    resolve(name).map(|_| ())
}

pub fn create(name: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err("profile names take letters, numbers, . - and _".into());
    }
    let config = profile_path(name);
    if fs::symlink_metadata(&config).is_ok() {
        return Err("that profile already exists".into());
    }
    let root = data_dir().join("profiles");
    let data = root.join(name);
    let fail = |error: std::io::Error| error.to_string();
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&root).map_err(fail)?;
    fs::DirBuilder::new().mode(0o700).create(&data).map_err(fail)?;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(config.parent().ok_or("no parent")?).map_err(fail)?;
    let text = serde_json::to_string_pretty(&json!({"dataDir": data, "override": {}})).map_err(|e| e.to_string())? + "\n";
    let temporary = config.with_extension(format!("tmp.{}", std::process::id()));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary).map_err(fail)?;
    file.write_all(text.as_bytes()).map_err(fail)?;
    fs::rename(&temporary, &config).map_err(fail)
}

fn busy_lock(dir: &Path) -> Result<Option<fs::File>, String> {
    if !dir.is_dir() {
        return Ok(None);
    }
    let file = fs::OpenOptions::new().read(true).write(true).create(true).mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(dir.join(".lock")).map_err(|e| e.to_string())?;
    if unsafe { libc::flock(std::os::unix::io::AsRawFd::as_raw_fd(&file), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("close this profile first, it's still running".into());
    }
    Ok(Some(file))
}

fn profile_data(name: &str) -> PathBuf {
    let explicit = read_object(&profile_path(name)).ok().and_then(|map| map.get("dataDir").and_then(Value::as_str).map(PathBuf::from));
    explicit.unwrap_or_else(|| data_dir().join("profiles").join(name))
}

fn no_replace(from: &Path, to: &Path) -> Result<(), String> {
    let (a, b) = (CString::new(from.as_os_str().as_bytes()).map_err(|e| e.to_string())?, CString::new(to.as_os_str().as_bytes()).map_err(|e| e.to_string())?);
    let result = unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), 1) };
    if result == 0 { Ok(()) } else { Err(std::io::Error::last_os_error().to_string()) }
}

pub fn rename(old: &str, new: &str) -> Result<(), String> {
    if !valid_name(old) || !valid_name(new) {
        return Err("profile names take letters, numbers, . - and _".into());
    }
    if old == new {
        return Ok(());
    }
    let (old_config, new_config) = (config_dir().join("profiles").join(old), config_dir().join("profiles").join(new));
    let (old_default, new_default) = (data_dir().join("profiles").join(old), data_dir().join("profiles").join(new));
    if fs::symlink_metadata(&new_config).is_ok() || fs::symlink_metadata(&new_default).is_ok() {
        return Err("that name's taken".into());
    }
    let data = profile_data(old);
    let moves = data == old_default;
    let _lock = busy_lock(&data)?;
    if moves && old_default.is_dir() {
        no_replace(&old_default, &new_default)?;
    }
    if let Err(error) = no_replace(&old_config, &new_config) {
        if moves && new_default.is_dir() {
            let _ = fs::rename(&new_default, &old_default);
        }
        return Err(error);
    }
    if moves {
        let path = new_config.join("config.json");
        if let Ok(text) = fs::read_to_string(&path) {
            let patched = text.replace(&*old_default.to_string_lossy(), &new_default.to_string_lossy());
            if patched != text {
                fs::write(&path, patched).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

fn removable(path: &Path) -> Result<(), String> {
    let Ok(real) = fs::canonicalize(path) else { return Ok(()) };
    let shared = [home(), data_dir().join("profiles"), config_dir().join("profiles"), home().join(".var/app/org.vinegarhq.Sober")];
    for entry in shared {
        let entry = fs::canonicalize(&entry).unwrap_or(entry);
        if real == entry || entry.starts_with(&real) {
            return Err("that data folder includes shared files, so it can't be deleted".into());
        }
    }
    Ok(())
}

fn trash(path: &Path) -> Result<(), String> {
    if fs::symlink_metadata(path).is_err() {
        return Ok(());
    }
    let base = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".local/share")).join("Trash");
    let (files, info) = (base.join("files"), base.join("info"));
    for dir in [&files, &info] {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(|e| e.to_string())?;
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (mut target, mut count) = (name.clone(), 1);
    while files.join(&target).exists() || info.join(format!("{target}.trashinfo")).exists() {
        count += 1;
        target = format!("{name}.{count}");
    }
    let absolute = fs::canonicalize(path).map_err(|e| e.to_string())?;
    let encoded: String = absolute.as_os_str().as_bytes().iter().map(|&b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let stamp = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut parts: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut parts);
        format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", parts.tm_year + 1900, parts.tm_mon + 1, parts.tm_mday, parts.tm_hour, parts.tm_min, parts.tm_sec)
    };
    let record = info.join(format!("{target}.trashinfo"));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&record).map_err(|e| e.to_string())?;
    file.write_all(format!("[Trash Info]\nPath={encoded}\nDeletionDate={stamp}\n").as_bytes()).map_err(|e| e.to_string())?;
    if let Err(error) = fs::rename(path, files.join(&target)) {
        let _ = fs::remove_file(&record);
        return Err(if error.raw_os_error() == Some(libc::EXDEV) { "can't move it to the trash, it's on another drive".into() } else { error.to_string() });
    }
    Ok(())
}

pub fn delete(name: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err("invalid profile name".into());
    }
    let data = profile_data(name);
    removable(&data)?;
    let _lock = busy_lock(&data)?;
    trash(&data)?;
    trash(&config_dir().join("profiles").join(name))
}

pub fn global_autoexec() -> PathBuf {
    read_object(&config_dir().join("config.json")).ok().and_then(|map| map.get("autoexec").and_then(Value::as_str).filter(|p| Path::new(p).is_absolute()).map(PathBuf::from)).unwrap_or_else(|| config_dir().join("autoexec"))
}

pub fn autoexec_override(profile: &str) -> Result<Option<String>, String> {
    Ok(read_object(&profile_path(profile))?.get("override").and_then(|o| o.get("autoexec")).and_then(Value::as_str).map(str::to_string))
}

pub fn set_autoexec_override(profile: &str, value: Option<&str>) -> Result<(), String> {
    let path = profile_path(profile);
    let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    if strip_comments(&text) != text {
        return Err(format!("{profile}'s settings have comments in them, so set its autoexec folder by hand (o on the profiles tab)"));
    }
    let mut root = read_object(&path)?;
    let mut overrides = match root.remove("override") {
        Some(Value::Object(map)) => map,
        None => Map::new(),
        _ => return Err("profile override must be an object".into()),
    };
    match value {
        Some(folder) => {
            overrides.insert("autoexec".into(), json!(folder));
        }
        None => {
            overrides.shift_remove("autoexec");
        }
    }
    root.insert("override".into(), Value::Object(overrides));
    let out = serde_json::to_string_pretty(&Value::Object(root)).map_err(|e| e.to_string())? + "\n";
    let temporary = path.with_extension(format!("tmp.{}", std::process::id()));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary).map_err(|e| e.to_string())?;
    file.write_all(out.as_bytes()).map_err(|e| e.to_string())?;
    fs::rename(&temporary, &path).map_err(|e| e.to_string())
}

pub fn is_running(profile: &str) -> bool {
    let Ok(info) = resolve(Some(profile)) else { return false };
    let Ok(file) = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(Path::new(&info.data_dir).join(".lock")) else { return false };
    let result = unsafe { libc::flock(std::os::unix::io::AsRawFd::as_raw_fd(&file), libc::LOCK_SH | libc::LOCK_NB) };
    result != 0 && matches!(std::io::Error::last_os_error().raw_os_error(), Some(libc::EWOULDBLOCK))
}

pub fn socket_state(path: &Path) -> &'static str {
    match std::os::unix::net::UnixStream::connect(path) {
        Ok(_) => "listening",
        Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => "stale",
        Err(_) => "unreachable",
    }
}

pub fn clear_stale_socket(profile: &str) {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let path = PathBuf::from(format!("/tmp/relapse-{profile}.sock"));
    let ours = fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_socket() && m.uid() == unsafe { libc::getuid() });
    if ours && socket_state(&path) == "stale" {
        let _ = fs::remove_file(&path);
    }
}
