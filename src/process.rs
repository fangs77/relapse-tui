use std::collections::HashMap;
use std::fs;
use std::thread;
use std::time::Duration;

pub struct Proc {
    pub parent: u64,
    pub ticks: u64,
    pub rss_kb: u64,
}

pub fn snapshot() -> HashMap<u64, Proc> {
    let page_kb = (unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64) / 1024;
    let mut all = HashMap::new();
    let Ok(entries) = fs::read_dir("/proc") else { return all };
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u64>().ok()) else { continue };
        let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else { continue };
        let Some(rest) = stat.rfind(')').map(|i| &stat[i + 2..]) else { continue };
        let fields: Vec<&str> = rest.split_whitespace().collect();
        if fields.len() < 13 {
            continue;
        }
        let number = |i: usize| fields[i].parse::<u64>().unwrap_or(0);
        let rss = fs::read_to_string(entry.path().join("statm")).ok().and_then(|t| t.split_whitespace().nth(1).and_then(|n| n.parse::<u64>().ok())).unwrap_or(0);
        all.insert(pid, Proc { parent: number(1), ticks: number(11) + number(12), rss_kb: rss * page_kb });
    }
    all
}

pub fn tree(root: u64, all: &HashMap<u64, Proc>) -> Vec<u64> {
    let mut out = vec![root];
    let mut index = 0;
    while index < out.len() {
        let parent = out[index];
        for (pid, process) in all {
            if process.parent == parent && !out.contains(pid) {
                out.push(*pid);
            }
        }
        index += 1;
    }
    out
}

pub fn usage(root: u64, all: &HashMap<u64, Proc>) -> (u64, u64) {
    if !all.contains_key(&root) {
        return (0, 0);
    }
    tree(root, all).iter().filter_map(|pid| all.get(pid)).fold((0, 0), |(ticks, rss), p| (ticks + p.ticks, rss + p.rss_kb))
}

pub fn clock_ticks() -> f64 {
    (unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1)) as f64
}

pub fn kill_tree(root: u64) -> Result<(), String> {
    let all = snapshot();
    if root <= 1 || !all.contains_key(&root) {
        return Err("couldn't find that process on this system".into());
    }
    let pids = tree(root, &all);
    if pids.contains(&(std::process::id() as u64)) {
        return Err("that would close relapse tui itself".into());
    }
    for pid in pids.iter().rev() {
        unsafe { libc::kill(*pid as i32, libc::SIGTERM) };
    }
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(3));
        for pid in pids {
            if fs::metadata(format!("/proc/{pid}")).is_ok() {
                unsafe { libc::kill(pid as i32, libc::SIGKILL) };
            }
        }
    });
    Ok(())
}

pub fn memory(kb: u64) -> String {
    match kb {
        0..=1023 => format!("{kb} KB"),
        1024..=1_048_575 => format!("{} MB", kb / 1024),
        _ => format!("{:.1} GB", kb as f64 / 1_048_576.0),
    }
}
