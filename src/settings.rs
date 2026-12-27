use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::{env, fs, io, io::Write, path::{Path, PathBuf}};

pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default())
}

fn file() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("relapsegtk/settings.ini")
}

pub fn state_dir() -> PathBuf {
    env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".local/state"))
}

fn target_file() -> PathBuf {
    state_dir().join("relapse-tui/target.ini")
}

fn target_source() -> PathBuf {
    let legacy = state_dir().join("relapse-cli/target.ini");
    if !target_file().exists() && legacy.exists() { legacy } else { target_file() }
}

fn read_from(path: &Path, section: &str, key: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let mut lines = text.lines().skip_while(|line| *line != format!("[{section}]")).skip(1).take_while(|line| !line.starts_with('['));
    lines.find_map(|line| line.strip_prefix(&format!("{key}=")).map(str::to_string))
}

fn write_to(path: &Path, section: &str, key: &str, value: &str) -> io::Result<()> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let header = format!("[{section}]");
    let start = lines.iter().position(|line| *line == header).unwrap_or_else(|| {
        lines.push(header.clone());
        lines.len() - 1
    });
    let prefix = format!("{key}=");
    let found = lines.iter().skip(start + 1).take_while(|line| !line.starts_with('[')).position(|line| line.starts_with(&prefix));
    match found {
        Some(offset) => lines[start + 1 + offset] = format!("{prefix}{value}"),
        None => lines.insert(start + 1, format!("{prefix}{value}")),
    }
    if let Some(parent) = path.parent() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(parent)?;
    }
    let mut out = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    out.write_all((lines.join("\n") + "\n").as_bytes())
}

pub fn read(section: &str, key: &str) -> Option<String> {
    read_from(&file(), section, key)
}

pub fn write(section: &str, key: &str, value: &str) -> io::Result<()> {
    write_to(&file(), section, key, value)
}

#[derive(Clone, Default)]
pub struct Target {
    pub place: String,
    pub job: String,
    pub game: String,
    pub profile: String,
    pub live: bool,
}

pub fn join_target() -> Target {
    let source = target_source();
    let get = |key| read_from(&source, "Join", key).unwrap_or_default();
    let place = get("place");
    if place.is_empty() {
        Target { place: get("manual-place"), job: get("manual-job"), ..Target::default() }
    } else {
        Target { place, job: get("job"), game: get("game"), profile: get("profile"), live: true }
    }
}

pub fn save_target(target: &Target) -> io::Result<()> {
    let path = target_file();
    let blank = Target::default();
    let (live, manual) = if target.live { (target, None) } else { (&blank, Some(target)) };
    write_to(&path, "Join", "place", &live.place)?;
    write_to(&path, "Join", "job", &live.job)?;
    write_to(&path, "Join", "profile", &live.profile)?;
    write_to(&path, "Join", "game", &live.game)?;
    if let Some(manual) = manual {
        write_to(&path, "Join", "manual-place", &manual.place)?;
        write_to(&path, "Join", "manual-job", &manual.job)?;
    }
    Ok(())
}

pub fn launcher() -> PathBuf {
    let installed = home().join(".local/bin/relapse-launcher");
    let chosen = read("TUI", "launcher").filter(|p| !p.is_empty()).map(PathBuf::from);
    let saved = read("Launcher", "path").map(PathBuf::from);
    let on_path = env::var_os("PATH").into_iter().flat_map(|p| env::split_paths(&p).collect::<Vec<_>>()).map(|dir| dir.join("relapse-launcher"));
    chosen.into_iter().chain([installed.clone()]).chain(saved).chain(on_path).find(|p| p.is_file()).unwrap_or(installed)
}

pub fn desktop_env() -> Vec<(String, String)> {
    let mut vars: std::collections::BTreeMap<String, String> = env::vars().collect();
    let output = std::process::Command::new("systemctl").args(["--user", "show-environment"]).output();
    if let Ok(output) = output.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()) {
        let session: std::collections::BTreeMap<String, String> = output.lines().filter_map(|l| l.split_once('=')).filter(|(_, v)| !v.starts_with("$'")).map(|(k, v)| (k.to_string(), v.to_string())).collect();
        if session.contains_key("PATH") {
            let current = std::mem::replace(&mut vars, session);
            for key in ["HOME", "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP", "LANG"] {
                if let Some(value) = current.get(key) {
                    vars.entry(key.to_string()).or_insert_with(|| value.clone());
                }
            }
        }
    }
    vars.retain(|key, _| !key.starts_with("LD_") && !["SSL_CERT_FILE", "SSL_CERT_DIR", "CURL_CA_BUNDLE", "REQUESTS_CA_BUNDLE", "OPENSSL_CONF", "OPENSSL_MODULES", "APPDIR", "APPIMAGE"].contains(&key.as_str()));
    vars.into_iter().collect()
}
