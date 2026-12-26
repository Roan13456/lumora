//! Local-only transport: a private Unix socket on Linux, a named pipe on Windows.
use crate::proto::{Request, Response};
use interprocess::local_socket::{Listener, ListenerOptions, Name, Stream, prelude::*};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;

/// Largest accepted message. Real ones are far smaller.
const MAX_LINE: u64 = 4 * 1024 * 1024;

#[cfg(unix)]
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("LUMORA_SOCKET") {
        return p.into();
    }
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(d) => PathBuf::from(d).join("lumora.sock"),
        None => config_dir().join("lumora.sock"),
    }
}

#[cfg(unix)]
fn name() -> io::Result<Name<'static>> {
    use interprocess::local_socket::GenericFilePath;
    socket_path().to_fs_name::<GenericFilePath>()
}

#[cfg(windows)]
fn name() -> io::Result<Name<'static>> {
    use interprocess::local_socket::GenericNamespaced;
    let user = std::env::var("USERNAME").unwrap_or_default();
    let n = std::env::var("LUMORA_SOCKET").unwrap_or_else(|_| format!("lumora-{}", crate::device::clean_id(&user)));
    n.to_ns_name::<GenericNamespaced>()
}

pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("LUMORA_CONFIG_DIR") {
        return d.into();
    }
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(unix)]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    base.unwrap_or_else(std::env::temp_dir).join("lumora")
}

/// Binds the endpoint. Fails with `AddrInUse` when another service is running.
pub fn listen() -> io::Result<Listener> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = socket_path();
        if Stream::connect(name()?).is_ok() {
            return Err(io::ErrorKind::AddrInUse.into());
        }
        let _ = std::fs::remove_file(&path); // stale socket from a crash
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let l = ListenerOptions::new().name(name()?).create_sync()?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        Ok(l)
    }
    #[cfg(windows)]
    ListenerOptions::new().name(name()?).create_sync().map_err(|e| {
        if e.kind() == io::ErrorKind::PermissionDenied { io::ErrorKind::AddrInUse.into() } else { e }
    })
}

/// Reads one line; `None` at end of stream.
pub fn read_line(r: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut s = String::new();
    let n = r.by_ref().take(MAX_LINE).read_line(&mut s)?;
    if n == 0 {
        return Ok(None);
    }
    if !s.ends_with('\n') && n as u64 == MAX_LINE {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "message too long"));
    }
    Ok(Some(s))
}

pub struct Client(BufReader<Stream>);

impl Client {
    pub fn connect() -> io::Result<Client> {
        Ok(Client(BufReader::new(Stream::connect(name()?)?)))
    }
    pub fn call(&mut self, req: &Request) -> Result<Response, String> {
        let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
        line.push('\n');
        self.0.get_mut().write_all(line.as_bytes()).map_err(|e| e.to_string())?;
        let reply = read_line(&mut self.0).map_err(|e| e.to_string())?.ok_or("the service closed the connection")?;
        serde_json::from_str(&reply).map_err(|e| e.to_string())
    }
}
