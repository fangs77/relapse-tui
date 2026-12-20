use crate::autoexec::{self, Script};
use crate::config;
use crate::client::{Client, Event, Place, Playing};
use crate::editor::{Act, Editor};
use crate::history::{self, Game};
use crate::friends;
use crate::settings::{self, Target};
use crate::term::Term;
use crate::theme::THEMES;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::thread;
use std::{env, fs, io};

const PLACE_HELPER: &str = include_str!("place.luau");

pub const TABS: [&str; 7] = ["scripts", "output", "clients", "profiles", "autoexec", "history", "themes"];

fn check_target(place: &str, job: &str) -> io::Result<()> {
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
    Friends,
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
    CustomJob(String, String),
    Friend(Vec<(String, String, String)>, String),
    ClearTarget,
    Find,
    PlayWith(String),
    FriendLaunch(String, Vec<(String, String, String)>),
    NewAutoexec,
    DeleteAutoexec(String),
    Scope(String),
    Pick(String, Vec<String>),
    Folder,
    Filter,
    SaveOutput,
    Discard,
}

struct Prompt {
    action: Action,
    label: String,
    value: String,
    confirm: bool,
    yes: bool,
    options: Vec<String>,
    choice: usize,
}

pub struct App {
    pub tab: usize,
    pub cursor: [usize; 7],
    pub help: bool,
    pub theme: usize,
    pub folder: PathBuf,
    pub scripts: Vec<String>,
    pub profiles: Vec<String>,
    pub autoexec: Vec<Script>,
    pub history: Vec<Game>,
    pub full: bool,
    events: Option<Sender<Event>>,
    pub clients: Vec<Client>,
    pub logs: Vec<String>,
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
        let mut app = App { tab: 0, cursor: [0; 7], help: false, theme, folder, scripts: vec![], profiles: vec![], autoexec: vec![], history: vec![], full: false, events: None, clients: vec![], logs: vec![], message: "hey, hit ? if you're lost".into(), filter: String::new(), target: settings::join_target(), editor: None, infos: HashMap::new(), failed: HashSet::new(), prompt: None };
        app.refresh();
        Ok(app)
    }

    pub fn visible(&self, tab: usize) -> Vec<String> {
        let source: Vec<String> = match tab {
            0 => self.scripts.clone(),
            1 => self.logs.clone(),
            2 => self.clients.iter().map(|c| c.profile.clone()).collect(),
            3 => self.profiles.clone(),
            4 => self.autoexec.iter().map(|s| s.name.clone()).collect(),
            5 => self.history.iter().map(history::label).collect(),
            _ => THEMES.iter().map(|t| t.name.to_string()).collect(),
        };
        let needle = self.filter.to_lowercase();
        source.into_iter().filter(|item| tab == 2 || item.to_lowercase().contains(&needle)).collect()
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
        for tab in 0..7 {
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
                    client.selected = self.clients.is_empty();
                    let name = client.profile.clone();
                    self.log("info", &name, "connected");
                    self.message = format!("{name} is up, pick it in clients");
                    self.failed.remove(&path);
                    self.clients.push(client);
                    let last = self.clients.len() - 1;
                    self.arm(last, events);
                }
                Err(error) => {
                    if self.failed.insert(path.clone()) {
                        self.log("error", "clients", &format!("couldn't reach {}: {error}", path.display()));
                    }
                }
            }
        }
    }

    pub fn receive(&mut self, (socket, message): Event, events: &Sender<Event>) {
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
            if message["type"] == "friends" {
                self.friends_reply(index, &message);
                return;
            }
            if let Some(user) = message["user"].as_str() {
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
        self.message = "ctrl+o to save, ctrl+x to leave".into();
        Ok(())
    }

    fn launch(&mut self, profile: &str, place: &str, job: &str) -> io::Result<()> {
        let installed = settings::home().join(".local/bin/relapse-launcher");
        let launcher = if installed.exists() { installed } else { settings::read("Launcher", "path").map(PathBuf::from).unwrap_or(installed) };
        let mut command = Command::new(launcher);
        command.args(["--profile", profile, "--no-launch-ui"]);
        check_target(place, job)?;
        if !place.is_empty() {
            let extra = if job.is_empty() { String::new() } else { format!("&gameInstanceId={job}") };
            command.args(["--", &format!("roblox://placeId={place}{extra}")]);
        }
        command.env_remove("LD_PRELOAD").env_remove("LD_AUDIT").env_remove("LD_LIBRARY_PATH");
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn()?;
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
            self.message = if message["failed"] == true { "couldn't read that account's friends".into() } else { "nobody on that friends list is in a game right now".into() };
        } else if self.prompt.is_none() {
            let source = self.clients[index].profile.clone();
            self.menu(Action::Friend(picks, source), "join which friend?", options);
        }
    }

    fn friends_for(&mut self, profile: &str, message: &Value) {
        if let Some(error) = message["error"].as_str() {
            self.message = format!("couldn't get {profile}'s friends: {error}");
            return;
        }
        let (options, picks) = Self::friend_options(message);
        if picks.is_empty() {
            self.message = format!("nobody on {profile}'s friends list is in a game right now");
        } else if self.prompt.is_none() {
            self.menu(Action::FriendLaunch(profile.to_string(), picks), "join which friend?", options);
        }
    }

    fn fetch_friends(&mut self, profile: String) {
        let Some(events) = self.events.clone() else { return };
        self.message = format!("asking roblox who's online for {profile}…");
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

    fn launch_menu(&mut self, profile: String) {
        let mut options = Vec::new();
        let mut picks = Vec::new();
        if !self.target.place.is_empty() {
            options.push(format!("join {}", self.target_text()));
            picks.push(Pick::Target);
        }
        options.push("home, no target".to_string());
        picks.push(Pick::Home);
        options.push("join a friend online…".to_string());
        picks.push(Pick::Friends);
        options.push("pick a place id…".to_string());
        picks.push(Pick::Custom);
        let label = format!("how should {profile} start?");
        self.menu(Action::Launch(profile, picks), &label, options);
    }

    fn ask(&mut self, action: Action, label: &str, value: &str, confirm: bool) {
        self.prompt = Some(Prompt { action, label: label.into(), value: value.into(), confirm, yes: false, options: vec![], choice: 0 });
    }

    pub fn prompt_view(&self) -> Option<(&str, &str, bool, bool, &[String], usize)> {
        self.prompt.as_ref().map(|p| (p.label.as_str(), p.value.as_str(), p.confirm, p.yes, p.options.as_slice(), p.choice))
    }

    fn menu(&mut self, action: Action, label: &str, options: Vec<String>) {
        self.menu_at(action, label, options, 0);
    }

    fn menu_at(&mut self, action: Action, label: &str, options: Vec<String>, choice: usize) {
        self.prompt = Some(Prompt { action, label: label.into(), value: String::new(), confirm: false, yes: false, options, choice });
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
        if client.execute("relapse-tui-place.luau", PLACE_HELPER).is_ok() {
            client.armed = Some(session);
            client.requests = Some(Client::watch_place(client.socket.clone(), events.clone()));
        }
    }

    fn game_name(place: &Place) -> String {
        if place.name.is_empty() { format!("place {}", place.id) } else { place.name.clone() }
    }

    pub fn log(&mut self, level: &str, source: &str, text: &str) {
        let stamp = unsafe {
            let now = libc::time(std::ptr::null_mut());
            let mut parts: libc::tm = std::mem::zeroed();
            libc::localtime_r(&now, &mut parts);
            format!("{:02}:{:02}:{:02}", parts.tm_hour, parts.tm_min, parts.tm_sec)
        };
        for line in text.lines() {
            self.logs.push(format!("{stamp}  {level:<5}  {source}  {line}"));
        }
        let extra = self.logs.len().saturating_sub(5000);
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
                self.message = "ctrl+o to save, ctrl+x to leave".into();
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
                self.message = format!("renamed {old} to {value}");
            }
            Action::DeleteProfile(name) => {
                if value == "y" {
                    config::delete(&name).map_err(|error| bad(&error))?;
                    self.message = format!("{name} went to the trash");
                }
            }
            Action::NewAutoexec => {
                let path = autoexec::create(&value).map_err(|error| bad(&error))?;
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let mut editor = Editor::open(path, name, None, false)?;
                editor.autoexec = true;
                self.editor = Some(editor);
                self.message = "ctrl+o to save, ctrl+x to leave".into();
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
                self.message = if found { "found it".into() } else { "couldn't find that".into() };
            }
            Action::PlayWith(place) => {
                if let Some(profile) = self.profiles.get(value.parse::<usize>().unwrap_or(usize::MAX)).cloned() {
                    self.launch(&profile, &place, "")?;
                }
            }
            Action::FriendLaunch(profile, picks) => {
                if let Some((place, job, _)) = picks.get(value.parse::<usize>().unwrap_or(usize::MAX)) {
                    self.launch(&profile, place, job)?;
                }
            }
            Action::ClearTarget => {
                if value == "y" {
                    self.target = Target::default();
                    settings::save_target(&self.target)?;
                    self.message = "join target cleared, launches go home".into();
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
                Some(Pick::Friends) => self.fetch_friends(profile),
                Some(Pick::Custom) => self.ask(Action::CustomPlace(profile), "place id to join:", "", false),
                _ => self.launch(&profile, "", "")?,
            },
            Action::CustomPlace(profile) => {
                check_target(&value, "")?;
                self.ask(Action::CustomJob(profile, value), "job id? (you can skip this)", "", false);
            }
            Action::CustomJob(profile, place) => self.launch(&profile, &place, &value)?,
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
                io::Write::write_all(&mut file, (self.logs.join("\n") + "\n").as_bytes())?;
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
        if value.is_empty() && !matches!(prompt.action, Action::TargetJob(_) | Action::CustomJob(..) | Action::Filter) {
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
        if key == "\x03" {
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
            ("1" | "2" | "3" | "4" | "5" | "6" | "7", _) => self.tab = key.parse::<usize>().unwrap_or(1) - 1,
            ("\x1b[C" | "\t", _) => self.tab = (self.tab + 1) % 7,
            ("\x1b[D", _) => self.tab = (self.tab + 6) % 7,
            ("\x1b[A" | "k", 1) => self.cursor[1] += 1,
            ("\x1b[B" | "j", 1) => self.cursor[1] = self.cursor[1].saturating_sub(1),
            ("\x1b[A" | "k", tab) => self.cursor[tab] = self.cursor[tab].saturating_sub(1),
            ("\x1b[B" | "j", tab) => self.cursor[tab] += 1,
            ("/", _) => self.ask(Action::Filter, "search:", &self.filter.clone(), false),
            ("R", _) => self.refresh(),
            ("\r" | "e", 0) => if let Some(name) = name {
                let path = self.script_path(&name)?;
                self.editor = Some(Editor::open(path, name.clone(), Some(name), false)?);
                self.message = "ctrl+o to save, ctrl+x to leave".into();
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
            ("s", 1) => self.ask(Action::SaveOutput, "save the output where?", &settings::home().join("relapse-output.txt").to_string_lossy(), false),
            (" ", 2) => if let Some(client) = self.clients.get_mut(self.cursor[2]) { client.selected = !client.selected },
            ("a", 2) => self.clients.iter_mut().for_each(|c| c.selected = true),
            ("f", 2) => if let Some(client) = self.clients.get(self.cursor[2]) {
                let text = match &client.requests {
                    Some(requests) if requests.send(json!({"op": "friends"})).is_ok() => format!("asking {} who's online…", client.profile),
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
                    None => self.message = "that client hasn't reported its game yet, give it a moment".into(),
                }
            },
            ("\r", 3) => if let Some(name) = name { self.launch_menu(name) },
            ("r", 3) => if let Some(name) = name { self.ask(Action::RenameProfile(name.clone()), "new name:", &name, false) },
            ("d", 3) => if let Some(name) = name { self.ask(Action::DeleteProfile(name.clone()), &format!("delete {name}? its data goes to the trash"), "", true) },
            ("u", 3) => if !self.target.place.is_empty() { self.ask(Action::ClearTarget, "clear the join target?", "", true) } else { self.message = "no join target set".into() },
            ("t", 3) => self.ask(Action::TargetPlace, "join place id:", &self.target.place.clone(), false),
            ("n", 3) => self.ask(Action::NewProfile, "name your profile:", "", false),
            ("o", 3) => if let Some(name) = name { self.open_config(Some(name))? },
            ("g", 3) => self.open_config(None)?,
            ("\r" | "e", 4) => if let Some(script) = self.autoexec.iter().find(|s| Some(&s.name) == name.as_ref()) {
                let mut editor = Editor::open(autoexec::path_of(script), script.name.clone(), None, false)?;
                editor.autoexec = true;
                self.editor = Some(editor);
                self.message = "ctrl+o to save, ctrl+x to leave".into();
            },
            ("n", 4) => self.ask(Action::NewAutoexec, "name your autoexec script:", "", false),
            ("s", 4) => if let Some(name) = name { self.menu(Action::Scope(name), "where should it run?", vec!["every profile".into(), "only some profiles…".into()]) },
            ("d", 4) => if let Some(name) = name { self.ask(Action::DeleteAutoexec(name.clone()), &format!("delete {name} for good?"), "", true) },
            ("\r", 5) => if let Some(game) = self.history.iter().find(|g| Some(history::label(g)) == name) {
                let (place, label) = (game.place.clone(), history::label(game));
                let options = self.profiles.clone();
                self.menu(Action::PlayWith(place), &format!("start {label} with:"), options);
            },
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
