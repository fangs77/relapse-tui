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
        print!("\x1b[?1049h\x1b[?25l");
        let _ = io::stdout().flush();
    }

    pub fn leave(&self) {
        print!("\x1b[?25h\x1b[?1049l");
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

pub fn keys() -> Vec<String> {
    unsafe {
        let mut poll = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
        if libc::poll(&mut poll, 1, 100) <= 0 {
            return Vec::new();
        }
        let mut buffer = [0u8; 64];
        let count = libc::read(0, buffer.as_mut_ptr().cast(), buffer.len());
        if count <= 0 {
            return vec!["q".into()];
        }
        let text = String::from_utf8_lossy(&buffer[..count as usize]).into_owned();
        let mut out = Vec::new();
        let mut chars = text.chars().peekable();
        while let Some(first) = chars.next() {
            let mut key = first.to_string();
            if first == '\x1b' && chars.peek() == Some(&'[') {
                key.extend(chars.next());
                while let Some(next) = chars.next() {
                    key.push(next);
                    if next.is_ascii_alphabetic() || next == '~' {
                        break;
                    }
                }
            }
            out.push(key);
        }
        out
    }
}
