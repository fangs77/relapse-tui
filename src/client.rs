use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Sender};
use std::{path::PathBuf, thread, time::{Duration, Instant}};

pub struct Place {
    pub id: String,
    pub job: String,
    pub name: String,
}

pub struct Playing {
    pub place: String,
    pub name: String,
    pub start: u64,
}

pub struct Client {
    pub socket: PathBuf,
    pub profile: String,
    pub pid: u64,
    pub ready: bool,
    pub selected: bool,
    pub place: Option<Place>,
    pub playing: Option<Playing>,
    pub cpu: f64,
    pub ram_kb: u64,
    pub ticks: u64,
    pub user: String,
    pub display: String,
    pub requests: Option<Sender<Value>>,
    pub armed: Option<u64>,
    pub armed_at: Option<Instant>,
    pub attempts: u32,
    pub helper_id: Option<u64>,
    session: u64,
    next_id: u64,
    stream: UnixStream,
}

pub type Event = (PathBuf, Option<Value>);

fn send(stream: &mut UnixStream, value: &Value) -> io::Result<()> {
    let body = value.to_string().into_bytes();
    stream.write_all(&(body.len() as u32).to_be_bytes())?;
    stream.write_all(&body)
}

fn receive(stream: &mut UnixStream) -> io::Result<Value> {
    let mut header = [0; 4];
    stream.read_exact(&mut header)?;
    let size = u32::from_be_bytes(header) as usize;
    if size > 16 << 20 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; size];
    stream.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

fn open(socket: &PathBuf, channel: &str) -> io::Result<UnixStream> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(Duration::from_secs(4)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    send(&mut stream, &json!({"version": 1, "channel": channel}))?;
    let reply = receive(&mut stream)?;
    if reply["ok"] != true {
        return Err(io::Error::new(io::ErrorKind::ConnectionRefused, reply["error"].as_str().unwrap_or("the client turned us away").to_string()));
    }
    if reply["version"] != 1 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "unsupported protocol version"));
    }
    Ok(stream)
}

fn peer_pid(stream: &UnixStream) -> Option<u64> {
    use std::os::unix::io::AsRawFd;
    let mut credentials: libc::ucred = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let status = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, std::ptr::addr_of_mut!(credentials).cast(), &mut size) };
    (status == 0 && credentials.pid > 0).then_some(credentials.pid as u64)
}

impl Client {
    pub fn watch_place(socket: PathBuf, events: Sender<Event>) -> Sender<Value> {
        let (requests, queue) = mpsc::channel::<Value>();
        let mut queue = Some(queue);
        thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(14);
            let mut problem = String::new();
            while Instant::now() < deadline {
                let attempt = open(&socket, "relapse-tui.place.v2");
                if let Err(error) = &attempt {
                    problem = error.to_string();
                }
                if let Ok(mut stream) = attempt {
                    let _ = stream.set_read_timeout(None);
                    if let (Ok(mut writer), Some(queue)) = (stream.try_clone(), queue.take()) {
                        thread::spawn(move || {
                            for request in queue {
                                if send(&mut writer, &request).is_err() {
                                    break;
                                }
                            }
                        });
                    }
                    while let Ok(mut message) = receive(&mut stream) {
                        message["channel"] = json!("place");
                        if events.send((socket.clone(), Some(message))).is_err() {
                            return;
                        }
                    }
                    let _ = events.send((socket, Some(json!({"type": "place", "channel": "place"}))));
                    return;
                }
                thread::sleep(Duration::from_millis(250));
            }
            let _ = events.send((socket, Some(json!({"channel": "place", "problem": problem}))));
        });
        requests
    }

    pub fn session(&self) -> u64 {
        self.session
    }

    pub fn connect(socket: PathBuf, events: Sender<Event>) -> io::Result<Client> {
        let mut stream = open(&socket, "@main")?;
        let hello = receive(&mut stream)?;
        stream.set_read_timeout(None)?;
        let mut reader = stream.try_clone()?;
        let path = socket.clone();
        thread::spawn(move || {
            while let Ok(message) = receive(&mut reader) {
                if events.send((path.clone(), Some(message))).is_err() {
                    return;
                }
            }
            let _ = events.send((path, None));
        });
        let profile = socket.file_stem().and_then(|name| name.to_str()).and_then(|name| name.strip_prefix("relapse-")).map(str::to_string).unwrap_or_else(|| hello["profile"].as_str().unwrap_or("no profile").to_string());
        let pid = peer_pid(&stream).unwrap_or_else(|| hello["pid"].as_u64().unwrap_or(0));
        let mut client = Client {
            socket,
            profile,
            pid,
            ready: false,
            selected: false,
            place: None,
            playing: None,
            cpu: 0.0,
            ram_kb: 0,
            ticks: 0,
            user: String::new(),
            display: String::new(),
            requests: None,
            armed: None,
            armed_at: None,
            attempts: 0,
            helper_id: None,
            session: 0,
            next_id: 1,
            stream,
        };
        client.update(&hello);
        Ok(client)
    }

    pub fn update(&mut self, message: &Value) {
        if let Some(ready) = message["ready"].as_bool() {
            self.ready = ready;
            self.session = message["session"].as_u64().unwrap_or(0);
        }
    }

    pub fn execute(&mut self, name: &str, source: &str) -> io::Result<u64> {
        let id = self.next_id;
        let request = json!({"op": "execute", "script_id": self.next_id, "session": self.session, "source": source, "name": name});
        self.next_id += 1;
        send(&mut self.stream, &request).map(|_| id)
    }
}
