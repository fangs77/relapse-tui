use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::{env, fs, io, io::Write, path::{Path, PathBuf}};

pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default())
}

fn file() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("relapsegtk/settings.ini")
}

fn state_dir() -> PathBuf {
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
