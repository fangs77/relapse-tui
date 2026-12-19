pub struct Theme {
    pub name: &'static str,
    pub title: (&'static str, &'static str),
    pub art: &'static [&'static str],
    pub bright: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub faint: &'static str,
    pub accent: &'static str,
    pub band: &'static str,
    pub ink: &'static str,
}

pub const THEMES: [Theme; 2] = [
    Theme {
        name: "relapse",
        title: ("relapse", " cli"),
        art: &["▀████████▄  ", "█▄       ██ ", "███ ▀████▀  ", "██    ▀██▄  ", " ▀      ▀██▄"],
        bright: "255;255;255",
        text: "214;214;214",
        muted: "140;140;140",
        faint: "74;74;74",
        accent: "255;255;255",
        band: "28;28;28",
        ink: "0;0;0",
    },
    Theme {
        name: "neuro.net",
        title: ("neuro", ".net"),
        art: &[" ▄▄▀█▀████▄  ▄", " █▄ ▄ ▄▀▀█▀▀█▄", "▀███████████  ", "  ▀▀████▄▄█▀  "],
        bright: "242;243;245",
        text: "213;215;220",
        muted: "139;144;155",
        faint: "71;76;87",
        accent: "143;163;201",
        band: "23;26;33",
        ink: "9;11;15",
    },
];

pub fn paint(color: &str, text: &str) -> String {
    format!("\x1b[38;2;{color}m{text}\x1b[39m")
}

pub fn fill(color: &str, text: &str) -> String {
    format!("\x1b[48;2;{color}m{text}\x1b[49m")
}

pub fn bold(text: &str) -> String {
    format!("\x1b[1m{text}\x1b[22m")
}

pub fn italic(text: &str) -> String {
    format!("\x1b[3m{text}\x1b[23m")
}

pub fn underline(text: &str) -> String {
    format!("\x1b[4m{text}\x1b[24m")
}
