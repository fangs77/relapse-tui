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
    pub tint: &'static str,
    pub third: &'static str,
    pub marks: &'static [&'static str],
}

pub const THEMES: [Theme; 8] = [
    Theme {
        name: "relapse",
        title: ("relapse", ""),
        art: &["▀████████▄  ", "█▄       ██ ", "███ ▀████▀  ", "██    ▀██▄  ", " ▀      ▀██▄"],
        bright: "255;255;255",
        text: "214;214;214",
        muted: "140;140;140",
        faint: "74;74;74",
        accent: "255;255;255",
        band: "28;28;28",
        ink: "0;0;0",
        tint: "255;255;255",
        third: "255;255;255",
        marks: &[],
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
        tint: "143;163;201",
        third: "143;163;201",
        marks: &[],
    },
    Theme {
        name: "systemfive",
        title: ("system", "five"),
        art: &["▄██▀██▄     ", "██    ▀     ", " ▀▀███▄     ", "▄▄    ██    ", " ▀████▀█ █  ", "        █▀  "],
        bright: "226;236;246",
        text: "198;212;232",
        muted: "125;146;178",
        faint: "58;72;98",
        accent: "1;98;218",
        band: "12;28;56",
        ink: "5;34;77",
        tint: "40;90;170",
        third: "40;90;170",
        marks: &["sssssss    ", "ss    s    ", " ssssss    ", "ss    ss   ", " ssssssv v ", "        vv  "],
    },
    Theme {
        name: "linusware",
        title: ("linus", "ware"),
        art: &["   ▄█▄███   ", " ▄▄████████▄", " █▄▄█   ███▄", "█████▄▄▄█▄▄█", "███████████ ", "    ▀▀▀████ "],
        bright: "232;246;236",
        text: "198;220;206",
        muted: "122;160;136",
        faint: "52;84;64",
        accent: "47;201;83",
        band: "14;38;24",
        ink: "6;28;16",
        tint: "132;214;89",
        third: "11;140;80",
        marks: &["   wvwvvv   ", " wvvvwwwvvvw", " aaaa   wvvw", "aaaaaaaaaaaa", "aaaaaaaaaaa ", "    aaaaaaa "],
    },
    Theme {
        name: "sober",
        title: ("sober", ""),
        art: &["  ███▄▄▄▄   ", " ▄██████████", " ▄█▀▀▀▀████▀", "▄███▄▄▄▄▄█▀ ", "██████████▀ ", "   ▀▀▀▀███  "],
        bright: "228;246;232",
        text: "196;218;204",
        muted: "120;158;134",
        faint: "50;82;62",
        accent: "67;179;101",
        band: "16;38;26",
        ink: "8;30;18",
        tint: "131;215;91",
        third: "131;215;91",
        marks: &["  vvvvvvv   ", " avvvvvvvvvv", " aaaavvaavvv", "aaaaaaaaaaa ", "aaaaaaaaaaa ", "   aaaaaaa  "],
    },
    Theme {
        name: "voltdtc",
        title: ("volt", "dtc"),
        art: &["        █", "   ▄▄ ▄█▀", "  █████▀ ", " ▄█████  ", " █▀ ▀▀   ", "█        "],
        bright: "246;247;236",
        text: "214;216;204",
        muted: "140;142;128",
        faint: "74;76;64",
        accent: "227;245;60",
        band: "30;32;18",
        ink: "18;20;6",
        tint: "227;245;60",
        third: "227;245;60",
        marks: &[],
    },
    Theme {
        name: "nightcap",
        title: ("night", "cap"),
        art: &["  ███▄▄▄▄   ", " ▄██████████", " ████ ▀▀███▀", "▄███▄▄ ████ ", "██████████▀ ", "   ▀▀▀▀███  "],
        bright: "236;230;255",
        text: "206;193;244",
        muted: "140;125;200",
        faint: "72;60;122",
        accent: "153;135;227",
        band: "24;16;56",
        ink: "13;2;46",
        tint: "122;93;226",
        third: "92;66;200",
        marks: &["  wwwwwww   ", " vwwwwwwwwww", " vvww wwwwww", "vvvvvw aaaa ", "vvvvaaaaaaa ", "   aaaaaaa  "],
    },
    Theme {
        name: "isaeva",
        title: ("isaeva", ""),
        art: &["██▄▄   ▄▄   ", " ▀███▄██▀   ", " ▄██████    ", " ▀▀▀███▀    ", "    ███     ", "    █▀▀     "],
        bright: "250;250;250",
        text: "200;200;206",
        muted: "128;128;138",
        faint: "62;62;70",
        accent: "255;255;255",
        band: "30;30;36",
        ink: "12;12;14",
        tint: "255;255;255",
        third: "255;255;255",
        marks: &[],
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
