//! lumorad - the background service. Runs as the logged-in user, so it can
//! show a tray icon and never needs administrator rights.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod engine;
mod inputs;
mod platform;
mod store;

use engine::{Engine, Event};
use interprocess::local_socket::prelude::*;
use lumora_core::{ipc, proto::Response};
use std::io::{BufReader, Write};
use std::sync::mpsc::{Sender, channel};
use std::thread;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("lumorad {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // Before any thread starts, so that every thread inherits the signal mask.
    platform::init();
    let listener = match ipc::listen() {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            eprintln!("lumorad is already running");
            std::process::exit(2);
        }
        Err(e) => {
            eprintln!("cannot open the control socket: {e}");
            std::process::exit(1);
        }
    };
    let (tx, rx) = channel();
    let ui = platform::start(tx.clone(), !args.iter().any(|a| a == "--no-tray"));
    let requests = tx.clone();
    let _ = thread::Builder::new().stack_size(64 * 1024).spawn(move || {
        for conn in listener.incoming().flatten() {
            let tx = requests.clone();
            let _ = thread::Builder::new().stack_size(256 * 1024).spawn(move || serve(conn, tx));
        }
    });
    Engine::new(tx, ui).run(rx);
    #[cfg(unix)]
    let _ = std::fs::remove_file(ipc::socket_path());
}

fn serve(conn: LocalSocketStream, tx: Sender<Event>) {
    let mut conn = BufReader::new(conn);
    while let Ok(Some(line)) = ipc::read_line(&mut conn) {
        let reply = match serde_json::from_str(&line) {
            Ok(req) => {
                let (rtx, rrx) = channel();
                if tx.send(Event::Request(req, rtx)).is_err() {
                    return;
                }
                rrx.recv().unwrap_or_else(|_| Response::from_result(Err("shutting down".into())))
            }
            Err(e) => Response::from_result(Err(format!("bad request: {e}"))),
        };
        let mut out = serde_json::to_vec(&reply).unwrap_or_default();
        out.push(b'\n');
        if conn.get_mut().write_all(&out).is_err() {
            return;
        }
    }
}
