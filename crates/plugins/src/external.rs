//! Plugins as separate programs, in any language, speaking JSON lines on
//! stdin/stdout. A crash in one cannot take the service down.
use lumora_core::plugin::{EventSink, Plugin, PluginEvent, Result};
use lumora_core::{Device, Rgb, ipc::read_line};
use serde::{Deserialize, Serialize};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

#[derive(Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Op<'a> {
    Detect,
    Write { device: &'a str, colors: &'a [Rgb] },
    Resume,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Message {
    Devices(Vec<Device>),
    Error(String),
    Event(String),
}

struct Running {
    child: Child,
    stdin: ChildStdin,
    replies: Receiver<Result<Vec<Device>>>,
}

pub struct External {
    id: String,
    path: PathBuf,
    running: Option<Running>,
}

/// One plugin per executable file in `dir`.
pub fn load(dir: &Path) -> Vec<Box<dyn Plugin>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.retain(|p| is_executable(p));
    files.sort();
    files.into_iter().map(|p| Box::new(External::new(p)) as Box<dyn Plugin>).collect()
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
#[cfg(windows)]
fn is_executable(p: &Path) -> bool {
    p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

impl External {
    pub fn new(path: PathBuf) -> Self {
        let id = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        External { id, path, running: None }
    }

    fn start(&mut self, events: &EventSink) -> Result<()> {
        self.stop();
        let mut cmd = Command::new(&self.path);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // no console window
        let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", self.id))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let mut out = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        let (tx, replies) = channel();
        let (events, id) = (events.clone(), self.id.clone());
        std::thread::spawn(move || {
            while let Ok(Some(line)) = read_line(&mut out) {
                match serde_json::from_str(&line) {
                    Ok(Message::Devices(d)) => drop(tx.send(Ok(d))),
                    Ok(Message::Error(e)) => drop(tx.send(Err(e))),
                    Ok(Message::Event(e)) if e == "devices_changed" => events(PluginEvent::DevicesChanged),
                    Ok(Message::Event(_)) => {}
                    Err(e) => eprintln!("plugin {id}: bad message: {e}"),
                }
            }
        });
        self.running = Some(Running { child, stdin, replies });
        Ok(())
    }

    fn send(&mut self, op: Op) -> Result<()> {
        let r = self.running.as_mut().ok_or("plugin is not running")?;
        let mut line = serde_json::to_string(&op).map_err(|e| e.to_string())?;
        line.push('\n');
        r.stdin.write_all(line.as_bytes()).map_err(|e| {
            self.stop();
            format!("plugin {} stopped: {e}", self.id)
        })
    }

    fn stop(&mut self) {
        if let Some(mut r) = self.running.take() {
            let _ = r.child.kill();
            let _ = r.child.wait();
        }
    }
}

impl Plugin for External {
    fn id(&self) -> &str {
        &self.id
    }
    fn detect(&mut self, events: &EventSink) -> Result<Vec<Device>> {
        if self.running.as_mut().is_none_or(|r| !matches!(r.child.try_wait(), Ok(None))) {
            self.start(events)?;
        }
        // Drop a late answer to an earlier request that timed out.
        if let Some(r) = &self.running {
            while r.replies.try_recv().is_ok() {}
        }
        self.send(Op::Detect)?;
        let reply = self.running.as_ref().ok_or("not running")?.replies.recv_timeout(Duration::from_secs(5));
        reply.unwrap_or_else(|_| {
            self.stop();
            Err(format!("plugin {} did not answer", self.id))
        })
    }
    fn write(&mut self, device: &str, colors: &[Rgb]) -> Result<()> {
        self.send(Op::Write { device, colors })
    }
    fn resume(&mut self) {
        let _ = self.send(Op::Resume);
    }
}

impl Drop for External {
    fn drop(&mut self) {
        self.stop();
    }
}
