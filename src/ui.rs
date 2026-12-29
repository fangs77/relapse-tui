use crate::app::{App, TABS};
use crate::theme::{bold, fill, italic, paint, underline, Theme, THEMES};
use std::{fs, io::Write};

const MARGIN: usize = 3;
const GUTTER: usize = 2;

const HELP: [&str; 18] = [
    "1-8 ←→       switch tabs",
    "↑↓ j k       move",
    "/            search (blank resets)",
    "R            reload",
    "q            quit",
    "esc          close, clear search, go back",
    "",
    "scripts      enter edit, x run, n new, r rename, c copy, d delete, a to autoexec, f folder, shift+e external",
    "clients      space tick, a all, t join target, f friends, u unset, x close",
    "profiles     enter start, n new, a add account, r rename, d delete, t target, u unset",
    "             P launcher, o overrides, g global, v save server, V delete server",
    "             i save game, I delete game",
    "autoexec     a add script, enter edit, n new, s where it runs, d delete",
    "logs         ↑↓ profile, ↵ to scroll with ↑↓, l level, / search, c clear, s save",
    "mouse        click tabs, rows, choices and the keys below. wheel scrolls, shift+drag selects",
    "history      enter start",
    "editor       ^s save, ^x exit, ^a all, ^c copy, ^k cut, ^u paste, ^z undo, ^l empty",
    "             ^w search, ^t full screen, ^r save and run, shift+arrows select, ^backspace word",
];

const HINTS: [&[(&str, &str)]; 8] = [
    &[("↵", "edit"), ("x", "run"), ("n", "new"), ("r", "rename"), ("c", "copy"), ("d", "delete"), ("a", "to autoexec"), ("f", "folder"), ("shift+e", "external"), ("space", "scroll preview"), ("/", "filter"), ("v", "save server"), ("i", "save game")],
    &[("↑↓", "profile"), ("↵", "scroll"), ("l", "level"), ("/", "search"), ("c", "clear"), ("s", "save")],
    &[("space", "select"), ("a", "all"), ("t", "join target"), ("f", "friends"), ("u", "unset target"), ("x", "kill")],
    &[("↵", "start"), ("n", "new"), ("a", "add account"), ("r", "rename"), ("d", "delete"), ("t", "target"), ("u", "unset"), ("P", "launcher"), ("o", "overrides"), ("g", "global"), ("/", "filter"), ("v", "save server"), ("V", "delete server"), ("i", "save game"), ("I", "delete game")],
    &[("↵", "edit"), ("a", "add script"), ("n", "new"), ("s", "where it runs"), ("d", "delete"), ("space", "scroll preview"), ("/", "filter")],
    &[("↵", "start"), ("/", "filter")],
    &[("↵", "apply")],
    &[("↵", "change")],
];

const EDITING: &[(&str, &str)] = &[("^s", "save"), ("^x", "exit"), ("^a", "select all"), ("^c", "copy"), ("^k", "cut"), ("^u", "paste"), ("^z", "undo"), ("^l", "clear file"), ("^w", "search"), ("^r", "save + run"), ("^t", "full screen")];

struct Row(String, bool);

fn clean(text: &str) -> String {
    text.replace('\t', "    ").chars().filter(|c| !c.is_control()).collect()
}

fn fit(text: &str, width: usize) -> String {
    let text = clean(text);
    let count = text.chars().count();
    if count > width {
        text.chars().take(width.saturating_sub(1)).collect::<String>() + "…"
    } else {
        text + &" ".repeat(width - count)
    }
}

fn row(lead: &str, lead_color: &str, rest: &str, rest_color: impl Fn(&str) -> String, width: usize) -> Row {
    let lead_size = lead.chars().count();
    Row(paint(lead_color, lead) + &rest_color(&fit(rest, width.saturating_sub(lead_size))), false)
}

fn boxed(theme: &Theme, title: &str, rows: &[Row], width: usize, height: usize, focused: bool) -> Vec<String> {
    let edge = |text: &str| paint(if focused { theme.accent } else { theme.faint }, text);
    let name: String = clean(title).chars().take(width.saturating_sub(6)).collect();
    let name_size = name.chars().count();
    let styled = if focused { bold(&paint(theme.accent, &name)) } else { paint(theme.muted, &name) };
    let mut out = vec![edge("╭ ") + &italic(&styled) + &edge(&format!(" {}╮", "─".repeat(width.saturating_sub(name_size + 4))))];
    for index in 0..height {
        let body = match rows.get(index) {
            Some(Row(text, true)) => fill(theme.band, text),
            Some(Row(text, false)) => text.clone(),
            None => " ".repeat(width - 4),
        };
        out.push(format!("{} {body} {}", edge("│"), edge("│")));
    }
    out.push(edge(&format!("╰{}╯", "─".repeat(width - 2))));
    out
}

fn modal(theme: &Theme, label: &str, value: &str, confirm: bool, yes: bool, options: &[String], choice: usize, width: usize, height: usize) -> Vec<Row> {
    let wide = width - 4;
    let longest = options.iter().map(|o| o.chars().count() + 8).max().unwrap_or(0);
    let inner = (wide - 4).min(36.max(label.chars().count() + 6).max(longest));
    let max = height.saturating_sub(8).max(3);
    let start = choice.saturating_sub(max - 1);
    let indent = " ".repeat((wide - inner) / 2);
    let line = |styled: String, size: usize| Row(format!("{indent}{}{}", styled, " ".repeat(wide - (wide - inner) / 2 - size)), false);
    let edge = |text: &str| paint(theme.muted, text);
    let middle = |content: String, size: usize| line(format!("{}{content}{}{}", edge("│"), " ".repeat(inner - 2 - size), edge("│")), inner);
    let name = if confirm { "confirm" } else if options.is_empty() { "input" } else { "choose" };
    let body = if !options.is_empty() {
        (String::new(), 0)
    } else if confirm {
        let pad = inner.saturating_sub(26).max(1);
        let cancel = if yes { paint(theme.muted, "  cancel  ") } else { fill(theme.accent, &paint(theme.ink, "  cancel  ")) };
        let accept = if yes { fill(theme.accent, &paint(theme.ink, " confirm ")) } else { paint(theme.muted, " confirm ") };
        (format!("{}{cancel}   {accept}", " ".repeat(pad)), pad + 10 + 3 + 9)
    } else {
        let tail: String = value.chars().rev().take(inner - 9).collect::<Vec<_>>().into_iter().rev().collect();
        let size = 4 + tail.chars().count() + 1;
        (paint(theme.muted, "  › ") + &paint(theme.bright, &tail) + &paint(theme.muted, "█"), size)
    };
    let question: String = format!("  {label}").chars().take(inner - 2).collect();
    let mut rows: Vec<Row> = (0..(height.saturating_sub(7 + options.len().min(max))) / 2).map(|_| Row(" ".repeat(wide), false)).collect();
    rows.push(line(edge("╭ ") + &italic(&edge(name)) + &edge(&format!(" {}╮", "─".repeat(inner - name.len() - 4))), inner));
    rows.push(middle(String::new(), 0));
    rows.push(middle(paint(theme.bright, &question), question.chars().count()));
    rows.push(middle(String::new(), 0));
    if options.is_empty() {
        rows.push(middle(body.0, body.1));
    }
    for (index, option) in options.iter().enumerate().skip(start).take(max) {
        let text: String = format!("  {} {option}", if index == choice { "❯" } else { " " }).chars().take(inner - 2).collect();
        let size = text.chars().count();
        rows.push(middle(if index == choice { bold(&paint(theme.accent, &text)) } else { paint(theme.muted, &text) }, size));
    }
    rows.push(middle(String::new(), 0));
    rows.push(line(edge(&format!("╰{}╯", "─".repeat(inner - 2))), inner));
    rows
}

fn laid_out(theme: &Theme, rows: &[&str]) -> Vec<String> {
    let tall = THEMES.iter().map(|t| t.art.len()).max().unwrap_or(0);
    let wide = THEMES.iter().flat_map(|t| t.art.iter().map(|l| l.chars().count())).max().unwrap_or(0);
    let top = (tall - theme.art.len()) / 2;
    (0..tall).map(|i| format!("{:<wide$}", if i >= top { rows.get(i - top).copied().unwrap_or("") } else { "" })).collect()
}

fn emblem(theme: &Theme, icon: bool) -> Vec<String> {
    if icon { laid_out(theme, theme.art) } else { vec![String::new(); 3] }
}

fn header(app: &App, theme: &Theme, width: usize) -> Vec<String> {
    let art = emblem(theme, app.options.icon);
    let room = width.saturating_sub(art[0].chars().count() + MARGIN * 2 + 2);
    let ready = app.clients.iter().filter(|c| c.selected && c.ready).count();
    let chosen = app.clients.iter().filter(|c| c.selected).count();
    let status = format!("{ready}/{chosen} ready · {} connected", app.clients.len());
    let title = bold(&(paint(theme.bright, theme.title.0) + &paint(theme.accent, theme.title.1)));
    let size = theme.title.0.chars().count() + theme.title.1.chars().count();
    let gap = room.saturating_sub(size + status.chars().count() + 2);
    let dot = if ready > 0 { paint(theme.accent, "● ") } else { paint(theme.faint, "○ ") };
    let first = if gap < 1 { title } else { format!("{title}{}{dot}{}", " ".repeat(gap), paint(theme.muted, &status)) };
    let tabs: Vec<String> = TABS.iter().enumerate().map(|(i, tab)| if i == app.tab { bold(&underline(&paint(theme.accent, tab))) } else { paint(theme.muted, tab) }).collect();
    let text = [first, paint(theme.muted, &format!("{} scripts · {} profiles", app.scripts.len(), app.profiles.len())), tabs.join("   ")];
    let start = (art.len() - 3) / 2;
    let marks = laid_out(theme, theme.marks);
    art.iter().enumerate().map(|(i, line)| {
        let tinted: String = line.chars().zip(marks[i].chars().chain(std::iter::repeat(' '))).map(|(c, m)| paint(match m { 'v' => theme.tint, 'w' => theme.third, _ => theme.accent }, &c.to_string())).collect();
        format!("  {tinted}{}{}", " ".repeat(MARGIN * 2), i.checked_sub(start).and_then(|n| text.get(n)).cloned().unwrap_or_default())
    }).collect()
}

fn listing(app: &App, theme: &Theme, items: &[String], inner: usize, height: usize) -> Vec<Row> {
    let cursor = app.cursor[app.tab];
    let top = (cursor + 1).saturating_sub(height);
    items.iter().enumerate().skip(top).take(height).map(|(i, item)| {
        let text = match app.tab {
            2 => app.clients.get(i).map_or(item.clone(), |c| {
                let usage = if !app.options.usage { String::new() } else { format!("{:>3.0}% {:>7}", c.cpu, crate::process::memory(c.ram_kb)) };
                let room = inner.saturating_sub(4 + usage.chars().count() + 1);
                format!("{} {:<room$.room$} {usage}", if c.selected { "●" } else { "○" }, item)
            }),
            4 => format!("{} {item}", if app.autoexec.get(i).is_some_and(|s| s.scope.is_none()) { "●" } else { "○" }),
            6 => format!("{} {item}", if THEMES[app.theme].name == item { "●" } else { "○" }),
            _ => item.clone(),
        };
        let active = i == cursor;
        let mut made = row(if active { "❯ " } else { "  " }, theme.accent, &text, |t| if active { bold(&paint(theme.bright, t)) } else { paint(theme.text, t) }, inner);
        made.1 = active;
        made
    }).collect()
}

fn code(app: &App, theme: &Theme, path: &std::path::Path, skip: usize, height: usize, inner: usize) -> Vec<Row> {
    let mut block = 0u8;
    let text = fs::read_to_string(path).unwrap_or_default();
    let room = inner.saturating_sub(6);
    text.lines().enumerate().filter_map(|(index, line)| {
        let colors = crate::syntax::scan(line, &mut block);
        if index < skip || index >= skip + height {
            return None;
        }
        let mut styled = paint(theme.faint, &format!("{:>4}  ", index + 1));
        let mut used = 0;
        for (c, color) in line.chars().zip(colors) {
            let part = if c == '\t' { "    ".to_string() } else if c.is_control() { String::new() } else { c.to_string() };
            let size = part.chars().count();
            if used + size > room {
                break;
            }
            used += size;
            styled.push_str(&paint(color.filter(|_| app.options.highlight).unwrap_or(theme.text), &part));
        }
        Some(Row(styled + &" ".repeat(room - used), false))
    }).collect()
}

fn details(app: &App, theme: &Theme, picked: &str, inner: usize, height: usize) -> Vec<Row> {
    let labelled = |line: String| row(&line.chars().take(11).collect::<String>(), theme.muted, &line.chars().skip(11).collect::<String>(), |t| match t.trim() {
        "true" => paint(theme.accent, t),
        "false" => paint(theme.muted, t),
        _ => paint(theme.text, t),
    }, inner);
    match app.tab {
        1 => {
            let lines = app.log_lines(picked);
            let end = lines.len().saturating_sub(app.scroll).max(height.min(lines.len()));
            lines[end.saturating_sub(height)..end].iter().map(|line| {
                let stamp = crate::logs::stamp(line.time);
                let lead = if picked == "all" { format!("{} {} ", &stamp[6..], line.source) } else { format!("{} ", &stamp[6..]) };
                let level = line.level.to_lowercase();
                row(&lead, theme.faint, &line.text, |t| if level.contains("error") { bold(&paint(theme.bright, t)) } else if level.contains("warn") { paint(theme.accent, t) } else { paint(theme.text, t) }, inner)
            }).collect()
        }
        0 => code(app, theme, &app.folder.join(picked), app.scroll, height, inner),
        2 => match app.clients.get(app.cursor[2]) {
            Some(c) => [format!("profile    {}", c.profile), format!("state      {}", if c.ready { "ready" } else { "waiting for game" }), format!("game       {}", c.place.as_ref().map_or("not reported yet".to_string(), |p| if p.name.is_empty() { format!("place {}", p.id) } else { format!("{} ({})", p.name, p.id) })), format!("account    {}", if c.user.is_empty() { "not reported yet".to_string() } else if c.display.is_empty() || c.display == c.user { format!("@{}", c.user) } else { format!("{} (@{})", c.display, c.user) }), format!("cpu        {:.1}%", c.cpu), format!("memory     {}", crate::process::memory(c.ram_kb)), format!("selected   {}", if c.selected { "yes" } else { "no" }), format!("socket     {}", c.socket.display())].into_iter().map(labelled).collect(),
            None => vec![row("", theme.muted, "nothing running right now", |t| paint(theme.muted, t), inner)],
        },
        3 => app.infos.get(picked).cloned().unwrap_or_default().into_iter().chain([format!("join       {}", app.target_text())]).map(labelled).collect(),
        5 => match app.history.iter().find(|g| crate::history::label(g) == picked) {
            Some(game) => {
                let mut rows: Vec<Row> = [format!("place      {}", game.place), format!("last       {}", crate::history::ago(game.last)), format!("playtime   {}", crate::history::span(game.total)), format!("sessions   {}", game.sessions)].into_iter().map(labelled).collect();
                let mut who = game.by_profile.clone();
                who.sort_by(|a, b| b.1.cmp(&a.1));
                rows.push(row("", theme.muted, "", |t| paint(theme.muted, t), inner));
                rows.push(row("", theme.muted, "played with", |t| paint(theme.muted, t), inner));
                let widest = who.iter().map(|(name, _)| name.chars().count()).max().unwrap_or(0).min(inner.saturating_sub(12));
                rows.extend(who.iter().map(|(name, secs)| {
                    let shown: String = name.chars().take(widest).collect();
                    row(&format!("{shown:<widest$}  "), theme.text, &crate::history::span(*secs), |t| paint(theme.accent, t), inner)
                }));
                rows
            }
            None => Vec::new(),
        },
        4 => match app.autoexec.get(app.cursor[4]) {
            Some(script) => [format!("runs on    {}", crate::autoexec::describe(script)), format!("file       {}", crate::autoexec::path_of(script).display()), String::new()].into_iter().map(labelled).chain(code(app, theme, &crate::autoexec::path_of(script), app.scroll, height.saturating_sub(3), inner)).collect(),
            None => Vec::new(),
        },
        7 => app.options.rows().iter().find(|r| r.0 == picked).map(|(name, value, help)| {
            let mut rows = vec![row(&format!("{name}  "), theme.muted, value, |t| bold(&paint(theme.accent, t)), inner), row("", theme.muted, "", |t| paint(theme.muted, t), inner)];
            let mut line = String::new();
            for word in help.split(' ').chain([""]) {
                if word.is_empty() || line.len() + word.len() + 1 > inner {
                    rows.push(row("", theme.text, &line, |t| paint(theme.text, t), inner));
                    line.clear();
                }
                line.push_str(word);
                line.push(' ');
            }
            rows
        }).unwrap_or_default(),
        _ => THEMES.iter().find(|t| t.name == picked).map(|t| {
            let mut rows: Vec<Row> = t.art.iter().enumerate().map(|(index, line)| {
                let marks: Vec<char> = t.marks.get(index).map(|m| m.chars().collect()).unwrap_or_default();
                let styled: String = line.chars().enumerate().map(|(at, c)| paint(match marks.get(at) { Some('v') => t.tint, Some('w') => t.third, _ => t.accent }, &c.to_string())).collect();
                Row(format!("{styled}{}", " ".repeat(inner.saturating_sub(line.chars().count()))), false)
            }).collect();
            rows.push(row("", theme.muted, "", |s| paint(theme.muted, s), inner));
            for (label, color) in [("bright", t.bright), ("text", t.text), ("muted", t.muted), ("faint", t.faint), ("accent", t.accent), ("tint", t.tint), ("third", t.third), ("band", t.band), ("ink", t.ink)] {
                let parts: Vec<u32> = color.split(';').filter_map(|n| n.parse().ok()).collect();
                let hex = format!("#{:02x}{:02x}{:02x}", parts[0], parts[1], parts[2]);
                let used = 6 + 2 + 8 + hex.len() + 2 + color.len() + 4;
                rows.push(Row(format!("{}  {}{}  {}{}", paint(color, "██████"), paint(theme.text, &format!("{label:<8}")), paint(theme.accent, &hex), paint(theme.muted, &format!("rgb {color}")), " ".repeat(inner.saturating_sub(used))), false));
            }
            rows
        }).unwrap_or_default(),
    }
}

fn plain(styled: &str) -> String {
    let mut out = String::new();
    let mut escape = false;
    for c in styled.chars() {
        if escape {
            escape = !c.is_ascii_alphabetic();
        } else if c == '\x1b' {
            escape = true;
        } else {
            out.push(c);
        }
    }
    out
}

fn code_for(key: &str) -> Option<String> {
    let code = match key {
        "↵" => "\r",
        "space" => " ",
        "esc" => "\x1b",
        "shift+e" => "E",
        "^s" => "\x13",
        "^x" => "\x18",
        "^a" => "\x01",
        "^k" => "\x0b",
        "^u" => "\x15",
        "^z" => "\x1a",
        "^l" => "\x0c",
        "^w" => "\x17",
        "^r" => "\x12",
        "^t" => "\x14",
        single if single.chars().count() == 1 => single,
        _ => return None,
    };
    Some(code.to_string())
}

pub fn draw(app: &mut App) {
    let theme = &THEMES[app.theme];
    let (columns, lines) = crate::term::size();
    let width = columns - MARGIN * 2;
    let height = lines - emblem(theme, app.options.icon).len() - 8;
    let items = app.visible(app.tab);
    let cursor = app.cursor[app.tab];
    let title = if app.filter.is_empty() { TABS[app.tab].to_string() } else { format!("{} · /{}", TABS[app.tab], app.filter) };
    let mut screen = vec![String::new()];
    screen.extend(header(app, theme, width));
    screen.push(String::new());
    let prompt = app.prompt_view().map(|(a, b, c, d, e, f)| (a.to_string(), b, c, d, e.to_vec(), f));
    if let Some((label, value, confirm, yes, options, choice)) = prompt {
        screen.extend(boxed(theme, &title, &modal(theme, &label, &value, confirm, yes, &options, choice, width, height), width, height, true));
    } else if app.help {
        let rows: Vec<Row> = HELP.iter().map(|l| row("", theme.text, l, |t| paint(theme.text, t), width - 4)).collect();
        screen.extend(boxed(theme, "help", &rows, width, height, true));
    } else {
        let narrow = width < 70 || (app.editor.is_some() && app.full);
        let side = if narrow { width } else { 24.max(36.min(width * 28 / 100)) };
        let main = if narrow { width } else { width - side - GUTTER };
        let picked = items.get(cursor).cloned().unwrap_or_default();
        let list_rows = if items.is_empty() { vec![row("", theme.muted, "empty", |t| paint(theme.muted, t), side - 4)] } else { listing(app, theme, &items, side - 4, height) };
        let left = boxed(theme, &title, &list_rows, side, height, app.editor.is_none() && !app.focus);
        let total = match app.tab {
            0 => fs::read_to_string(app.folder.join(&picked)).map_or(0, |t| t.lines().count()),
            1 => app.log_lines(&picked).len(),
            4 => app.autoexec.get(cursor).and_then(|s| fs::read_to_string(crate::autoexec::path_of(s)).ok()).map_or(0, |t| t.lines().count() + 3),
            _ => 0,
        };
        app.scroll = app.scroll.min(total.saturating_sub(height));
        let right = if let Some(editor) = app.editor.as_mut() {
            let cursor_style = format!("\x1b[48;2;{}m\x1b[38;2;{}m", theme.accent, theme.ink);
            let rows: Vec<Row> = editor.render(main - 4, height, theme.faint, theme.text, &cursor_style, app.options.highlight).into_iter().map(|l| Row(l, false)).collect();
            boxed(theme, &format!("{}{}", editor.title, if editor.dirty { " ●" } else { "" }), &rows, main, height, true)
        } else {
            let rows = if picked.is_empty() { vec![row("", theme.muted, "", |t| paint(theme.muted, t), main - 4)] } else { details(app, theme, &picked, main - 4, height) };
            let heading = match app.tab {
                1 if app.scroll == 0 => format!("{picked} · live"),
                1 => format!("{picked} · scrolled back {}", app.scroll),
                _ => picked.clone(),
            };
            boxed(theme, if picked.is_empty() { "preview" } else { &heading }, &rows, main, height, app.focus)
        };
        if narrow {
            screen.extend(if app.editor.is_some() || app.focus { right } else { left });
        } else {
            screen.extend(left.iter().zip(right).map(|(a, b)| format!("{a}{}{b}", " ".repeat(GUTTER))));
        }
    }
    screen.push(String::new());
    screen.push(paint(theme.muted, &fit(&app.message, width)));
    let runnable = app.editor.as_ref().is_some_and(|e| e.script.is_some());
    let hints: Vec<(&str, &str)> = if app.editor.is_some() { EDITING.iter().filter(|h| h.0 != "^r" || runnable).copied().collect() } else { HINTS[app.tab].to_vec() };
    let mut footer = [Vec::new(), Vec::new()];
    let mut clickable = [Vec::new(), Vec::new()];
    let (mut row_at, mut used) = (0, 0);
    for (key, action) in [("?", "help"), ("q", "quit"), ("←→", "tabs")].iter().chain(hints.iter()) {
        let size = key.chars().count() + action.chars().count() + 4;
        if used + size > width + 3 {
            (row_at, used) = (row_at + 1, 0);
        }
        if row_at < 2 {
            footer[row_at].push(format!("{} {}", bold(&paint(theme.accent, key)), paint(theme.muted, action)));
            if let Some(code) = code_for(key) {
                clickable[row_at].push((used, used + size - 3, code));
            }
            used += size;
        }
    }
    let base = screen.len();
    screen.extend(footer.iter().map(|keys| keys.join("   ")));
    let mut hits = Vec::new();
    for (offset, keys) in clickable.into_iter().enumerate() {
        hits.extend(keys.into_iter().map(|(from, to, code)| (base + offset, MARGIN + from, MARGIN + to, code)));
    }
    let art = emblem(theme, app.options.icon);
    let tab_line = 1 + (art.len() - 3) / 2 + 2;
    let mut column = MARGIN + 2 + art[0].chars().count() + MARGIN * 2;
    for (index, tab) in TABS.iter().enumerate() {
        hits.push((tab_line, column, column + tab.len(), format!("tab:{index}")));
        column += tab.len() + 3;
    }
    app.hits = hits;
    app.screen = screen.iter().map(|line| format!("{}{}", " ".repeat(MARGIN), plain(line))).collect();
    let margin = " ".repeat(MARGIN);
    let body: Vec<String> = screen.iter().map(|line| format!("{margin}{line}\x1b[K")).collect();
    print!("\x1b[H{}\x1b[J", body.join("\r\n"));
    let _ = std::io::stdout().flush();
}
