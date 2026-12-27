mod account;
mod app;
mod autoexec;
mod config;
mod doctor;
mod client;
mod editor;
mod friends;
mod history;
mod links;
mod logs;
mod process;
mod servers;
mod syntax;
mod settings;
mod term;
mod theme;
mod ui;

use std::{io, sync::mpsc, time::Instant};

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if doctor::run(&args) {
        return Ok(());
    }
    let mut app = app::App::new()?;
    let term = term::Term::open()?;
    let (sender, events) = mpsc::channel();
    logs::watch(sender.clone());
    let mut scanned: Option<Instant> = None;
    let mut dirty = true;
    let mut shape = term::size();
    let mut shown = (String::new(), Instant::now());
    loop {
        if scanned.map_or(true, |at| at.elapsed().as_secs() >= 2) {
            let before = app.clients.len();
            app.discover(&sender);
            dirty |= before != app.clients.len();
            scanned = Some(Instant::now());
        }
        while let Ok(event) = events.try_recv() {
            app.receive(event, &sender);
            dirty = true;
        }
        if app.poll() {
            dirty = true;
        }
        if app.sample() && app.tab == 2 {
            dirty = true;
        }
        if shape != term::size() {
            shape = term::size();
            dirty = true;
        }
        if shown.0 != app.message {
            shown = (app.message.clone(), Instant::now());
        } else if !app.message.is_empty() && app.options.timeout > 0 && shown.1.elapsed().as_secs() >= app.options.timeout {
            app.message.clear();
            dirty = true;
        }
        if dirty {
            ui::draw(&mut app);
            dirty = false;
        }
        for key in term::keys() {
            dirty = true;
            match app.press(&key, &term) {
                Ok(true) => {}
                Ok(false) => return Ok(()),
                Err(error) => app.message = format!("that didn't work: {error}"),
            }
        }
    }
}
