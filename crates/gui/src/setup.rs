//! The "Set up" button: runs packaging/system/setup.sh through the system's
//! password dialog (pkexec), so that nobody needs a terminal.
use eframe::egui::{self, Ui};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

const DONE: &str = "/usr/local/share/lumora/setup-version";

pub struct Setup {
    /// Folder with setup.sh; only the home-folder install has one.
    dir: Option<PathBuf>,
    needed: bool,
    running: Option<Receiver<Result<(), String>>>,
    error: String,
}

impl Setup {
    pub fn new() -> Self {
        let dir = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/lumora/setup"));
        let dir = dir.filter(|d| d.join("setup.sh").exists());
        let needed = dir.as_ref().is_some_and(|d| {
            let ours = std::fs::read_to_string(d.join("setup-version")).unwrap_or_default();
            std::fs::read_to_string(DONE).unwrap_or_default() != ours
        });
        Setup { dir, needed, running: None, error: String::new() }
    }

    pub fn start(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.dir.clone().filter(|_| self.needed && self.running.is_none()) else { return };
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        self.error.clear();
        self.running = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(run(dir));
            ctx.request_repaint();
        });
    }

    /// Draws the notice while there is something to do. True = just finished.
    pub fn show(&mut self, ui: &mut Ui) -> bool {
        let finished = self.running.as_ref().and_then(|r| r.try_recv().ok());
        if let Some(result) = &finished {
            self.running = None;
            match result {
                Ok(()) => self.needed = false,
                Err(e) => self.error = e.clone(),
            }
        }
        if self.needed {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong("Finish setting up Lumora");
                if self.running.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Setting up. This can take a few minutes the first time; you can keep using the computer.");
                    });
                } else {
                    ui.label("Keeps laptop keyboard lighting working after a restart and lets key effects work. \
                              It asks for your password once. For key effects, Lumora is told only whether a key was \
                              on the left, in the middle or on the right, never which key.");
                    if ui.button("Set up").clicked() {
                        self.start(&ui.ctx().clone());
                    }
                }
                if !self.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &self.error);
                }
            });
        }
        finished.is_some_and(|r| r.is_ok())
    }
}

fn run(dir: PathBuf) -> Result<(), String> {
    let out = Command::new("pkexec")
        .arg("/bin/bash")
        .arg(dir.join("setup.sh"))
        .arg("install")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Cannot ask for the password: {e}"))?;
    match out.status.code() {
        Some(0) => Ok(()),
        Some(126) => Err("Cancelled. Nothing was changed.".into()),
        Some(127) => Err("The password was not accepted. Nothing was changed.".into()),
        _ => {
            let text = String::from_utf8_lossy(&out.stderr);
            let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
            Err(format!("Setup did not finish:\n{}", lines[lines.len().saturating_sub(6)..].join("\n")))
        }
    }
}
