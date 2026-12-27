use crate::app::check_target;
use crate::config;
use crate::settings;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::PathBuf;
use std::process::Command;
use std::{env, fs};

fn yes(flag: bool) -> &'static str {
    if flag { "yes" } else { "NO" }
}

fn report() {
    let launcher = settings::launcher();
    let meta = fs::metadata(&launcher);
    println!("launcher     {}", launcher.display());
    println!("  exists     {}", yes(meta.is_ok()));
    println!("  file       {}", yes(meta.as_ref().is_ok_and(|m| m.is_file())));
    println!("  executable {}", yes(meta.as_ref().is_ok_and(|m| m.permissions().mode() & 0o111 != 0)));
    if let Ok(target) = fs::read_link(&launcher) {
        println!("  points to  {}", target.display());
    }
    println!("\nsession");
    for key in ["DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "XDG_SESSION_TYPE", "HOME"] {
        println!("  {key:<26}{}", env::var(key).unwrap_or_else(|_| "(not set)".into()));
    }
    println!("  cwd                       {}", env::current_dir().map_or("(gone)".into(), |p| p.display().to_string()));
    println!("\nprofiles");
    for name in config::list() {
        match config::resolve(Some(&name)) {
            Ok(info) => {
                let data = PathBuf::from(&info.data_dir);
                println!("  {name:<24} data {}  login {}  running {}", yes(data.is_dir()), yes(data.join("state/app/data/sober/cookies").is_file()), yes(config::is_running(&name)));
            }
            Err(error) => println!("  {name:<24} settings problem: {error}"),
        }
    }
    println!("\nsockets");
    let mut found = false;
    for entry in fs::read_dir("/tmp").into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("relapse") && name.ends_with(".sock") && entry.file_type().is_ok_and(|k| k.is_socket()) {
            println!("  {name:<40}{}", config::socket_state(&entry.path()));
            found = true;
        }
    }
    if !found {
        println!("  (none)");
    }
    let newest = fs::read_dir(crate::logs::dir()).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "out")).max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok()).map(|e| e.path());
    println!("\nlast lines of the newest instance log {}", newest.as_ref().map_or(String::new(), |p| p.display().to_string()));
    let text = newest.and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    for line in &lines[lines.len().saturating_sub(15)..] {
        println!("  {line}");
    }
    if lines.is_empty() {
        println!("  (empty)");
    }
}

fn foreground(args: &[String]) {
    let Some(profile) = args.first() else { return println!("usage: relapse-tui --launch <profile> [place id] [job id]") };
    let (place, job) = (args.get(1).map_or("", String::as_str), args.get(2).map_or("", String::as_str));
    if let Err(error) = check_target(place, job) {
        return println!("{error}");
    }
    config::clear_stale_socket(profile);
    let launcher = settings::launcher();
    let mut command = Command::new(&launcher);
    command.args(["--profile", profile, "--no-launch-ui"]);
    if !place.is_empty() {
        let extra = if job.is_empty() { String::new() } else { format!("&gameInstanceId={job}") };
        command.args(["--", &format!("roblox://placeId={place}{extra}")]);
    }
    command.env_clear().envs(settings::desktop_env());
    println!("running {command:?}\n");
    match command.status() {
        Ok(status) => println!("\nthe launcher finished with {status}"),
        Err(error) => println!("\ncouldn't start the launcher: {error}"),
    }
}

pub fn run(args: &[String]) -> bool {
    match args.first().map(String::as_str) {
        Some("--doctor") => report(),
        Some("--launch") => foreground(&args[1..]),
        _ => return false,
    }
    true
}
