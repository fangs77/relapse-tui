use crate::theme::paint;
use std::{fs, io, path::PathBuf};

pub enum Act {
    Idle,
    Save,
    Run,
    Leave,
    Search,
    Full,
}

pub struct Editor {
    pub path: PathBuf,
    pub title: String,
    pub script: Option<String>,
    pub json: bool,
    pub dirty: bool,
    pub target: Option<String>,
    pub autoexec: bool,
    clip: Option<String>,
    crlf: bool,
    lines: Vec<String>,
    row: usize,
    col: usize,
    top: usize,
    left: usize,
}

fn byte(line: &str, col: usize) -> usize {
    line.char_indices().nth(col).map_or(line.len(), |(index, _)| index)
}

fn visual(line: &str, col: usize) -> usize {
    line.chars().take(col).map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

impl Editor {
    pub fn open(path: PathBuf, title: String, script: Option<String>, json: bool) -> io::Result<Editor> {
        let text = fs::read_to_string(&path)?;
        if text.len() > 1 << 20 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "too big to edit here, hit shift+e"));
        }
        let lines = text.split('\n').map(|line| line.trim_end_matches('\r').to_string()).collect();
        Ok(Editor { path, title, script, json, dirty: false, target: None, autoexec: false, clip: None, crlf: text.contains("\r\n"), lines, row: 0, col: 0, top: 0, left: 0 })
    }

    pub fn save(&mut self) -> io::Result<()> {
        let text = self.lines.join(if self.crlf { "\r\n" } else { "\n" });
        fs::write(&self.path, &text)?;
        self.dirty = false;
        if self.json {
            serde_json::from_str::<serde_json::Value>(&text).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("saved, but the json is broken: {error}")))?;
        }
        Ok(())
    }

    fn insert(&mut self, text: &str) {
        let line = &mut self.lines[self.row];
        line.insert_str(byte(line, self.col), text);
        self.col += text.chars().count();
        self.dirty = true;
    }

    pub fn press(&mut self, key: &str) -> Act {
        let last = self.lines.len() - 1;
        let len = self.lines[self.row].chars().count();
        match key {
            "\x13" | "\x0f" => return Act::Save,
            "\x17" => return Act::Search,
            "\x14" | "\x1b[23~" => return Act::Full,
            "\x18" => return Act::Leave,
            "\x01" => self.col = 0,
            "\x05" => self.col = len,
            "\x19" => self.row = self.row.saturating_sub(20),
            "\x16" => self.row = (self.row + 20).min(last),
            "\x0b" => {
                self.clip = Some(self.lines.remove(self.row));
                if self.lines.is_empty() {
                    self.lines.push(String::new());
                }
                self.row = self.row.min(self.lines.len() - 1);
                self.dirty = true;
            }
            "\x15" => {
                if let Some(text) = self.clip.clone() {
                    self.lines.insert(self.row, text);
                    self.row += 1;
                    self.dirty = true;
                }
            }
            "\x12" if self.script.is_some() => return Act::Run,
            "\x1b" => return Act::Leave,
            "\x1b[A" => self.row = self.row.saturating_sub(1),
            "\x1b[B" => self.row = (self.row + 1).min(last),
            "\x1b[5~" => self.row = self.row.saturating_sub(20),
            "\x1b[6~" => self.row = (self.row + 20).min(last),
            "\x1b[H" | "\x1b[1~" => self.col = 0,
            "\x1b[F" | "\x1b[4~" => self.col = len,
            "\x1b[D" if self.col > 0 => self.col -= 1,
            "\x1b[D" if self.row > 0 => {
                self.row -= 1;
                self.col = self.lines[self.row].chars().count();
            }
            "\x1b[C" if self.col < len => self.col += 1,
            "\x1b[C" if self.row < last => {
                self.row += 1;
                self.col = 0;
            }
            "\r" | "\n" => {
                let line = &mut self.lines[self.row];
                let rest = line.split_off(byte(line, self.col));
                let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                self.col = indent.chars().count();
                self.lines.insert(self.row + 1, indent + &rest);
                self.row += 1;
                self.dirty = true;
            }
            "\x7f" if self.col > 0 => {
                let line = &mut self.lines[self.row];
                line.remove(byte(line, self.col - 1));
                self.col -= 1;
                self.dirty = true;
            }
            "\x7f" if self.row > 0 => {
                let current = self.lines.remove(self.row);
                self.row -= 1;
                self.col = self.lines[self.row].chars().count();
                self.lines[self.row].push_str(&current);
                self.dirty = true;
            }
            "\x1b[3~" if self.col < len => {
                let line = &mut self.lines[self.row];
                line.remove(byte(line, self.col));
                self.dirty = true;
            }
            "\x1b[3~" if self.row < last => {
                let next = self.lines.remove(self.row + 1);
                self.lines[self.row].push_str(&next);
                self.dirty = true;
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
                return true;
            }
        }
        false
    }

    pub fn render(&mut self, width: usize, height: usize, number: &str, text: &str, cursor: &str) -> Vec<String> {
        let room = width.saturating_sub(6);
        let column = visual(&self.lines[self.row], self.col);
        self.top = self.top.min(self.row).max((self.row + 1).saturating_sub(height));
        self.left = self.left.min(column).max((column + 1).saturating_sub(room));
        self.lines.iter().enumerate().skip(self.top).take(height).map(|(index, line)| {
            let shown: Vec<char> = line.chars().flat_map(|c| if c == '\t' { vec![' '; 4] } else if c.is_control() { vec![] } else { vec![c] }).skip(self.left).take(room).collect();
            let head = paint(number, &format!("{:>4}  ", index + 1));
            let body = if index == self.row {
                let at = (column - self.left).min(shown.len());
                let before: String = shown[..at].iter().collect();
                let under = shown.get(at).copied().unwrap_or(' ');
                let after: String = shown.iter().skip(at + 1).collect();
                format!("{}{cursor}{under}\x1b[39m\x1b[49m{}", paint(text, &before), paint(text, &after))
            } else {
                paint(text, &shown.iter().collect::<String>())
            };
            let used = shown.len().max(if index == self.row { column - self.left + 1 } else { 0 });
            format!("{head}{body}{}", " ".repeat(room.saturating_sub(used)))
        }).collect()
    }
}
