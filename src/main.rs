mod app;
mod autoexec;
mod config;
mod client;
mod editor;
mod friends;
mod history;
mod settings;
mod term;
mod theme;
mod ui;

use std::{io, sync::mpsc, time::Instant};

fn main() -> io::Result<()> {
    let mut app = app::App::new()?;
    let term = term::Term::open()?;
    let (sender, events) = mpsc::channel();
    let mut scanned: Option<Instant> = None;
    let mut dirty = true;
    let mut shape = term::size();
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
        if shape != term::size() {
            shape = term::size();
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
