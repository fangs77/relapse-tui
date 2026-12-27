use crate::config;
use crate::friends;
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

pub fn parse_cookie(text: &str) -> Result<String, String> {
    let input = text.trim();
    if input.is_empty() || input.len() > 4096 {
        return Err("paste a .ROBLOSECURITY cookie".into());
    }
    let cookie = input.split(';').map(str::trim).find_map(|part| part.strip_prefix(".ROBLOSECURITY=")).unwrap_or(input);
    if cookie.is_empty() || cookie.bytes().any(|b| b <= 32 || b >= 127 || b == b';' || b == b'"' || b == b',') {
        return Err("paste the cookie value or a .ROBLOSECURITY cookie header".into());
    }
    Ok(cookie.to_string())
}

fn sha256(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in message.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let choice = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(choice).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let majority = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(majority);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    h.iter().map(|part| format!("{part:08x}")).collect()
}

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    let temporary = path.with_extension(format!("tmp.{}", std::process::id()));
    let mut file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&temporary).map_err(|e| e.to_string())?;
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    fs::rename(&temporary, path).map_err(|e| e.to_string())
}

fn make_dir(path: &Path) -> Result<(), String> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(path).map_err(|e| e.to_string())
}

fn prepare(data: &Path, cookie: &str, user: &Value, username: &str, display: &str) -> Result<(), String> {
    let state = data.join("state");
    if state.exists() {
        return Err("that profile already has data".into());
    }
    for part in ["app/data/sober/appData", "app/config/sober", "app/cache", "app/.local/state", "assets", "assets-work"] {
        make_dir(&state.join(part))?;
    }
    write_private(&state.join(".format"), "1\n")?;
    write_private(&state.join("app/data/sober/cookies"), &format!(".ROBLOSECURITY={cookie}"))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let account = json!({"version": 1, "user_id": user, "username": username, "display_name": display, "cookie_sha256": sha256(cookie.as_bytes()), "checked_at": stamp});
    write_private(&data.join("account.json"), &(serde_json::to_string_pretty(&account).map_err(|e| e.to_string())? + "\n"))
}

fn free_name(username: &str) -> String {
    let base: String = username.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' }).take(60).collect();
    let base = if base.is_empty() || base == "." || base == ".." { "account".to_string() } else { base };
    let taken = |name: &str| config::profile_path(name).exists();
    if !taken(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|name| !taken(name)).unwrap_or(base)
}

pub fn add(text: &str) -> Result<String, String> {
    let cookie = parse_cookie(text)?;
    let who = friends::fetch("https://users.roblox.com/v1/users/authenticated", &cookie).map_err(|e| format!("roblox didn't accept that cookie: {e}"))?;
    let (id, username) = (who["id"].as_i64().filter(|n| *n > 0).ok_or("roblox didn't accept that cookie")?, who["name"].as_str().filter(|n| !n.is_empty()).ok_or("roblox didn't accept that cookie")?);
    let display = who["displayName"].as_str().filter(|n| !n.is_empty()).unwrap_or(username);
    let name = free_name(username);
    config::create(&name)?;
    let data = config::resolve(Some(&name))?.data_dir;
    if let Err(error) = prepare(Path::new(&data), &cookie, &json!(id), username, display) {
        let _ = fs::remove_dir_all(&data);
        let _ = fs::remove_dir_all(config::profile_path(&name).parent().unwrap_or(Path::new("/nonexistent")));
        return Err(error);
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_like_sha256() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(sha256(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    }

    #[test]
    fn reads_cookie_forms() {
        assert_eq!(parse_cookie("  abc123  ").unwrap(), "abc123");
        assert_eq!(parse_cookie(".ROBLOSECURITY=abc123; path=/").unwrap(), "abc123");
        assert!(parse_cookie("").is_err());
        assert!(parse_cookie("two words").is_err());
    }

    #[test]
    fn lays_out_the_profile_like_the_gtk_app() {
        let dir = std::path::PathBuf::from(format!("/tmp/tui-account-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        prepare(&dir, "secret", &json!(42), "someone", "Someone").unwrap();
        assert_eq!(fs::read_to_string(dir.join("state/app/data/sober/cookies")).unwrap(), ".ROBLOSECURITY=secret");
        assert_eq!(fs::read_to_string(dir.join("state/.format")).unwrap(), "1\n");
        let info: Value = serde_json::from_str(&fs::read_to_string(dir.join("account.json")).unwrap()).unwrap();
        assert_eq!((info["user_id"].as_i64(), info["username"].as_str(), info["version"].as_i64()), (Some(42), Some("someone"), Some(1)));
        assert_eq!(info["cookie_sha256"].as_str().map(str::len), Some(64));
        assert!(prepare(&dir, "secret", &json!(42), "someone", "Someone").is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
