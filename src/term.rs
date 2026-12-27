use std::io::{self, Write};

pub struct Term(libc::termios);

impl Term {
    pub fn open() -> io::Result<Term> {
        unsafe {
            let mut saved = std::mem::zeroed();
            if libc::tcgetattr(0, &mut saved) != 0 {
                return Err(io::Error::last_os_error());
            }
            let term = Term(saved);
            term.enter();
            Ok(term)
        }
    }

    pub fn enter(&self) {
        unsafe {
            let mut raw = self.0;
            libc::cfmakeraw(&mut raw);
            libc::tcsetattr(0, libc::TCSANOW, &raw);
        }
        print!("\x1b[?1049h\x1b[?25l\x1b[?2004h\x1b[?1000h\x1b[?1006h");
        let _ = io::stdout().flush();
    }

    pub fn leave(&self) {
        print!("\x1b[?1006l\x1b[?1000l\x1b[?2004l\x1b[?25h\x1b[?1049l");
        let _ = io::stdout().flush();
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &self.0) };
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        self.leave();
    }
}

pub fn size() -> (usize, usize) {
    unsafe {
        let mut window: libc::winsize = std::mem::zeroed();
        libc::ioctl(1, libc::TIOCGWINSZ, &mut window);
        (window.ws_col.max(50) as usize, window.ws_row.max(20) as usize)
    }
}

static PASTE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn keys() -> Vec<String> {
    unsafe {
        let mut poll = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
        if libc::poll(&mut poll, 1, 100) <= 0 {
            return Vec::new();
        }
        let mut buffer = [0u8; 4096];
        let count = libc::read(0, buffer.as_mut_ptr().cast(), buffer.len());
        if count <= 0 {
            return vec!["q".into()];
        }
        let chars: Vec<char> = String::from_utf8_lossy(&buffer[..count as usize]).chars().collect();
        let mut out = Vec::new();
        let mut guard = PASTE.lock().unwrap_or_else(|e| e.into_inner());
        let mut i = 0;
        while i < chars.len() {
            if guard.is_some() {
                let rest: String = chars[i..].iter().collect();
                match rest.find("\x1b[201~") {
                    Some(end) => {
                        let mut text = guard.take().unwrap_or_default();
                        text.push_str(&rest[..end]);
                        out.push(format!("paste:{text}"));
                        i += rest[..end].chars().count() + 6;
                    }
                    None => {
                        guard.as_mut().map(|text| text.push_str(&rest));
                        break;
                    }
                }
                continue;
            }
            let first = chars[i];
            i += 1;
            if first == '\x1b' && chars[i..].starts_with(&['[', '2', '0', '0', '~']) {
                *guard = Some(String::new());
                i += 5;
                continue;
            }
            let mut key = first.to_string();
            if first == '\x1b' && chars.get(i) == Some(&'[') {
                key.push('[');
                i += 1;
                while i < chars.len() {
                    key.push(chars[i]);
                    i += 1;
                    if chars[i - 1].is_ascii_alphabetic() || chars[i - 1] == '~' {
                        break;
                    }
                }
            } else if first == '\x1b' && chars.get(i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '\x7f') {
                key.push(chars[i]);
                i += 1;
            }
            out.push(key);
        }
        out
    }
}
