use crate::account;
use crate::autoexec::{self, Script};
use crate::logs::{self, Line};
use crate::process;
use crate::servers;
use crate::config;
use crate::client::{Client, Event, Place, Playing};
use crate::editor::{Act, Editor};
use crate::history::{self, Game};
use crate::links::{self, Saved};
use crate::friends;
use crate::settings::{self, Target};
use crate::term::Term;
use crate::theme::THEMES;
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};
use std::{env, fs, io};

const PLACE_HELPER: &str = include_str!("place.luau");

pub const LOG_LEVELS: [&str; 5] = ["everything", "errors only", "warnings and errors", "launcher and game output", "script and client logs"];

pub struct Options {
    pub editor: String,
    pub highlight: bool,
    pub icon: bool,
    pub usage: bool,
    pub timeout: u64,
}

impl Options {
    fn load() -> Options {
        let flag = |key| settings::read("TUI", key).map_or(true, |v| v != "off");
        Options {
            editor: settings::read("TUI", "editor").unwrap_or_else(|| "custom".into()),
            highlight: flag("highlight"),
            icon: flag("icon"),
            usage: flag("usage"),
            timeout: settings::read("TUI", "message_seconds").and_then(|v| v.parse().ok()).unwrap_or(5),
        }
    }

    pub fn rows(&self) -> [(&'static str, String, &'static str); 5] {
        let on = |flag: bool| if flag { "on".to_string() } else { "off".to_string() };
        [
            ("editor", self.editor.clone(), "nano, vim and neovim use your own config"),
            ("syntax highlighting", on(self.highlight), "color lua code"),
            ("header icon", on(self.icon), "theme art at the top"),
            ("cpu and ram in list", on(self.usage), "usage next to each client"),
            ("status messages", if self.timeout == 0 { "stay".into() } else { format!("{}s", self.timeout) }, "how long messages stay"),
        ]
    }
}

pub const TABS: [&str; 8] = ["scripts", "logs", "clients", "profiles", "autoexec", "history", "themes", "settings"];

pub(crate) fn check_target(place: &str, job: &str) -> io::Result<()> {
    if place.is_empty() && !job.is_empty() {
        return Err(bad("a job id needs a place id"));
    }
    if !place.is_empty() && (!place.chars().all(|c| c.is_ascii_digit()) || place.parse::<i64>().map_or(true, |n| n < 1)) {
        return Err(bad("place id should be a number"));
    }
    let dashes = [8, 13, 18, 23];
    if !job.is_empty() && !(job.len() == 36 && job.char_indices().all(|(i, c)| if dashes.contains(&i) { c == '-' } else { c.is_ascii_hexdigit() })) {
        return Err(bad("that job id doesn't look right"));
    }
    Ok(())
}

fn bad(text: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, text.to_string())
}

#[derive(Clone)]
enum Pick {
    Target,
    Home,
    Custom,
    Friend(String, String),
    Recent(String, String),
    Clear,
}

#[derive(Clone)]
enum Action {
    NewScript,
    Rename(String),
    Delete(String),
    NewProfile,
    RenameProfile(String),
    DeleteProfile(String),
    TargetPlace,
    TargetJob(String),
    Launch(String, Vec<Pick>),
    CustomPlace(String),
    Friend(Vec<(String, String, String)>, String),
    ClearTarget,
    Find,
    PlayWith(String),
    NewAutoexec,
    AddAuto(Vec<String>),
    AddAccount,
    CookieOne,
    CookieMany,
    CookieFile,
    Kill(u64, String),
    DeleteAutoexec(String),
    Scope(String),
    Pick(String, Vec<String>),
    Folder,
    Filter,
    SaveOutput,
    PlaceMenu(String, String),
    Server(String, String, Vec<String>),
    LauncherPath,
    SaveLink,
    SaveGame,
    ForgetGame,
    GamePick(String, Vec<String>),
    SaveLinkPlace(String),
    SaveLinkName(String, String),
    ForgetLink,
    LogLevel,
    Discard,
}

struct Prompt {
    action: Action,
    label: String,
    value: String,
    confirm: bool,
    yes: bool,
    secret: bool,
    options: Vec<String>,
    choice: usize,
}

pub struct App {
    pub options: Options,
    pub tab: usize,
    pub cursor: [usize; 8],
    pub help: bool,
    pub theme: usize,
    pub folder: PathBuf,
    pub scripts: Vec<String>,
    pub profiles: Vec<String>,
    pub autoexec: Vec<Script>,
    pub history: Vec<Game>,
    last_sample: Option<Instant>,
    pub full: bool,
    events: Option<Sender<Event>>,
    pub clients: Vec<Client>,
    pub logs: Vec<Line>,
    pub log_level: usize,
    pub scroll: usize,
    pub focus: bool,
    pub screen: Vec<String>,
    pub hits: Vec<(usize, usize, usize, String)>,
    last_wheel: Option<(bool, Instant)>,
    watched: u64,
    last_poll: Option<Instant>,
    pub message: String,
    pub filter: String,
    pub target: Target,
    pub editor: Option<Editor>,
    pub infos: HashMap<String, Vec<String>>,
    failed: HashSet<PathBuf>,
    prompt: Option<Prompt>,
}

fn scan(base: &Path, dir: &Path, depth: usize, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if path.is_dir() {
            if depth < 8 && !name.starts_with('.') {
                scan(base, &path, depth + 1, out);
            }
        } else if [".lua", ".luau", ".txt"].iter().any(|end| name.ends_with(end)) {
            if let Ok(relative) = path.strip_prefix(base) {
                out.push(relative.to_string_lossy().into_owned());
            }
        }
    }
}

impl App {
    pub fn new() -> io::Result<App> {
        let folder = settings::read("Scripts", "directory").map(PathBuf::from).unwrap_or_else(|| settings::home().join("relapse-scripts-tmpdir"));
        fs::create_dir_all(&folder)?;
        let saved = settings::read("TUI", "theme").or_else(|| settings::read("CLI", "theme"));
        let theme = THEMES.iter().position(|t| Some(t.name) == saved.as_deref()).unwrap_or(0);
        let mut app = App { tab: 0, cursor: [0; 8], options: Options::load(), help: false, theme, folder, scripts: vec![], profiles: vec![], autoexec: vec![], history: vec![], last_sample: None, full: false, events: None, clients: vec![], logs: vec![], log_level: 0, scroll: 0, focus: false, screen: Vec::new(), hits: Vec::new(), last_wheel: None, watched: 0, last_poll: None, message: String::new(), filter: String::new(), target: settings::join_target(), editor: None, infos: HashMap::new(), failed: HashSet::new(), prompt: None };
        app.refresh();
        app.logs = logs::load(&app.profiles);
        Ok(app)
    }

    pub fn log_sources(&self) -> Vec<String> {
        let mut latest: Vec<(u64, String)> = self.profiles.iter().map(|name| (self.logs.iter().rev().find(|line| line.source == *name).map_or(0, |line| line.time), name.clone())).collect();
        latest.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        latest.into_iter().map(|(_, name)| name).chain(["all".to_string()]).collect()
    }

    pub fn log_lines(&self, source: &str) -> Vec<&Line> {
        let needle = self.filter.to_lowercase();
        self.logs.iter().filter(|line| (source == "all" || line.source == source) && self.log_shows(line) && (needle.is_empty() || line.text.to_lowercase().contains(&needle))).collect()
    }

    pub fn poll(&mut self) -> bool {
        if self.last_poll.is_some_and(|at| at.elapsed() < Duration::from_millis(1000)) {
            return false;
        }
        self.last_poll = Some(Instant::now());
        if let Some(folder) = settings::read("Scripts", "directory") {
            self.folder = PathBuf::from(folder);
        }
        let mut hasher = DefaultHasher::new();
        let mut names = Vec::new();
        scan(&self.folder, &self.folder, 0, &mut names);
        let mut paths: Vec<PathBuf> = names.iter().map(|name| self.folder.join(name)).collect();
        let profiles = config::list();
        paths.extend(profiles.iter().map(|name| config::profile_path(name)));
        paths.extend([config::config_dir().join("config.json"), config::global_autoexec(), config::config_dir().join("autoexec-store"), settings::state_dir().join("relapse-tui/history.json"), settings::state_dir().join("relapse-tui/target.ini")]);
        paths.extend(self.autoexec.iter().map(autoexec::path_of));
        for path in paths {
            path.hash(&mut hasher);
            fs::metadata(&path).and_then(|m| m.modified()).ok().hash(&mut hasher);
        }
        let now = hasher.finish();
        let reloaded = self.editor.as_mut().is_some_and(Editor::reload_if_changed);
        if now == self.watched {
            return reloaded;
        }
        self.watched = now;
        self.target = settings::join_target();
        self.refresh();
        true
    }

    pub fn log_shows(&self, line: &Line) -> bool {
        let level = line.level.to_lowercase();
        let by_level = match self.log_level {
            0 => true,
            1 => level.contains("error"),
            2 => level.contains("error") || level.contains("warn"),
            3 => level == "out",
            _ => level != "out",
        };
        by_level
    }

    pub fn visible(&self, tab: usize) -> Vec<String> {
        let source: Vec<String> = match tab {
            0 => self.scripts.clone(),
            1 => self.log_sources(),
            2 => self.clients.iter().map(|c| c.profile.clone()).collect(),
            3 => self.profiles.clone(),
            4 => self.autoexec.iter().map(|s| s.name.clone()).collect(),
            5 => self.history.iter().map(history::label).collect(),
            7 => self.options.rows().iter().map(|row| row.0.to_string()).collect(),
            _ => THEMES.iter().map(|t| t.name.to_string()).collect(),
        };
        let needle = self.filter.to_lowercase();
        source.into_iter().filter(|item| tab == 1 || tab == 2 || item.to_lowercase().contains(&needle)).collect()
    }

    fn refresh(&mut self) {
        self.scripts.clear();
        scan(&self.folder, &self.folder, 0, &mut self.scripts);
        self.scripts.sort();
        self.profiles = config::list();
        self.autoexec = autoexec::list(&self.profiles);
        self.history = history::load();
        self.infos = self.profiles.iter().map(|name| (name.clone(), config::resolve(Some(name)).map_or_else(|error| vec![error], |info| config::lines(&info)))).collect();
        self.clamp();
    }

    fn clamp(&mut self) {
        for tab in 0..8 {
            let size = self.visible(tab).len();
            self.cursor[tab] = self.cursor[tab].min(size.saturating_sub(1));
        }
    }

    fn picked(&self, tab: usize) -> Option<String> {
        self.visible(tab).get(self.cursor[tab]).cloned()
    }

    fn script_path(&self, name: &str) -> io::Result<PathBuf> {
        let name = if name.contains('.') { name.to_string() } else { format!("{name}.luau") };
        if Path::new(&name).components().any(|c| !matches!(c, Component::Normal(_))) {
            return Err(bad("keep it inside your script folder"));
        }
        Ok(self.folder.join(name))
    }

    pub fn discover(&mut self, events: &Sender<Event>) {
        self.events = Some(events.clone());
        let Ok(entries) = fs::read_dir("/tmp") else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let ours = fs::symlink_metadata(&path).map(|m| m.file_type().is_socket() && m.uid() == unsafe { libc::getuid() }).unwrap_or(false);
            let matches = name == "relapse.sock" || (name.starts_with("relapse-") && name.ends_with(".sock"));
            if !ours || !matches || self.clients.iter().any(|c| c.socket == path) {
                continue;
            }
            match Client::connect(path.clone(), events.clone()) {
                Ok(mut client) => {
                    if let Some(name) = self.identify(&client) {
                        client.profile = name;
                    }
                    client.selected = !self.clients.iter().any(|other| other.selected);
                    let name = client.profile.clone();
                    self.log("info", &name, "connected");
                    self.message = format!("{name} connected");
                    self.failed.remove(&path);
                    self.clients.push(client);
                    let last = self.clients.len() - 1;
                    self.arm(last, events);
                }
                Err(error) => {
                    if self.failed.insert(path.clone()) {
                        if error.kind() == io::ErrorKind::ConnectionRefused {
                            self.log("info", "clients", &format!("ignoring {}, nothing is listening on it", path.display()));
                        } else {
                            self.log("error", "clients", &format!("couldn't reach {}: {error}", path.display()));
                        }
                    }
                }
            }
        }
    }

    pub fn sample(&mut self) -> bool {
        let elapsed = match self.last_sample {
            Some(at) if at.elapsed() < Duration::from_millis(1500) => return false,
            Some(at) => at.elapsed().as_secs_f64(),
            None => 0.0,
        };
        self.last_sample = Some(Instant::now());
        let all = process::snapshot();
        let ticks = process::clock_ticks();
        for client in &mut self.clients {
            let (used, rss) = process::usage(client.pid, &all);
            let cores = thread::available_parallelism().map_or(1, |n| n.get()) as f64;
            client.cpu = if client.ticks > 0 && used >= client.ticks && elapsed > 0.0 { ((used - client.ticks) as f64 / (ticks * elapsed * cores) * 100.0).min(100.0) } else { 0.0 };
            client.ticks = used;
            client.ram_kb = rss;
        }
        let stuck: Vec<usize> = self.clients.iter().enumerate().filter(|(_, c)| c.ready && c.user.is_empty() && c.attempts > 0 && c.attempts < 4 && c.armed_at.is_some_and(|at| at.elapsed() > Duration::from_secs(16))).map(|(i, _)| i).collect();
        if let Some(events) = self.events.clone() {
            for index in stuck {
                let name = self.clients[index].profile.clone();
                self.log("warn", &name, "no game info yet, running the helper again");
                self.clients[index].armed = None;
                self.arm(index, &events);
            }
        }
        true
    }

    fn add_accounts(&mut self, cookies: Vec<String>) {
        let Some(events) = self.events.clone() else { return };
        if cookies.is_empty() {
            self.message = "no cookies to add".into();
            return;
        }
        self.message = format!("adding {} account(s), checking each with roblox…", cookies.len());
        thread::spawn(move || {
            let (mut added, mut failed) = (Vec::new(), Vec::new());
            for (index, cookie) in cookies.iter().enumerate() {
                match account::add(cookie) {
                    Ok(name) => added.push(name),
                    Err(error) => failed.push(format!("cookie {}: {error}", index + 1)),
                }
            }
            let _ = events.send((PathBuf::from("accounts:"), Some(json!({"added": added, "failed": failed}))));
        });
    }

    pub fn receive(&mut self, (socket, message): Event, events: &Sender<Event>) {
        if let Some(profile) = socket.to_str().and_then(|s| s.strip_prefix("launch:")) {
            let text = message.as_ref().and_then(|m| m["error"].as_str()).unwrap_or("the launcher stopped").to_string();
            self.log("error", profile, &text);
            self.message = format!("{profile}: {text}");
            return;
        }
        if let Some(profile) = socket.to_str().and_then(|s| s.strip_prefix("logs:")) {
            let lines: Vec<String> = message.as_ref().and_then(|m| m["lines"].as_array()).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
            for line in lines {
                self.log(logs::classify(&line), profile, &line);
            }
            return;
        }
        if let Some(profile) = socket.to_str().and_then(|s| s.strip_prefix("servers:")) {
            let message = message.unwrap_or_default();
            let entries = message["servers"].as_array().cloned().unwrap_or_default();
            if let Some(error) = message["error"].as_str() {
                self.message = format!("couldn't get servers: {error}");
                self.log("error", profile, error);
            } else if entries.is_empty() {
                self.message = if message["private"] == true { "no private servers for this game on that account".into() } else { "no open public servers right now".into() };
            } else if self.prompt.is_none() {
                let pick = |key: &str| entries.iter().map(|e| e[key].as_str().unwrap_or("").to_string()).collect::<Vec<_>>();
                let place = message["place"].as_str().unwrap_or("").to_string();
                self.menu(Action::Server(profile.to_string(), place, pick("job")), "pick a server", pick("label"));
            }
            return;
        }
        if socket.to_str() == Some("accounts:") {
            let message = message.unwrap_or_default();
            let added = message["added"].as_array().map_or(0, Vec::len);
            let failed: Vec<String> = message["failed"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
            for line in &failed {
                self.log("error", "accounts", line);
            }
            self.message = if failed.is_empty() { format!("added {added} account(s)") } else { format!("added {added}, {} failed, see the logs tab", failed.len()) };
            self.refresh();
            return;
        }
        if let Some(profile) = socket.to_str().and_then(|s| s.strip_prefix("friends:")) {
            self.friends_for(profile, &message.unwrap_or_default());
            return;
        }
        let Some(index) = self.clients.iter().position(|c| c.socket == socket) else { return };
        let Some(message) = message else {
            let gone = self.clients.remove(index);
            if let Some(done) = &gone.playing {
                history::record(&done.place, &done.name, &gone.profile, done.start, history::now());
                self.history = history::load();
            }
            self.log("info", &gone.profile, "disconnected");
            self.clamp();
            return;
        };
        if message["channel"] == "place" {
            if let Some(problem) = message["problem"].as_str() {
                let name = self.clients[index].profile.clone();
                self.log("warn", &name, &format!("the game info helper didn't open its channel: {problem}"));
                return;
            }
            if message["type"] == "friends" {
                self.friends_reply(index, &message);
                return;
            }
            if let Some(user) = message["user"].as_str() {
                autoexec::learn(&self.clients[index].profile.clone(), user, &self.profiles);
                self.clients[index].user = user.to_string();
                self.clients[index].display = message["display"].as_str().unwrap_or("").to_string();
            }
            self.track(index, &message);
            self.clients[index].place = message["placeId"].as_str().map(|id| Place {
                id: id.to_string(),
                job: message["jobId"].as_str().unwrap_or("").to_string(),
                name: message["name"].as_str().unwrap_or("").to_string(),
            });
            return;
        }
        self.clients[index].update(&message);
        self.arm(index, events);
        let source = self.clients[index].profile.clone();
        match message["type"].as_str() {
            Some("exec_result") if message["script_id"].as_u64() == self.clients[index].helper_id => {
                if message["phase"] != "submitted" {
                    let detail = message["detail"].as_str().unwrap_or("no reason given");
                    self.log("error", &source, &format!("the game rejected the info helper: {detail}"));
                }
            }
            Some("log") => self.log(message["level"].as_str().unwrap_or("info"), &source, message["text"].as_str().unwrap_or("")),
            Some("exec_result") if message["phase"] != "submitted" => self.log("error", &source, message["detail"].as_str().unwrap_or("script got rejected")),
            _ => {}
        }
    }

    fn run(&mut self, name: &str) -> io::Result<()> {
        let source = fs::read_to_string(self.script_path(name)?)?;
        let mut sent = 0;
        for client in self.clients.iter_mut().filter(|c| c.selected && c.ready) {
            client.execute(name, &source)?;
            sent += 1;
        }
        self.message = if sent == 0 { "nothing's ready yet, check clients".into() } else { format!("sent {name} to {sent}") };
        Ok(())
    }

    fn external(&mut self, path: &Path, term: &Term) -> io::Result<()> {
        let editor = env::var("VISUAL").or_else(|_| env::var("EDITOR")).unwrap_or_else(|_| "nano".into());
        let mut parts = editor.split_whitespace();
        term.leave();
        let status = Command::new(parts.next().unwrap_or("nano")).args(parts).arg(path).status();
        term.enter();
        status.map(|_| ())
    }

    fn open_config(&mut self, name: Option<String>) -> io::Result<()> {
        let path = name.as_deref().map_or_else(|| config::config_dir().join("config.json"), config::profile_path);
        if !path.exists() {
            fs::create_dir_all(path.parent().ok_or_else(|| bad("no parent"))?)?;
            fs::write(&path, "{}\n")?;
        }
        let target = name.clone().unwrap_or_default();
        let title = name.map_or("global settings".into(), |n| format!("{n} settings"));
        let mut editor = Editor::open(path, title, None, true)?;
        editor.target = Some(target);
        self.editor = Some(editor);
        self.message = "ctrl+s to save, ctrl+x to leave".into();
        Ok(())
    }

    fn launch(&mut self, profile: &str, place: &str, job: &str) -> io::Result<()> {
        if config::is_running(profile) {
            return Err(bad("that profile is already running or being maintained"));
        }
        config::clear_stale_socket(profile);
        let launcher = settings::launcher();
        let mut command = Command::new(&launcher);
        command.current_dir(settings::home());
        command.args(["--profile", profile, "--no-launch-ui"]);
        let resolved = job.strip_prefix("share:").and_then(|code| links::resolve(code, profile).ok());
        let (place, job) = resolved.as_ref().map_or((place, job), |(p, j)| (p.as_str(), j.as_str()));
        let special = ["access:", "link:", "share:"].iter().find_map(|kind| job.strip_prefix(kind).map(|code| (*kind, code)));
        if special.is_some_and(|(_, code)| code.is_empty() || !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')) {
            return Err(bad("that server code looks wrong"));
        }
        check_target(place, if special.is_some() { "" } else { job })?;
        if let Err(error) = autoexec::sync(&self.profiles) {
            self.log("warn", profile, &format!("autoexec refresh failed: {error}"));
        }
        if !place.is_empty() {
            let uri = match special {
                Some(("share:", code)) => format!("roblox://navigation/share_links?code={code}&type=Server"),
                Some(("link:", code)) => format!("roblox://experiences/start?placeId={place}&linkCode={code}"),
                Some((_, code)) => format!("roblox://experiences/start?placeId={place}&accessCode={code}"),
                None if job.is_empty() => format!("roblox://placeId={place}"),
                None => format!("roblox://placeId={place}&gameInstanceId={job}"),
            };
            command.args(["--", &uri]);
        }
        command.env_clear().envs(settings::desktop_env());
        let log_path = logs::out_path(profile);
        let mut log = fs::OpenOptions::new().create(true).append(true).mode(0o600).open(&log_path)?;
        let _ = io::Write::write_all(&mut log, format!("--- starting with {}\n", launcher.display()).as_bytes());
        let log_error = log.try_clone()?;
        command.stdin(Stdio::null()).stdout(Stdio::from(log)).stderr(Stdio::from(log_error));
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let mut child = command.spawn()?;
        if !place.is_empty() {
            history::remember(place, job);
        }
        if let Some(events) = self.events.clone() {
            let name = profile.to_string();
            thread::spawn(move || {
                if let Ok(status) = child.wait() {
                    let text = fs::read_to_string(&log_path).unwrap_or_default().to_lowercase();
                    let text = text.rsplit("--- starting").next().unwrap_or("");
                    let last: Vec<&str> = text.lines().rev().take(6).collect();
                    let noisy = last.iter().any(|l| ["error", "fail", "denied", "not found", "cannot", "unable"].iter().any(|w| l.contains(w)));
                    if !status.success() || noisy {
                        let text = fs::read_to_string(&log_path).unwrap_or_default();
                        let text = text.rsplit("--- starting").next().unwrap_or("");
                        let tail: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
                        let tail = tail[tail.len().saturating_sub(2)..].join(" | ");
                        let _ = events.send((PathBuf::from(format!("launch:{name}")), Some(json!({"error": format!("the launcher stopped with {status}: {tail}")}))));
                    }
                }
            });
        }
        self.message = format!("starting {profile}…");
        Ok(())
    }

    pub fn target_text(&self) -> String {
        let target = &self.target;
        if target.place.is_empty() {
            "off".to_string()
        } else if target.live {
            let game = if target.game.is_empty() { format!("place {}", target.place) } else { target.game.clone() };
            format!("{game} · from {}", target.profile)
        } else if target.job.is_empty() {
            target.place.clone()
        } else {
            format!("{} · {}", target.place, target.job)
        }
    }

    fn friend_options(message: &Value) -> (Vec<String>, Vec<(String, String, String)>) {
        let text = |friend: &Value, key: &str| friend[key].as_str().unwrap_or("").to_string();
        let (mut options, mut picks) = (Vec::new(), Vec::new());
        for friend in message["friends"].as_array().cloned().unwrap_or_default() {
            let (name, display, place, job, location) = (text(&friend, "name"), text(&friend, "display"), text(&friend, "place"), text(&friend, "job"), text(&friend, "location"));
            if place.is_empty() || job.is_empty() {
                continue;
            }
            let shown = if display.is_empty() || display == name { format!("@{name}") } else { format!("{display} (@{name})") };
            options.push(if location.is_empty() { shown } else { format!("{shown} · {location}") });
            picks.push((place, job, format!("{}'s game", if display.is_empty() { name } else { display })));
        }
        (options, picks)
    }

    fn friends_reply(&mut self, index: usize, message: &Value) {
        let (options, picks) = Self::friend_options(message);
        if picks.is_empty() {
            self.message = if message["failed"] == true { "couldn't read that account's friends".into() } else { "no friends in a game".into() };
        } else if self.prompt.is_none() {
            let source = self.clients[index].profile.clone();
            self.menu(Action::Friend(picks, source), "join which friend?", options);
        }
    }

    fn friends_for(&mut self, profile: &str, message: &Value) {
        if let Some(error) = message["error"].as_str() {
            self.message = format!("couldn't get {profile}'s friends: {error}");
        }
        let choice = match &self.prompt {
            Some(p) if matches!(&p.action, Action::Launch(name, _) if name == profile) => Some(p.choice),
            _ => None,
        };
        let found = Self::friend_options(message);
        if message["error"].is_null() && found.1.is_empty() {
            self.message = "no friends in a game".into();
        }
        if let Some(choice) = choice {
            self.launch_menu(profile.to_string(), found, choice);
        }
    }

    fn fetch_friends(&mut self, profile: String) {
        let Some(events) = self.events.clone() else { return };
        self.message = "loading friends…".into();
        thread::spawn(move || {
            let reply = friends::online(&profile).unwrap_or_else(|error| json!({"error": error}));
            let _ = events.send((PathBuf::from(format!("friends:{profile}")), Some(reply)));
        });
    }

    fn track(&mut self, index: usize, message: &Value) {
        let now = history::now();
        let client = &mut self.clients[index];
        let place = message["placeId"].as_str().map(str::to_string);
        let name = message["name"].as_str().unwrap_or("").to_string();
        match (client.playing.as_mut(), &place) {
            (Some(current), Some(id)) if current.place == *id => {
                if !name.is_empty() {
                    current.name = name;
                }
            }
            _ => {
                if let Some(done) = client.playing.take() {
                    history::record(&done.place, &done.name, &client.profile, done.start, now);
                }
                client.playing = place.map(|place| Playing { place, name, start: now });
            }
        }
        self.history = history::load();
    }

    fn launch_menu(&mut self, profile: String, friends: (Vec<String>, Vec<(String, String, String)>), choice: usize) {
        let (mut options, mut picks) = (Vec::new(), Vec::new());
        for (place, job) in history::recent() {
            options.push(format!("● recent · {}", history::describe(&place, &job, &self.history)));
            picks.push(Pick::Recent(place, job));
        }
        if !self.target.place.is_empty() {
            options.push(format!("join {}", self.target_text()));
            picks.push(Pick::Target);
        }
        options.push("home".to_string());
        picks.push(Pick::Home);
        for (text, (place, job, _)) in friends.0.iter().zip(friends.1.iter()) {
            options.push(format!("friend · {text}"));
            picks.push(Pick::Friend(place.clone(), job.clone()));
        }
        options.push("place id…".to_string());
        picks.push(Pick::Custom);
        if !self.target.place.is_empty() {
            options.push("clear the join target".to_string());
            picks.push(Pick::Clear);
        }
        let label = format!("start {profile}");
        self.menu_at(Action::Launch(profile, picks), &label, options, choice);
    }

    fn ask(&mut self, action: Action, label: &str, value: &str, confirm: bool) {
        self.prompt = Some(Prompt { action, label: label.into(), value: value.into(), confirm, yes: false, secret: false, options: vec![], choice: 0 });
    }

    pub fn prompt_view(&self) -> Option<(&str, String, bool, bool, &[String], usize)> {
        self.prompt.as_ref().map(|p| (p.label.as_str(), if p.secret { format!("{} characters pasted", p.value.chars().count()) } else { p.value.clone() }, p.confirm, p.yes, p.options.as_slice(), p.choice))
    }

    fn menu(&mut self, action: Action, label: &str, options: Vec<String>) {
        self.menu_at(action, label, options, 0);
    }

    fn menu_at(&mut self, action: Action, label: &str, options: Vec<String>, choice: usize) {
        self.prompt = Some(Prompt { action, label: label.into(), value: String::new(), confirm: false, yes: false, secret: false, options, choice });
    }

    fn pick_menu(&mut self, name: String, chosen: Vec<String>, choice: usize) {
        let mut options: Vec<String> = self.profiles.iter().map(|p| format!("{} {p}", if chosen.contains(p) { "[x]" } else { "[ ]" })).collect();
        options.push("save".into());
        self.menu_at(Action::Pick(name.clone(), chosen), &format!("{name} runs on:"), options, choice);
    }

    fn identify(&self, client: &Client) -> Option<String> {
        let known: Vec<(String, String)> = self.profiles.iter().filter_map(|name| Some((name.clone(), config::resolve(Some(name)).ok()?.data_dir))).collect();
        let mut pid = client.pid;
        for _ in 0..6 {
            if pid <= 1 {
                break;
            }
            let read = |file: &str| fs::read(format!("/proc/{pid}/{file}")).unwrap_or_default();
            let args: Vec<String> = read("cmdline").split(|b| *b == 0).map(|part| String::from_utf8_lossy(part).into_owned()).collect();
            if let Some(name) = args.windows(2).find(|pair| pair[0] == "--profile" && known.iter().any(|(n, _)| *n == pair[1])).map(|pair| pair[1].clone()) {
                return Some(name);
            }
            let env = String::from_utf8_lossy(&[read("environ"), read("cmdline")].concat()).into_owned();
            let mut hits: Vec<&(String, String)> = known.iter().filter(|(_, data)| env.match_indices(data.as_str()).any(|(at, _)| !env[at + data.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))).collect();
            hits.sort_by_key(|(_, data)| std::cmp::Reverse(data.len()));
            if let Some((name, _)) = hits.first() {
                return Some(name.clone());
            }
            let stat = String::from_utf8_lossy(&read("stat")).into_owned();
            pid = stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().nth(1)).and_then(|p| p.parse().ok()).unwrap_or(0);
        }
        self.profiles.iter().find(|name| **name == client.profile).cloned()
    }

    fn arm(&mut self, index: usize, events: &Sender<Event>) {
        let client = &mut self.clients[index];
        if !client.ready || client.armed == Some(client.session()) {
            return;
        }
        let session = client.session();
        if let Ok(id) = client.execute("relapse-tui-place.luau", PLACE_HELPER) {
            client.armed = Some(session);
            client.armed_at = Some(Instant::now());
            client.attempts += 1;
            client.helper_id = Some(id);
            client.requests = Some(Client::watch_place(client.socket.clone(), events.clone()));
        }
    }

    fn game_name(place: &Place) -> String {
        if place.name.is_empty() { format!("place {}", place.id) } else { place.name.clone() }
    }

    pub fn log(&mut self, level: &str, source: &str, text: &str) {
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let entry = Line { time: history::now(), level: level.to_string(), source: source.to_string(), text: line.to_string() };
            logs::append(&entry);
            self.logs.push(entry);
        }
        let extra = self.logs.len().saturating_sub(20_000);
        self.logs.drain(..extra);
    }

    fn finish(&mut self, action: Action, value: String, term: &Term) -> io::Result<()> {
        match action {
            Action::NewScript => {
                let path = self.script_path(&value)?;
                fs::create_dir_all(path.parent().ok_or_else(|| bad("no parent"))?)?;
                fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
                let name = path.strip_prefix(&self.folder).map_or(value, |p| p.to_string_lossy().into_owned());
                self.editor = Some(Editor::open(path, name.clone(), Some(name), false)?);
                self.message = "ctrl+s to save, ctrl+x to leave".into();
            }
            Action::Rename(old) => {
                let target = self.script_path(&value)?;
                if target.exists() {
                    return Err(bad("that name's taken"));
                }
                fs::create_dir_all(target.parent().ok_or_else(|| bad("no parent"))?)?;
                fs::rename(self.script_path(&old)?, target)?;
            }
            Action::Delete(name) => {
                if value == "y" {
                    fs::remove_file(self.script_path(&name)?)?;
                }
            }
            Action::NewProfile => {
                config::create(&value).map_err(|error| bad(&error))?;
                self.message = format!("made {value}");
            }
            Action::RenameProfile(old) => {
                config::rename(&old, &value).map_err(|error| bad(&error))?;
                autoexec::renamed(&old, &value).map_err(|error| bad(&error))?;
                self.message = format!("renamed {old} to {value}");
            }
            Action::DeleteProfile(name) => {
                if value == "y" {
                    config::delete(&name).map_err(|error| bad(&error))?;
                    self.message = format!("{name} went to the trash");
                }
            }
            Action::AddAccount => {
                let (action, label, secret) = match value.as_str() {
                    "0" => (Action::CookieOne, "paste the .ROBLOSECURITY cookie:", true),
                    "1" => (Action::CookieMany, "paste your cookies, one per line:", true),
                    _ => (Action::CookieFile, "path to a file with one cookie per line:", false),
                };
                self.ask(action, label, "", false);
                if let Some(prompt) = self.prompt.as_mut() {
                    prompt.secret = secret;
                }
            }
            Action::CookieOne => self.add_accounts(vec![value]),
            Action::CookieMany => self.add_accounts(value.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()),
            Action::CookieFile => {
                let path = match value.strip_prefix('~') {
                    Some(rest) => settings::home().join(rest.trim_start_matches('/')),
                    None => PathBuf::from(&value),
                };
                let text = fs::read_to_string(&path).map_err(|error| bad(&format!("couldn't read that file: {error}")))?;
                self.add_accounts(text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect());
            }
            Action::Kill(pid, name) => {
                if value == "y" {
                    process::kill_tree(pid).map_err(|error| bad(&error))?;
                    self.message = format!("closing {name}…");
                }
            }
            Action::LogLevel => {
                self.log_level = value.parse::<usize>().unwrap_or(0).min(LOG_LEVELS.len() - 1);
                self.cursor[1] = 0;
            }
            Action::SaveLink => {
                let (mut place, mut job) = links::parse(&value).ok_or_else(|| bad("that isn't a private server link"))?;
                let mut problem = String::new();
                if let Some(code) = job.strip_prefix("share:") {
                    match links::resolve(code, "") {
                        Ok((found, code)) => (place, job) = (Some(found), code),
                        Err(error) => problem = format!("{error}. "),
                    }
                }
                match place {
                    Some(place) => {
                        let name = links::game_name(&place).unwrap_or_default();
                        self.ask(Action::SaveLinkName(place, job), "name this server:", &name, false)
                    }
                    None => self.ask(Action::SaveLinkPlace(job), &format!("{problem}place id:"), "", false),
                }
            }
            Action::SaveLinkPlace(job) => {
                check_target(&value, "")?;
                self.ask(Action::SaveLinkName(value, job), "name this server:", "", false);
            }
            Action::SaveLinkName(place, job) => {
                let mut list = links::load();
                list.retain(|s| s.job != job);
                list.push(Saved { name: value.clone(), place: place.clone(), job });
                links::store(&list)?;
                self.message = format!("saved {value}, it's under private servers for place {place}");
            }
            Action::GamePick(profile, places) => {
                let index = value.parse::<usize>().unwrap_or(usize::MAX);
                if let Some(place) = places.get(index).cloned() {
                    let label = links::games().into_iter().find(|g| g.0 == place).map_or_else(|| place.clone(), |g| g.1);
                    self.menu(Action::PlaceMenu(profile, place), &label, vec!["join game".into(), "browse servers".into(), "private servers".into()]);
                } else if index == places.len() {
                    self.ask(Action::CustomPlace(profile), "place id to join:", "", false);
                } else {
                    self.forget_games();
                }
            }
            Action::SaveGame => {
                let place: String = value.split_once("/games/").map_or(value.as_str(), |(_, rest)| rest).chars().take_while(char::is_ascii_digit).collect();
                if place.is_empty() {
                    return Err(bad("paste a game link or a place id"));
                }
                let name = links::game_name(&place).unwrap_or_else(|| format!("place {place}"));
                let mut games = links::games();
                games.retain(|g| g.0 != place);
                games.push((place, name.clone()));
                links::store_games(&games)?;
                self.message = format!("saved {name}");
            }
            Action::ForgetGame => {
                let mut games = links::games();
                let index = value.parse::<usize>().unwrap_or(usize::MAX);
                if index < games.len() {
                    let gone = games.remove(index);
                    links::store_games(&games)?;
                    self.message = format!("deleted {}", gone.1);
                }
            }
            Action::ForgetLink => {
                let mut list = links::load();
                let index = value.parse::<usize>().unwrap_or(usize::MAX);
                if index < list.len() {
                    let gone = list.remove(index);
                    links::store(&list)?;
                    self.message = format!("deleted {}", gone.name);
                }
            }
            Action::PlaceMenu(profile, place) => match value.as_str() {
                "0" => {
                    self.target = Target { place: place.clone(), ..Target::default() };
                    settings::save_target(&self.target)?;
                    self.launch(&profile, &place, "")?
                }
                choice => {
                    let private = choice == "2";
                    let Some(events) = self.events.clone() else { return Ok(()) };
                    self.message = "loading servers…".into();
                    thread::spawn(move || {
                        let reply = servers::list(&profile, &place, private).unwrap_or_else(|error| json!({"error": error}));
                        let _ = events.send((PathBuf::from(format!("servers:{profile}")), Some(reply)));
                    });
                }
            },
            Action::Server(profile, place, jobs) => {
                match jobs.get(value.parse::<usize>().unwrap_or(usize::MAX)) {
                    Some(job) if job == "delete:" => self.forget_menu(),
                    Some(job) => self.launch(&profile, &place, job)?,
                    None => {}
                }
            }
            Action::LauncherPath => {
                let mut path = match value.strip_prefix('~') {
                    Some(rest) => settings::home().join(rest.trim_start_matches('/')),
                    None => PathBuf::from(&value),
                };
                if value != "auto" {
                    if path.is_dir() {
                        path = path.join("relapse-launcher");
                    }
                    if !path.is_file() {
                        return Err(bad(&format!("no launcher at {}", path.display())));
                    }
                }
                let stored = if value == "auto" { String::new() } else { path.to_string_lossy().into_owned() };
                settings::write("TUI", "launcher", &stored)?;
                self.message = format!("launcher: {}", settings::launcher().display());
            }
            Action::AddAuto(names) => {
                let Some(script) = names.get(value.parse::<usize>().unwrap_or(usize::MAX)).cloned() else { return Ok(()) };
                let name = autoexec::add(&self.folder.join(&script)).map_err(|error| bad(&error))?;
                autoexec::sync(&self.profiles).map_err(|error| bad(&error))?;
                self.autoexec = autoexec::list(&self.profiles);
                self.menu(Action::Scope(name), "where should it run?", vec!["every profile".into(), "only some profiles…".into()]);
            }
            Action::NewAutoexec => {
                let path = autoexec::create(&value).map_err(|error| bad(&error))?;
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let mut editor = Editor::open(path, name, None, false)?;
                editor.autoexec = true;
                self.editor = Some(editor);
                self.message = "ctrl+s to save, ctrl+x to leave".into();
            }
            Action::DeleteAutoexec(name) => {
                if value == "y" {
                    let notes = autoexec::delete(&name, &self.profiles).map_err(|error| bad(&error))?;
                    self.message = format!("deleted {name} {notes}");
                }
            }
            Action::Scope(name) => {
                if value == "0" {
                    let notes = autoexec::set_scope(&name, None, &self.profiles).map_err(|error| bad(&error))?;
                    self.message = format!("{name} runs on every profile {notes}");
                } else {
                    let current = self.autoexec.iter().find(|s| s.name == name).and_then(|s| s.scope.clone()).unwrap_or_default();
                    self.pick_menu(name, current, 0);
                }
            }
            Action::Pick(name, mut chosen) => {
                let index = value.parse::<usize>().unwrap_or(usize::MAX);
                if let Some(profile) = self.profiles.get(index).cloned() {
                    match chosen.iter().position(|p| *p == profile) {
                        Some(at) => {
                            chosen.remove(at);
                        }
                        None => chosen.push(profile),
                    }
                    self.pick_menu(name, chosen, index);
                } else {
                    let notes = autoexec::set_scope(&name, Some(chosen.clone()), &self.profiles).map_err(|error| bad(&error))?;
                    self.message = format!("{name} runs on {} {notes}", chosen.join(", "));
                }
            }
            Action::Find => {
                let found = self.editor.as_mut().is_some_and(|editor| editor.find(&value));
                self.message = if found { String::new() } else { "couldn't find that".into() };
            }
            Action::PlayWith(place) => {
                if let Some(profile) = self.profiles.get(value.parse::<usize>().unwrap_or(usize::MAX)).cloned() {
                    self.launch(&profile, &place, "")?;
                }
            }
            Action::ClearTarget => {
                if value == "y" {
                    self.target = Target::default();
                    settings::save_target(&self.target)?;
                    self.message = "join target cleared".into();
                }
            }
            Action::Friend(picks, source) => {
                if let Some((place, job, game)) = picks.get(value.parse::<usize>().unwrap_or(usize::MAX)) {
                    self.target = Target { place: place.clone(), job: job.clone(), game: game.clone(), profile: source, live: true };
                    settings::save_target(&self.target)?;
                    self.message = format!("join target is now {game}");
                }
            }
            Action::TargetPlace => {
                check_target(&value, "")?;
                self.ask(Action::TargetJob(value), "job id? (you can skip this)", "", false);
            }
            Action::TargetJob(place) => {
                check_target(&place, &value)?;
                self.target = Target { place, job: value, ..Target::default() };
                settings::save_target(&self.target)?;
                self.message = "join target saved".into();
            }
            Action::Launch(profile, picks) => match picks.get(value.parse::<usize>().unwrap_or(0)) {
                Some(Pick::Target) => {
                    let target = self.target.clone();
                    self.launch(&profile, &target.place, &target.job)?
                }
                Some(Pick::Friend(place, job)) => {
                    let (place, job) = (place.clone(), job.clone());
                    self.launch(&profile, &place, &job)?
                }
                Some(Pick::Recent(place, job)) => {
                    let (place, job) = (place.clone(), job.clone());
                    self.launch(&profile, &place, &job)?
                }
                Some(Pick::Clear) => {
                    self.target = Target::default();
                    settings::save_target(&self.target)?;
                    self.message = "join target cleared".into();
                }
                Some(Pick::Custom) => {
                    let games = links::games();
                    if games.is_empty() {
                        self.ask(Action::CustomPlace(profile), "place id to join:", "", false)
                    } else {
                        let mut options: Vec<String> = games.iter().map(|g| g.1.clone()).collect();
                        options.extend(["another place id…".to_string(), "delete a saved game…".to_string()]);
                        self.menu(Action::GamePick(profile, games.into_iter().map(|g| g.0).collect()), "which game?", options);
                    }
                }
                _ => self.launch(&profile, "", "")?,
            },
            Action::CustomPlace(profile) => {
                check_target(&value, "")?;
                let label = format!("place {value}: what now?");
                self.menu(Action::PlaceMenu(profile, value), &label, vec!["join game".into(), "browse servers".into(), "private servers".into()]);
            }
            Action::Folder => {
                let path = match value.strip_prefix('~') {
                    Some(rest) => settings::home().join(rest.trim_start_matches('/')),
                    None => PathBuf::from(&value),
                };
                fs::create_dir_all(&path)?;
                settings::write("Scripts", "directory", &path.to_string_lossy())?;
                self.folder = path;
            }
            Action::Filter => {
                self.filter = value;
                self.cursor[self.tab] = 0;
            }
            Action::SaveOutput => {
                let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&value)?;
                io::Write::write_all(&mut file, (self.log_lines(&self.picked(1).unwrap_or_else(|| "all".into())).into_iter().map(logs::format).collect::<Vec<_>>().join("\n") + "\n").as_bytes())?;
            }
            Action::Discard => {
                if value == "y" {
                    self.editor = None;
                    self.full = false;
                }
            }
        }
        let _ = term;
        Ok(())
    }

    fn typing(&mut self, key: &str, term: &Term) -> io::Result<()> {
        let Some(mut prompt) = self.prompt.take() else { return Ok(()) };
        if !prompt.options.is_empty() {
            match key {
                "\x1b[A" | "k" => prompt.choice = prompt.choice.saturating_sub(1),
                "\x1b[B" | "j" => prompt.choice = (prompt.choice + 1).min(prompt.options.len() - 1),
                "\r" => {
                    let result = self.finish(prompt.action, prompt.choice.to_string(), term);
                    self.refresh();
                    return result;
                }
                "\x1b" => return Ok(()),
                _ => {}
            }
            self.prompt = Some(prompt);
            return Ok(());
        }
        if prompt.confirm && matches!(key, "\x1b[C" | "\x1b[D" | "\t") {
            prompt.yes = !prompt.yes;
            self.prompt = Some(prompt);
            return Ok(());
        }
        let accepted = if prompt.confirm { key == "y" || (key == "\r" && prompt.yes) } else { key == "\r" };
        let closed = accepted || matches!(key, "\x1b" | "n") && prompt.confirm || key == "\x1b" || (prompt.confirm && key == "\r");
        if !closed {
            if key == "\x7f" {
                prompt.value.pop();
            } else if let Some(text) = key.strip_prefix("paste:") {
                if matches!(prompt.action, Action::CookieMany) {
                    prompt.value.push_str(&text.replace("\r\n", "\n").replace('\r', "\n"));
                } else {
                    prompt.value.extend(text.lines().next().unwrap_or("").chars().filter(|c| !c.is_control()));
                }
            } else if !prompt.confirm && !key.starts_with('\x1b') {
                prompt.value.extend(key.chars().filter(|c| !c.is_control()));
            }
            self.prompt = Some(prompt);
            return Ok(());
        }
        if !accepted {
            return Ok(());
        }
        let value = if prompt.confirm { "y".to_string() } else { prompt.value.trim().to_string() };
        if value.is_empty() && !matches!(prompt.action, Action::TargetJob(_) | Action::Filter) {
            return Ok(());
        }
        let result = self.finish(prompt.action, value, term);
        self.refresh();
        result
    }

    fn typing_in_editor(&mut self, key: &str) -> io::Result<()> {
        let Some(editor) = self.editor.as_mut() else { return Ok(()) };
        match editor.press(key) {
            Act::Idle => {}
            Act::Save | Act::Run => {
                editor.save()?;
                let script = editor.script.clone();
                let title = editor.title.clone();
                let autoexec_edit = editor.autoexec;
                let target = editor.target.clone();
                if let Some(target) = target {
                    config::check(if target.is_empty() { None } else { Some(&target) }).map_err(|error| bad(&format!("saved, but the settings aren't valid: {error}")))?;
                }
                if autoexec_edit {
                    let notes = autoexec::sync(&self.profiles).map_err(|error| bad(&error))?;
                    if !notes.is_empty() {
                        self.message = format!("saved {title}, {notes}");
                        return Ok(());
                    }
                }
                self.message = format!("saved {title}");
                if key == "\x12" {
                    if let Some(name) = script {
                        self.run(&name)?;
                    }
                }
                self.refresh();
            }
            Act::Search => self.ask(Action::Find, "search for:", "", false),
            Act::Full => self.full = !self.full,
            Act::Leave => {
                if editor.dirty {
                    self.ask(Action::Discard, "leave without saving?", "", true);
                } else {
                    self.editor = None;
                    self.full = false;
                    self.message = "back to your list".into();
                }
            }
        }
        Ok(())
    }

    pub fn press(&mut self, key: &str, term: &Term) -> io::Result<bool> {
        let running = self.handle(key, term)?;
        self.hand_off(term)?;
        Ok(running)
    }

    fn forget_games(&mut self) {
        let options: Vec<String> = links::games().into_iter().map(|g| g.1).collect();
        if options.is_empty() {
            self.message = "no saved games".into();
        } else {
            self.menu(Action::ForgetGame, "delete which saved game?", options);
        }
    }

    fn scroll_by(&mut self, up: bool, step: usize) {
        self.scroll = if up == (self.tab == 1) { self.scroll + step } else { self.scroll.saturating_sub(step) };
    }

    fn split() -> (usize, bool) {
        let width = crate::term::size().0 - 6;
        (3 + 24.max(36.min(width * 28 / 100)), width < 70)
    }

    fn mouse(&mut self, key: &str) -> Option<String> {
        let mut parts = key.trim_start_matches("\x1b[<").trim_end_matches(['M', 'm']).split(';').filter_map(|p| p.parse::<usize>().ok());
        let (button, column, line) = (parts.next()?, parts.next()?.saturating_sub(1), parts.next()?.saturating_sub(1));
        match button {
            64 | 65 => self.wheel(button == 64, column),
            0 if key.ends_with('M') => return self.click(column, line),
            _ => {}
        }
        None
    }

    fn step(&mut self, up: bool) {
        let tab = self.tab;
        self.cursor[tab] = if up { self.cursor[tab].saturating_sub(1) } else { self.cursor[tab] + 1 };
        self.scroll = 0;
        self.clamp();
    }

    fn wheel(&mut self, up: bool, column: usize) {
        let (split, narrow) = Self::split();
        let right = if narrow { self.focus } else { column > split };
        if self.editor.is_some() {
            if let Some(editor) = self.editor.as_mut() {
                editor.press(if up { "\x1b[A" } else { "\x1b[B" });
            }
        } else if self.prompt.is_none() && right {
            self.scroll_by(up, 1);
        } else {
            if self.last_wheel.is_some_and(|(direction, at)| direction == up && at.elapsed() < Duration::from_millis(60)) {
                return;
            }
            self.last_wheel = Some((up, Instant::now()));
            match self.prompt.as_mut() {
                Some(prompt) if !prompt.options.is_empty() => {
                    prompt.choice = if up { prompt.choice.saturating_sub(1) } else { (prompt.choice + 1).min(prompt.options.len() - 1) };
                }
                Some(_) => {}
                None => self.step(up),
            }
        }
    }

    fn click(&mut self, column: usize, line: usize) -> Option<String> {
        let row = self.screen.get(line)?.clone();
        let found = |text: &str| row.find(text).map(|at| row[..at].chars().count()).is_some_and(|start| column >= start && column < start + text.chars().count());
        if let Some(prompt) = self.prompt.as_mut() {
            if prompt.confirm {
                if found(" confirm ") {
                    prompt.yes = true;
                    return Some("\r".into());
                }
                return found("cancel").then(|| "\x1b".into());
            }
            let index = prompt.options.iter().position(|option| found(option.trim()))?;
            prompt.choice = index;
            return Some("\r".into());
        }
        if let Some(hit) = self.hits.iter().find(|hit| hit.0 == line && column >= hit.1 && column < hit.2) {
            return Some(hit.3.clone());
        }
        if self.editor.is_some() || self.help {
            return None;
        }
        let top = self.screen.iter().position(|l| l.trim_start().starts_with('╭'))?;
        let rows = self.screen.len().saturating_sub(top + 5);
        if line <= top || line > top + rows {
            return None;
        }
        let (split, narrow) = Self::split();
        if !narrow && column > split {
            self.focus = matches!(self.tab, 0 | 1 | 4);
            return None;
        }
        let first = (self.cursor[self.tab] + 1).saturating_sub(rows);
        let index = first + line - top - 1;
        if index >= self.visible(self.tab).len() {
            return None;
        }
        self.focus = false;
        if self.cursor[self.tab] == index {
            return (self.tab != 1).then(|| "\r".into());
        }
        self.cursor[self.tab] = index;
        self.scroll = 0;
        None
    }

    fn forget_menu(&mut self) {
        let options: Vec<String> = links::load().iter().map(|s| format!("{} · {}", s.name, history::describe(&s.place, "", &self.history))).collect();
        if options.is_empty() {
            self.message = "no saved private servers".into();
        } else {
            self.menu(Action::ForgetLink, "delete which saved server?", options);
        }
    }

    fn hand_off(&mut self, term: &Term) -> io::Result<()> {
        if self.options.editor == "custom" {
            return Ok(());
        }
        let Some(editor) = self.editor.take() else { return Ok(()) };
        let program = if self.options.editor == "neovim" { "nvim".to_string() } else { self.options.editor.clone() };
        term.leave();
        let status = Command::new(&program).arg(&editor.path).status();
        term.enter();
        if status.is_err() {
            self.message = format!("{program} isn't installed, using the custom editor");
            self.editor = Some(editor);
            return Ok(());
        }
        if editor.autoexec {
            autoexec::sync(&self.profiles).map_err(|error| bad(&error))?;
        }
        if let Some(target) = &editor.target {
            config::check((!target.is_empty()).then_some(target.as_str())).map_err(|error| bad(&format!("the settings aren't valid: {error}")))?;
        }
        self.refresh();
        self.message = format!("closed {program}");
        Ok(())
    }

    fn handle(&mut self, key: &str, term: &Term) -> io::Result<bool> {
        if key.starts_with("\x1b[<") {
            return match self.mouse(key) {
                Some(next) => self.handle(&next, term),
                None => Ok(true),
            };
        }
        if let Some(number) = key.strip_prefix("tab:") {
            if self.editor.is_none() {
                self.tab = number.parse::<usize>().unwrap_or(0).min(TABS.len() - 1);
                self.filter.clear();
                (self.help, self.focus, self.scroll) = (false, false, 0);
            }
            return Ok(true);
        }
        if self.focus && self.editor.is_none() && self.prompt.is_none() {
            match key {
                "\x1b[A" | "k" => {
                    self.scroll_by(true, 1);
                    return Ok(true);
                }
                "\x1b[B" | "j" => {
                    self.scroll_by(false, 1);
                    return Ok(true);
                }
                "\x1b" | " " | "\r" => {
                    self.focus = false;
                    return Ok(true);
                }
                "\x1b[C" | "\x1b[D" | "\t" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" => self.focus = false,
                _ => {}
            }
        }
        if key == "\x03" {
            if let Some(editor) = self.editor.as_mut().filter(|e| e.has_selection()) {
                editor.press(key);
                self.message = "copied".into();
                return Ok(true);
            }
            if self.editor.as_ref().is_some_and(|e| e.dirty) && !self.message.starts_with("not saved") {
                self.message = "not saved yet, ctrl+s saves, ctrl+c again quits".into();
                return Ok(true);
            }
            return Ok(false);
        }
        if self.prompt.is_some() {
            self.typing(key, term)?;
            return Ok(true);
        }
        if self.editor.is_some() {
            self.typing_in_editor(key)?;
            return Ok(true);
        }
        if key == "\x1b" {
            if self.help {
                self.help = false;
            } else if !self.filter.is_empty() {
                self.filter.clear();
                self.clamp();
            }
            return Ok(true);
        }
        let name = self.picked(self.tab);
        match (key, self.tab) {
            ("q", _) => return Ok(false),
            ("?", _) => self.help = !self.help,
            ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8", _) => self.tab = key.parse::<usize>().unwrap_or(1) - 1,
            ("\x1b[C" | "\t", _) => self.tab = (self.tab + 1) % 8,
            ("\x1b[D", _) => self.tab = (self.tab + 7) % 8,
            ("\x1b[5~" | "\x1b[1;2A" | "K", tab) => {
                let step = if key == "\x1b[5~" { 10 } else { 1 };
                self.scroll = if tab == 1 { self.scroll + step } else { self.scroll.saturating_sub(step) };
            }
            ("\x1b[6~" | "\x1b[1;2B" | "J", tab) => {
                let step = if key == "\x1b[6~" { 10 } else { 1 };
                self.scroll = if tab == 1 { self.scroll.saturating_sub(step) } else { self.scroll + step };
            }
            ("\x1b[A" | "k", tab) => {
                self.cursor[tab] = self.cursor[tab].saturating_sub(1);
                self.scroll = 0;
            }
            ("\x1b[B" | "j", tab) => {
                self.cursor[tab] += 1;
                self.scroll = 0;
            }
            (" ", 0 | 1 | 4) | ("\r", 1) => self.focus = true,
            ("i", _) => self.ask(Action::SaveGame, "game link or place id:", "", false),
            ("I", _) => self.forget_games(),
            ("v", _) => self.ask(Action::SaveLink, "paste a private server link:", "", false),
            ("V", _) => self.forget_menu(),
            ("/", _) => self.ask(Action::Filter, "search:", &self.filter.clone(), false),
            ("R", _) => self.refresh(),
            ("\r" | "e", 0) => if let Some(name) = name {
                let path = self.script_path(&name)?;
                self.editor = Some(Editor::open(path, name.clone(), Some(name), false)?);
                self.message = "ctrl+s to save, ctrl+x to leave".into();
            },
            ("E", 0) => if let Some(name) = name {
                let path = self.script_path(&name)?;
                self.external(&path, term)?;
            },
            ("x", 0) => if let Some(name) = name { self.run(&name)? } else { self.message = "pick a script first".into() },
            ("n", 0) => self.ask(Action::NewScript, "name your script:", "", false),
            ("r", 0) => if let Some(name) = name { self.ask(Action::Rename(name.clone()), "new name:", &name, false) },
            ("c", 0) => if let Some(name) = name {
                let path = Path::new(&name);
                let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let end = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
                let target = self.script_path(&path.with_file_name(format!("{stem} copy{end}")).to_string_lossy())?;
                if target.exists() {
                    return Err(bad("a copy is already sitting there"));
                }
                fs::copy(self.script_path(&name)?, target)?;
                self.message = "copied".into();
            },
            ("d", 0) => if let Some(name) = name { self.ask(Action::Delete(name.clone()), &format!("delete {name} for good?"), "", true) },
            ("f", 0) => self.ask(Action::Folder, "script folder:", &self.folder.to_string_lossy().into_owned(), false),
            ("c", 1) => self.logs.clear(),
            ("s", 1) => self.ask(Action::SaveOutput, "save what you see where?", &settings::home().join("relapse-logs.txt").to_string_lossy(), false),
            ("l", 1) => self.menu_at(Action::LogLevel, "show which logs?", LOG_LEVELS.iter().map(|l| l.to_string()).collect(), self.log_level),
            (" ", 2) => if let Some(client) = self.clients.get_mut(self.cursor[2]) { client.selected = !client.selected },
            ("x", 2) => if let Some(client) = self.clients.get(self.cursor[2]) {
                let (pid, profile) = (client.pid, client.profile.clone());
                self.ask(Action::Kill(pid, profile.clone()), &format!("close {profile} and everything it started?"), "", true);
                if let Some(prompt) = self.prompt.as_mut() {
                    prompt.yes = true;
                }
            },
            ("a", 3) => self.menu(Action::AddAccount, "add an account", vec!["log in with a cookie".into(), "add many cookies (paste them)".into(), "add many cookies from a file".into()]),
            ("a", 2) => self.clients.iter_mut().for_each(|c| c.selected = true),
            ("f", 2) => if let Some(client) = self.clients.get(self.cursor[2]) {
                let text = match &client.requests {
                    Some(requests) if requests.send(json!({"op": "friends"})).is_ok() => "loading friends…".to_string(),
                    _ => "that client isn't ready for that yet, give it a moment".to_string(),
                };
                self.message = text;
            },
            ("t", 2) => if let Some(client) = self.clients.get(self.cursor[2]) {
                match &client.place {
                    Some(place) => {
                        let game = if place.name.is_empty() { String::new() } else { place.name.clone() };
                        self.target = Target { place: place.id.clone(), job: place.job.clone(), game, profile: client.profile.clone(), live: true };
                        settings::save_target(&self.target)?;
                        self.message = format!("join target is now {}", Self::game_name(place));
                    }
                    None => self.message = "game not reported yet".into(),
                }
            },
            ("\r", 3) => if let Some(name) = name {
                self.launch_menu(name.clone(), (Vec::new(), Vec::new()), history::recent().len());
                self.fetch_friends(name);
            },
            ("r", 3) => if let Some(name) = name { self.ask(Action::RenameProfile(name.clone()), "new name:", &name, false) },
            ("d", 3) => if let Some(name) = name { self.ask(Action::DeleteProfile(name.clone()), &format!("delete {name}? its data goes to the trash"), "", true) },
            ("u", 2 | 3) => if !self.target.place.is_empty() {
                self.ask(Action::ClearTarget, "clear the join target?", "", true);
                if let Some(prompt) = self.prompt.as_mut() {
                    prompt.yes = true;
                }
            } else { self.message = "no join target set".into() },
            ("t", 3) => self.ask(Action::TargetPlace, "join place id:", &self.target.place.clone(), false),
            ("P", 3) => self.ask(Action::LauncherPath, "launcher file or folder (auto = detect):", &settings::launcher().to_string_lossy(), false),
            ("n", 3) => self.ask(Action::NewProfile, "name your profile:", "", false),
            ("o", 3) => if let Some(name) = name { self.open_config(Some(name))? },
            ("g", 3) => self.open_config(None)?,
            ("\r" | "e", 4) => if let Some(script) = self.autoexec.iter().find(|s| Some(&s.name) == name.as_ref()) {
                let mut editor = Editor::open(autoexec::path_of(script), script.name.clone(), None, false)?;
                editor.autoexec = true;
                self.editor = Some(editor);
                self.message = "ctrl+s to save, ctrl+x to leave".into();
            },
            ("a", 0) => if let Some(name) = name { self.finish(Action::AddAuto(vec![name]), "0".into(), term)?; self.tab = 4; },
            ("a", 4) => if self.scripts.is_empty() {
                self.message = "your script folder is empty".into();
            } else {
                self.menu(Action::AddAuto(self.scripts.clone()), "add which script to autoexec?", self.scripts.clone());
            },
            ("n", 4) => self.ask(Action::NewAutoexec, "name your autoexec script:", "", false),
            ("s", 4) => if let Some(name) = name { self.menu(Action::Scope(name), "where should it run?", vec!["every profile".into(), "only some profiles…".into()]) },
            ("d", 4) => if let Some(name) = name { self.ask(Action::DeleteAutoexec(name.clone()), &format!("delete {name} for good?"), "", true) },
            ("\r", 5) => if let Some(game) = self.history.iter().find(|g| Some(history::label(g)) == name) {
                let (place, label) = (game.place.clone(), history::label(game));
                let options = self.profiles.clone();
                self.menu(Action::PlayWith(place), &format!("start {label} with:"), options);
            },
            ("\r" | " ", 7) => {
                let next = |current: &str, list: &[&str]| list[(list.iter().position(|v| *v == current).map_or(0, |i| i + 1)) % list.len()].to_string();
                let flip = |flag: bool| if flag { "off" } else { "on" }.to_string();
                let (key, value) = match self.cursor[7] {
                    0 => ("editor", next(&self.options.editor, &["custom", "nano", "vim", "neovim"])),
                    1 => ("highlight", flip(self.options.highlight)),
                    2 => ("icon", flip(self.options.icon)),
                    3 => ("usage", flip(self.options.usage)),
                    _ => ("message_seconds", next(&self.options.timeout.to_string(), &["3", "5", "10", "0"])),
                };
                settings::write("TUI", key, &value)?;
                self.options = Options::load();
            }
            ("\r", 6) => {
                self.theme = THEMES.iter().position(|t| Some(t.name.to_string()) == name).unwrap_or(0);
                settings::write("TUI", "theme", THEMES[self.theme].name)?;
                self.message = format!("switched to {}", THEMES[self.theme].name);
            }
            _ => {}
        }
        self.clamp();
        Ok(true)
    }
}
