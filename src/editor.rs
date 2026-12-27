use crate::syntax;
use crate::theme::paint;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::SystemTime;
use std::{fs, io, path::PathBuf};

pub enum Act {
    Idle,
    Save,
    Run,
    Leave,
    Search,
    Full,
}

type Spot = (usize, usize);

pub struct Editor {
    pub path: PathBuf,
    pub title: String,
    pub script: Option<String>,
    pub json: bool,
    pub dirty: bool,
    pub target: Option<String>,
    pub autoexec: bool,
    pub modified: Option<SystemTime>,
    clip: Option<String>,
    anchor: Option<Spot>,
    undo: Vec<(Vec<String>, Spot)>,
    crlf: bool,
    lines: Vec<String>,
    row: usize,
    col: usize,
    top: usize,
    left: usize,
}

fn to_clipboard(text: &str) {
    for (program, args) in [("wl-copy", vec![]), ("xclip", vec!["-selection", "clipboard", "-i"]), ("xsel", vec!["--clipboard", "--input"])] {
        if let Ok(mut child) = Command::new(program).args(&args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            break;
        }
    }
    let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::new();
    for chunk in text.as_bytes().chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            encoded.push(if i <= chunk.len() { table[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    print!("\x1b]52;c;{encoded}\x07");
    let _ = io::stdout().flush();
}

fn byte(line: &str, col: usize) -> usize {
    line.char_indices().nth(col).map_or(line.len(), |(index, _)| index)
}

fn visual(line: &str, col: usize) -> usize {
    line.chars().take(col).map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

fn kind(c: char) -> u8 {
    if c.is_whitespace() { 0 } else if c.is_alphanumeric() || c == '_' { 1 } else { 2 }
}

fn word_left(line: &str, col: usize) -> usize {
    let chars: Vec<char> = line.chars().collect();
    let mut at = col.min(chars.len());
    while at > 0 && kind(chars[at - 1]) == 0 {
        at -= 1;
    }
    if at > 0 {
        let group = kind(chars[at - 1]);
        while at > 0 && kind(chars[at - 1]) == group {
            at -= 1;
        }
    }
    at
}

fn word_right(line: &str, col: usize) -> usize {
    let chars: Vec<char> = line.chars().collect();
    let mut at = col.min(chars.len());
    while at < chars.len() && kind(chars[at]) == 0 {
        at += 1;
    }
    if at < chars.len() {
        let group = kind(chars[at]);
        while at < chars.len() && kind(chars[at]) == group {
            at += 1;
        }
    }
    at
}

fn stamp(path: &PathBuf) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl Editor {
    pub fn open(path: PathBuf, title: String, script: Option<String>, json: bool) -> io::Result<Editor> {
        let text = fs::read_to_string(&path)?;
        if text.len() > 1 << 20 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "too big to edit here, hit shift+e"));
        }
        let lines = text.split('\n').map(|line| line.trim_end_matches('\r').to_string()).collect();
        let modified = stamp(&path);
        Ok(Editor { path, title, script, json, dirty: false, target: None, autoexec: false, modified, clip: None, anchor: None, undo: Vec::new(), crlf: text.contains("\r\n"), lines, row: 0, col: 0, top: 0, left: 0 })
    }

    pub fn reload_if_changed(&mut self) -> bool {
        if self.dirty || stamp(&self.path) == self.modified {
            return false;
        }
        let Ok(text) = fs::read_to_string(&self.path) else { return false };
        self.lines = text.split('\n').map(|line| line.trim_end_matches('\r').to_string()).collect();
        self.modified = stamp(&self.path);
        self.anchor = None;
        self.row = self.row.min(self.lines.len() - 1);
        self.col = self.col.min(self.lines[self.row].chars().count());
        true
    }

    pub fn save(&mut self) -> io::Result<()> {
        let text = self.lines.join(if self.crlf { "\r\n" } else { "\n" });
        fs::write(&self.path, &text)?;
        self.modified = stamp(&self.path);
        self.dirty = false;
        if self.json {
            serde_json::from_str::<serde_json::Value>(&text).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("saved, but the json is broken: {error}")))?;
        }
        Ok(())
    }

    fn range(&self) -> Option<(Spot, Spot)> {
        let here = (self.row, self.col);
        self.anchor.filter(|a| *a != here).map(|a| (a.min(here), a.max(here)))
    }

    pub fn has_selection(&self) -> bool {
        self.range().is_some()
    }

    fn selected(&self) -> String {
        let Some(((from_row, from_col), (to_row, to_col))) = self.range() else { return self.lines[self.row].clone() };
        (from_row..=to_row).map(|row| {
            let line = &self.lines[row];
            let start = if row == from_row { byte(line, from_col) } else { 0 };
            let end = if row == to_row { byte(line, to_col) } else { line.len() };
            line[start..end].to_string()
        }).collect::<Vec<_>>().join("\n")
    }

    fn remember(&mut self) {
        self.undo.push((self.lines.clone(), (self.row, self.col)));
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
        self.dirty = true;
    }

    fn cut_range(&mut self, from: Spot, to: Spot) {
        let tail = self.lines[to.0][byte(&self.lines[to.0], to.1)..].to_string();
        let keep = byte(&self.lines[from.0], from.1);
        self.lines[from.0].truncate(keep);
        self.lines[from.0].push_str(&tail);
        self.lines.drain(from.0 + 1..=to.0);
        (self.row, self.col) = from;
        self.anchor = None;
    }

    fn drop_selection(&mut self) -> bool {
        match self.range() {
            Some((from, to)) => {
                self.cut_range(from, to);
                true
            }
            None => false,
        }
    }

    fn insert(&mut self, text: &str) {
        self.remember();
        self.drop_selection();
        self.anchor = None;
        let parts: Vec<&str> = text.split('\n').collect();
        let line = self.lines[self.row].clone();
        let (head, tail) = line.split_at(byte(&line, self.col));
        if parts.len() == 1 {
            self.lines[self.row] = format!("{head}{}{tail}", parts[0]);
            self.col += parts[0].chars().count();
        } else {
            self.lines[self.row] = format!("{head}{}", parts[0]);
            let last = parts[parts.len() - 1];
            let mut added: Vec<String> = parts[1..parts.len() - 1].iter().map(|s| s.to_string()).collect();
            added.push(format!("{last}{tail}"));
            let count = added.len();
            self.lines.splice(self.row + 1..self.row + 1, added);
            self.row += count;
            self.col = last.chars().count();
        }
    }

    fn erase(&mut self, forward: bool, word: bool) {
        if self.has_selection() {
            self.remember();
            self.drop_selection();
            return;
        }
        let here = (self.row, self.col);
        let line = &self.lines[self.row];
        let len = line.chars().count();
        let other = if forward {
            if self.col < len { (self.row, if word { word_right(line, self.col) } else { self.col + 1 }) } else if self.row + 1 < self.lines.len() { (self.row + 1, 0) } else { return }
        } else if self.col > 0 {
            (self.row, if word { word_left(line, self.col) } else { self.col - 1 })
        } else if self.row > 0 {
            (self.row - 1, self.lines[self.row - 1].chars().count())
        } else {
            return;
        };
        self.remember();
        self.cut_range(here.min(other), here.max(other));
    }

    fn move_to(&mut self, key: &str) -> bool {
        let last = self.lines.len() - 1;
        let len = self.lines[self.row].chars().count();
        let (base, shift, ctrl) = match key.strip_prefix("\x1b[1;") {
            Some(rest) if rest.len() == 2 => {
                let modifier = rest.as_bytes()[0];
                (format!("\x1b[{}", &rest[1..]), matches!(modifier, b'2' | b'6'), matches!(modifier, b'5' | b'6'))
            }
            _ => (key.to_string(), false, false),
        };
        let (mut row, mut col) = (self.row, self.col);
        match base.as_str() {
            "\x1b[A" => row = row.saturating_sub(1),
            "\x1b[B" => row = (row + 1).min(last),
            "\x1b[5~" | "\x19" => row = row.saturating_sub(20),
            "\x1b[6~" | "\x16" => row = (row + 20).min(last),
            "\x1b[H" | "\x1b[1~" => (row, col) = (if ctrl { 0 } else { row }, 0),
            "\x1b[F" | "\x1b[4~" | "\x05" => (row, col) = if ctrl { (last, self.lines[last].chars().count()) } else { (row, len) },
            "\x1b[D" if col > 0 => col = if ctrl { word_left(&self.lines[row], col) } else { col - 1 },
            "\x1b[D" if row > 0 => (row, col) = (row - 1, self.lines[row - 1].chars().count()),
            "\x1b[C" if col < len => col = if ctrl { word_right(&self.lines[row], col) } else { col + 1 },
            "\x1b[C" if row < last => (row, col) = (row + 1, 0),
            "\x1b[C" | "\x1b[D" => {}
            _ => return false,
        }
        if shift {
            self.anchor.get_or_insert((self.row, self.col));
        } else {
            self.anchor = None;
        }
        self.row = row;
        self.col = col.min(self.lines[row].chars().count());
        true
    }

    pub fn press(&mut self, key: &str) -> Act {
        if let Some(text) = key.strip_prefix("paste:") {
            let clean: String = text.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).collect();
            self.insert(&clean);
            return Act::Idle;
        }
        if self.move_to(key) {
            return Act::Idle;
        }
        match key {
            "\x13" => return Act::Save,
            "\x17" => return Act::Search,
            "\x14" | "\x1b[23~" => return Act::Full,
            "\x18" => return Act::Leave,
            "\x1b" if self.anchor.take().is_some() => {}
            "\x1b" => return Act::Leave,
            "\x12" if self.script.is_some() => return Act::Run,
            "\x01" => {
                self.anchor = Some((0, 0));
                self.row = self.lines.len() - 1;
                self.col = self.lines[self.row].chars().count();
            }
            "\x03" | "\x1b6" => {
                let text = self.selected();
                to_clipboard(&text);
                self.clip = Some(text);
            }
            "\x0b" => {
                let text = self.selected();
                to_clipboard(&text);
                self.clip = Some(text);
                self.remember();
                if !self.drop_selection() {
                    self.lines.remove(self.row);
                    if self.lines.is_empty() {
                        self.lines.push(String::new());
                    }
                    self.row = self.row.min(self.lines.len() - 1);
                    self.col = 0;
                }
            }
            "\x0c" => {
                self.remember();
                self.lines = vec![String::new()];
                (self.row, self.col, self.anchor) = (0, 0, None);
            }
            "\x1a" => {
                if let Some((lines, (row, col))) = self.undo.pop() {
                    self.lines = lines;
                    (self.row, self.col, self.anchor, self.dirty) = (row, col, None, true);
                }
            }
            "\x15" => {
                if let Some(text) = self.clip.clone() {
                    self.insert(&text);
                }
            }
            "\x7f" => self.erase(false, false),
            "\x08" | "\x1b\x7f" | "\x1b[127;5u" => self.erase(false, true),
            "\x1b[3~" => self.erase(true, false),
            "\x1b[3;5~" => self.erase(true, true),
            "\r" | "\n" => {
                let line = &self.lines[self.row];
                let indent: String = line.chars().take(self.col).take_while(|c| *c == ' ' || *c == '\t').collect();
                self.insert(&format!("\n{indent}"));
            }
            "\t" => self.insert("    "),
            text if !text.starts_with('\x1b') && !text.chars().any(char::is_control) => self.insert(text),
            _ => {}
        }
        self.col = self.col.min(self.lines[self.row].chars().count());
        Act::Idle
    }

    pub fn find(&mut self, needle: &str) -> bool {
        let needle = needle.to_lowercase();
        let total = self.lines.len();
        for step in 0..=total {
            let row = (self.row + step) % total;
            let line = self.lines[row].to_lowercase();
            let from = if step == 0 { line.char_indices().nth(self.col + 1).map_or(line.len(), |(i, _)| i) } else { 0 };
            if let Some(found) = line.get(from..).and_then(|rest| rest.find(&needle)) {
                self.row = row;
                self.col = line[..from + found].chars().count();
                self.anchor = None;
                return true;
            }
        }
        false
    }

    pub fn render(&mut self, width: usize, height: usize, number: &str, text: &str, cursor: &str, highlight: bool) -> Vec<String> {
        let room = width.saturating_sub(6);
        let column = visual(&self.lines[self.row], self.col);
        self.top = self.top.min(self.row).max((self.row + 1).saturating_sub(height));
        self.left = self.left.min(column).max((column + 1).saturating_sub(room));
        let mut block = 0u8;
        for line in &self.lines[..self.top.min(self.lines.len())] {
            syntax::scan(line, &mut block);
        }
        let range = self.range();
        self.lines.iter().enumerate().skip(self.top).take(height).map(|(row, line)| {
            let colors = syntax::scan(line, &mut block);
            let mut cells: Vec<(char, u8, Option<&str>)> = Vec::new();
            for (col, c) in line.chars().chain(std::iter::once(' ')).enumerate() {
                let picked = range.is_some_and(|(from, to)| (row, col) >= from && (row, col) < to);
                let mark = if row == self.row && col == self.col { 2 } else { u8::from(picked) };
                let end = col == line.chars().count();
                if end && mark == 0 {
                    break;
                }
                if c == '\t' {
                    cells.extend([(' ', mark, None), (' ', mark.min(1), None), (' ', mark.min(1), None), (' ', mark.min(1), None)]);
                } else if !c.is_control() {
                    cells.push((c, mark, colors.get(col).copied().flatten().filter(|_| highlight)));
                }
            }
            let shown: Vec<(char, u8, Option<&str>)> = cells.into_iter().skip(self.left).take(room).collect();
            let mut body = String::new();
            let mut runs: Vec<Vec<(char, u8, Option<&str>)>> = Vec::new();
            for cell in &shown {
                match runs.last_mut() {
                    Some(run) if run[0].1 == cell.1 && run[0].2 == cell.2 => run.push(*cell),
                    _ => runs.push(vec![*cell]),
                }
            }
            for run in &runs {
                let part: String = run.iter().map(|c| c.0).collect();
                body.push_str(&match run[0].1 {
                    2 => format!("{cursor}{part}\x1b[39m\x1b[49m"),
                    1 => format!("\x1b[7m{}\x1b[27m", paint(text, &part)),
                    _ => paint(run[0].2.unwrap_or(text), &part),
                });
            }
            format!("{}{body}{}", paint(number, &format!("{:>4}  ", row + 1)), " ".repeat(room.saturating_sub(shown.len())))
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(text: &str) -> Editor {
        let path = PathBuf::from(format!("/tmp/tui-editor-{}-{}", std::process::id(), text.len()));
        fs::write(&path, text).unwrap();
        Editor::open(path, "t".into(), None, false).unwrap()
    }

    #[test]
    fn word_delete_selection_clear_and_undo() {
        let mut editor = open("local value = 10");
        editor.press("\x05");
        editor.press("\x08");
        assert_eq!(editor.lines, ["local value = "]);
        editor.press("\x1b\x7f");
        editor.press("\x08");
        assert_eq!(editor.lines, ["local "]);
        editor.press("\x1b[1;2D");
        editor.press("\x1b[1;2D");
        editor.press("x");
        assert_eq!(editor.lines, ["locax"]);
        editor.press("\x01");
        editor.press("z");
        assert_eq!(editor.lines, ["z"]);
        editor.press("\x0c");
        assert_eq!(editor.lines, [""]);
        editor.press("\x1a");
        assert_eq!(editor.lines, ["z"]);
    }

    #[test]
    fn selection_spans_lines() {
        let mut editor = open("one\ntwo\nthree");
        editor.press("\x1b[1;2B");
        editor.press("\x7f");
        assert_eq!(editor.lines, ["two", "three"]);
        editor.press("paste:a\r\nb");
        assert_eq!(editor.lines, ["a", "btwo", "three"]);
    }
}
