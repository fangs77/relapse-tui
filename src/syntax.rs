const KEYWORD: &str = "198;120;221";
const STRING: &str = "152;195;121";
const NUMBER: &str = "209;154;102";
const COMMENT: &str = "110;118;129";
const BUILTIN: &str = "97;175;239";
const CALL: &str = "229;192;123";

const KEYWORDS: [&str; 25] = ["and", "break", "continue", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while", "type", "export", "self"];
const BUILTINS: [&str; 24] = ["game", "workspace", "script", "print", "warn", "error", "pairs", "ipairs", "next", "pcall", "require", "tostring", "tonumber", "task", "string", "table", "math", "getgenv", "Instance", "Vector3", "CFrame", "Color3", "Enum", "RelapseChannel"];

pub fn scan(line: &str, block: &mut u8) -> Vec<Option<&'static str>> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = vec![None; chars.len()];
    let at = |i: usize, c: char| chars.get(i) == Some(&c);
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        let c = chars[i];
        let color = if *block != 0 {
            let color = if *block == 1 { COMMENT } else { STRING };
            if c == ']' && at(i + 1, ']') {
                *block = 0;
                i += 2;
            } else {
                i += 1;
            }
            Some(color)
        } else if c == '-' && at(i + 1, '-') {
            if at(i + 2, '[') && at(i + 3, '[') {
                *block = 1;
                i += 4;
            } else {
                i = chars.len();
            }
            Some(COMMENT)
        } else if c == '[' && at(i + 1, '[') {
            *block = 2;
            i += 2;
            Some(STRING)
        } else if matches!(c, '"' | '\'' | '`') {
            i += 1;
            while i < chars.len() && chars[i] != c {
                i += if chars[i] == '\\' { 2 } else { 1 };
            }
            i += 1;
            Some(STRING)
        } else if c.is_ascii_digit() {
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_') {
                i += 1;
            }
            Some(NUMBER)
        } else if c.is_alphabetic() || c == '_' {
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            if KEYWORDS.contains(&word.as_str()) {
                Some(KEYWORD)
            } else if BUILTINS.contains(&word.as_str()) {
                Some(BUILTIN)
            } else if chars[i..].iter().find(|c| !c.is_whitespace()) == Some(&'(') {
                Some(CALL)
            } else {
                None
            }
        } else {
            i += 1;
            None
        };
        i = i.min(chars.len());
        out[start..i].fill(color);
    }
    out
}
