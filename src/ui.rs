use crate::app::{App, TABS};
use crate::theme::{bold, fill, italic, paint, underline, Theme, THEMES};
use std::{fs, io::Write};

const MARGIN: usize = 3;
const GUTTER: usize = 2;

const HELP: [&str; 18] = [
    "1-7 or ←→    hop between tabs",
    "↑↓ or j k    move around",
    "/            search the list (blank resets it)",
    "R            reload scripts and profiles",
    "q            get out",
    "",
    "scripts   enter edits right here, x fires it off, shift+e uses your own editor",
    "          n new, r rename, c copy, d bin it, f switch folder",
    "clients   space ticks one, a ticks all, t makes its game your join target, f lists online friends",
    "profiles  enter picks how it starts, t sets a place id target, u unsets it, n r d o g",
    "autoexec  enter edits, n new, s picks where it runs (everywhere or chosen profiles)",
    "output    ↑↓ scroll, c wipes it, s saves it to a file",
    "editor    like nano: ctrl+o saves, ctrl+x leaves, ctrl+k cuts a line, ctrl+u pastes, ctrl+w searches",
    "          ctrl+r saves and runs, ctrl+t goes full screen, ctrl+a and ctrl+e jump to the line ends",
    "history   enter starts that game with any profile, playtime is counted while you play",
    "esc       closes help, clears a search, backs you out of things",
    "",
    "nothing runs until a client says it's ready",
];

const HINTS: [&[(&str, &str)]; 7] = [
    &[("↵", "edit"), ("x", "run"), ("n", "new"), ("r", "rename"), ("c", "copy"), ("d", "delete"), ("f", "folder"), ("shift+e", "external")],
    &[("↑↓", "scroll"), ("c", "clear"), ("s", "save")],
    &[("space", "select"), ("a", "all"), ("t", "join target"), ("f", "friends")],
    &[("↵", "launch"), ("n", "new"), ("r", "rename"), ("d", "delete"), ("t", "target"), ("u", "unset"), ("o", "overrides"), ("g", "global")],
    &[("↵", "edit"), ("n", "new"), ("s", "where it runs"), ("d", "delete")],
    &[("↵", "start it")],
    &[("↵", "apply")],
];

const EDITING: &[(&str, &str)] = &[("^o", "save"), ("^x", "exit"), ("^k", "cut"), ("^u", "paste"), ("^w", "search"), ("^r", "save + run"), ("^t", "full screen")];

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

fn emblem(theme: &Theme) -> Vec<String> {
    laid_out(theme, theme.art)
}

fn header(app: &App, theme: &Theme, width: usize) -> Vec<String> {
    let art = emblem(theme);
    let room = width.saturating_sub(art[0].chars().count() + MARGIN * 2);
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
        format!("{tinted}{}{}", " ".repeat(MARGIN * 2), i.checked_sub(start).and_then(|n| text.get(n)).cloned().unwrap_or_default())
    }).collect()
}

fn listing(app: &App, theme: &Theme, items: &[String], inner: usize, height: usize) -> Vec<Row> {
    let cursor = app.cursor[app.tab];
    let top = (cursor + 1).saturating_sub(height);
    items.iter().enumerate().skip(top).take(height).map(|(i, item)| {
        let text = match app.tab {
            2 => format!("{} {}", if app.clients.get(i).is_some_and(|c| c.selected) { "●" } else { "○" }, item),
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

fn details(app: &App, theme: &Theme, picked: &str, inner: usize, height: usize) -> Vec<Row> {
    let labelled = |line: String| row(&line.chars().take(11).collect::<String>(), theme.muted, &line.chars().skip(11).collect::<String>(), |t| match t.trim() {
        "true" => paint(theme.accent, t),
        "false" => paint(theme.muted, t),
        _ => paint(theme.text, t),
    }, inner);
    match app.tab {
        0 => fs::read_to_string(app.folder.join(picked)).unwrap_or_default().lines().take(height).enumerate().map(|(i, line)| row(&format!("{:>4}  ", i + 1), theme.faint, line, |t| paint(theme.text, t), inner)).collect(),
        2 => match app.clients.get(app.cursor[2]) {
            Some(c) => [format!("profile    {}", c.profile), format!("state      {}", if c.ready { "ready" } else { "waiting for game" }), format!("game       {}", c.place.as_ref().map_or("not reported yet".to_string(), |p| if p.name.is_empty() { format!("place {}", p.id) } else { format!("{} ({})", p.name, p.id) })), format!("account    {}", if c.user.is_empty() { "not reported yet".to_string() } else if c.display.is_empty() || c.display == c.user { format!("@{}", c.user) } else { format!("{} (@{})", c.display, c.user) }), format!("selected   {}", if c.selected { "yes" } else { "no" }), format!("socket     {}", c.socket.display())].into_iter().map(labelled).collect(),
            None => vec![row("", theme.muted, "nothing running right now", |t| paint(theme.muted, t), inner)],
        },
        3 => app.infos.get(picked).cloned().unwrap_or_default().into_iter().chain([format!("join       {}", app.target_text())]).map(labelled).collect(),
        5 => match app.history.iter().find(|g| crate::history::label(g) == picked) {
            Some(game) => {
                let mut lines = vec![format!("place      {}", game.place), format!("last       {}", crate::history::ago(game.last)), format!("playtime   {}", crate::history::span(game.total)), format!("sessions   {}", game.sessions), String::new()];
                let mut who = game.by_profile.clone();
                who.sort_by(|a, b| b.1.cmp(&a.1));
                lines.extend(who.iter().map(|(name, secs)| format!("{:<11}{}", name.chars().take(10).collect::<String>(), crate::history::span(*secs))));
                lines.into_iter().map(labelled).collect()
            }
            None => Vec::new(),
        },
        4 => match app.autoexec.get(app.cursor[4]) {
            Some(script) => [format!("runs on    {}", crate::autoexec::describe(script)), format!("file       {}", crate::autoexec::path_of(script).display()), String::new()].into_iter().map(labelled).chain(fs::read_to_string(crate::autoexec::path_of(script)).unwrap_or_default().lines().take(height.saturating_sub(3)).enumerate().map(|(i, line)| row(&format!("{:>4}  ", i + 1), theme.faint, line, |t| paint(theme.text, t), inner))).collect(),
            None => Vec::new(),
        },
        _ => THEMES.iter().find(|t| t.name == picked).map(|t| t.art.iter().map(|l| row("", t.accent, l, |s| paint(t.accent, s), inner)).collect()).unwrap_or_default(),
    }
}

pub fn draw(app: &mut App) {
    let theme = &THEMES[app.theme];
    let (columns, lines) = crate::term::size();
    let width = columns - MARGIN * 2;
    let height = lines - emblem(theme).len() - 7;
    let items = app.visible(app.tab);
    let cursor = app.cursor[app.tab];
    let title = if app.filter.is_empty() { TABS[app.tab].to_string() } else { format!("{} · /{}", TABS[app.tab], app.filter) };
    let mut screen = vec![String::new()];
    screen.extend(header(app, theme, width));
    screen.push(String::new());
    let prompt = app.prompt_view().map(|(a, b, c, d, e, f)| (a.to_string(), b.to_string(), c, d, e.to_vec(), f));
    if let Some((label, value, confirm, yes, options, choice)) = prompt {
        screen.extend(boxed(theme, &title, &modal(theme, &label, &value, confirm, yes, &options, choice, width, height), width, height, true));
    } else if app.help {
        let rows: Vec<Row> = HELP.iter().map(|l| row("", theme.text, l, |t| paint(theme.text, t), width - 4)).collect();
        screen.extend(boxed(theme, "help", &rows, width, height, true));
    } else if app.tab == 1 {
        let end = items.len().saturating_sub(cursor);
        let start = end.saturating_sub(height);
        let rows: Vec<Row> = items[start..end].iter().map(|line| {
            let split = line.char_indices().nth(10).map_or(line.len(), |(i, _)| i);
            let loud = line.contains("  error");
            row(&line[..split], theme.faint, &line[split..], |t| if loud { bold(&paint(theme.bright, t)) } else { paint(theme.text, t) }, width - 4)
        }).collect();
        let rows = if rows.is_empty() { vec![row("", theme.muted, "quiet so far", |t| paint(theme.muted, t), width - 4)] } else { rows };
        screen.extend(boxed(theme, &title, &rows, width, height, true));
    } else {
        let narrow = width < 70 || (app.editor.is_some() && app.full);
        let side = if narrow { width } else { 24.max(36.min(width * 28 / 100)) };
        let main = if narrow { width } else { width - side - GUTTER };
        let picked = items.get(cursor).cloned().unwrap_or_default();
        let list_rows = if items.is_empty() { vec![row("", theme.muted, "nothing here", |t| paint(theme.muted, t), side - 4)] } else { listing(app, theme, &items, side - 4, height) };
        let left = boxed(theme, &title, &list_rows, side, height, app.editor.is_none());
        let right = if let Some(editor) = app.editor.as_mut() {
            let cursor_style = format!("\x1b[48;2;{}m\x1b[38;2;{}m", theme.accent, theme.ink);
            let rows: Vec<Row> = editor.render(main - 4, height, theme.faint, theme.bright, &cursor_style).into_iter().map(|l| Row(l, false)).collect();
            boxed(theme, &format!("{}{}", editor.title, if editor.dirty { " ●" } else { "" }), &rows, main, height, true)
        } else {
            let rows = if picked.is_empty() { vec![row("", theme.muted, "nothing to show yet", |t| paint(theme.muted, t), main - 4)] } else { details(app, theme, &picked, main - 4, height) };
            boxed(theme, if picked.is_empty() { "preview" } else { &picked }, &rows, main, height, false)
        };
        if narrow {
            screen.extend(if app.editor.is_some() { right } else { left });
        } else {
            screen.extend(left.iter().zip(right).map(|(a, b)| format!("{a}{}{b}", " ".repeat(GUTTER))));
        }
    }
    screen.push(String::new());
    screen.push(paint(theme.muted, &fit(&app.message, width)));
    let mut used = 0;
    let base: [(&str, &str); 3] = [("?", "help"), ("q", "quit"), ("←→", "tabs")];
    let hints = if app.editor.is_some() { EDITING.to_vec() } else { HINTS[app.tab].to_vec() };
    let keys: Vec<String> = base.iter().chain(hints.iter()).chain([("/", "filter")].iter()).filter_map(|(key, action)| {
        used += key.chars().count() + action.chars().count() + 4;
        (used <= width).then(|| format!("{} {}", bold(&paint(theme.accent, key)), paint(theme.muted, action)))
    }).collect();
    screen.push(keys.join("    "));
    let margin = " ".repeat(MARGIN);
    let body: Vec<String> = screen.iter().map(|line| format!("{margin}{line}\x1b[K")).collect();
    print!("\x1b[H{}\x1b[J", body.join("\r\n"));
    let _ = std::io::stdout().flush();
}
