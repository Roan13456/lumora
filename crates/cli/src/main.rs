//! lumora - controls the background service from a terminal or script.
use lumora_core::proto::{Config, DeviceEntry, Request, Response, Status};
use lumora_core::{Direction, EffectSpec, Mode, ipc::Client};
use std::process::{ExitCode, Stdio};
use std::time::Duration;

const HELP: &str = "\
lumora - RGB lighting control

  lumora status                       what is running, memory use, problems
  lumora devices                      list devices and zones
  lumora modes                        list lighting modes
  lumora set <mode|color> [options]   change the lights
      -d, --device <id[/zone]>        only this device or zone (default: all)
      -c, --color <color,...>         names or RRGGBB
      -s, --speed <0-100>             50 is normal
      --direction <left|right|up|down|diagonal|center-out>
  lumora clear <id[/zone]>            follow the 'all devices' setting again
  lumora brightness <0-100> [-d <id[/zone]>]
  lumora on | off
  lumora profile list | save <name> | load <name> | delete <name>
  lumora config [<option> <on|off|value>]
      allow-strobe, allow-key-input, openrgb-port,
      openrgb-launch <program>, openrgb-stop-when-idle
  lumora rescan                       look for devices again
  lumora autostart on | off           start the service when you log in
  lumora start | quit                 start or stop the service

Add --json to any command for machine-readable output.
Examples:  lumora set red
           lumora set wave -c 00aaff,9600ff --direction center-out -s 40";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let json = args.iter().any(|a| a == "--json");
    args.retain(|a| a != "--json");
    match run(&args, json) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("lumora: {e}");
            ExitCode::FAILURE
        }
    }
}

type Result<T> = std::result::Result<T, String>;

fn call(r: Request) -> Result<Response> {
    let mut c = Client::connect().map_err(|_| "the service is not running; start it with 'lumora start'")?;
    let resp = c.call(&r)?;
    if resp.ok { Ok(resp) } else { Err(resp.error) }
}

/// Splits positional words from options.
struct Args {
    words: Vec<String>,
    device: String,
    colors: Option<String>,
    speed: Option<String>,
    direction: Option<String>,
}
fn parse(args: &[String]) -> Result<Args> {
    let mut a = Args { words: vec![], device: "*".into(), colors: None, speed: None, direction: None };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "-d" | "--device" => a.device = value()?,
            "-c" | "--color" | "--colors" => a.colors = Some(value()?),
            "-s" | "--speed" => a.speed = Some(value()?),
            "--direction" => a.direction = Some(value()?),
            o if o.starts_with('-') && o.len() > 1 => return Err(format!("unknown option '{o}'; see 'lumora help'")),
            _ => a.words.push(arg.clone()),
        }
    }
    Ok(a)
}

fn percent(s: &str) -> Result<u8> {
    s.trim_end_matches('%').parse().ok().filter(|v| *v <= 100).ok_or(format!("'{s}' is not a number from 0 to 100"))
}
fn switch(s: &str) -> Result<bool> {
    match s {
        "on" | "true" | "yes" => Ok(true),
        "off" | "false" | "no" => Ok(false),
        _ => Err(format!("'{s}' should be on or off")),
    }
}

fn effect(a: &Args, what: &str) -> Result<EffectSpec> {
    let mut e = match Mode::from_cli(what) {
        Some(m) => EffectSpec::new(m),
        None => EffectSpec::solid(what.parse().map_err(|_| format!("'{what}' is neither a mode nor a color; see 'lumora modes'"))?),
    };
    if let Some(c) = &a.colors {
        e.colors = c.split(',').map(|c| c.trim().parse()).collect::<Result<_>>()?;
    }
    if let Some(s) = &a.speed {
        e.speed = percent(s)?;
    }
    if let Some(d) = &a.direction {
        let known = Direction::ALL.into_iter().find(|x| x.label() == d.replace('_', "-"));
        e.direction = known.ok_or(format!("unknown direction '{d}'"))?;
    }
    Ok(e)
}

fn run(args: &[String], json: bool) -> Result<()> {
    let a = parse(args)?;
    let words: Vec<&str> = a.words.iter().map(String::as_str).collect();
    let target = a.device.clone();
    let req = match words[..] {
        [] | ["help"] => {
            println!("{HELP}");
            return Ok(());
        }
        ["modes"] => {
            for m in Mode::ALL {
                println!("{:<18} {}", m.cli_name(), m.group());
            }
            return Ok(());
        }
        ["start"] => return start(),
        ["autostart", s] => return autostart::set(switch(s)?),
        ["status"] => Request::Status,
        ["devices"] => Request::Devices,
        ["set", what] => Request::Set { target, effect: effect(&a, what)? },
        ["clear", t] => Request::Clear { target: t.into() },
        ["brightness", v] => Request::Brightness { target, value: percent(v)? },
        [s @ ("on" | "off")] => Request::Power { on: s == "on" },
        ["profile", "list"] => Request::Profiles,
        ["profile", "save", n] => Request::SaveProfile { name: n.into() },
        ["profile", "load", n] => Request::LoadProfile { name: n.into() },
        ["profile", "delete", n] => Request::DeleteProfile { name: n.into() },
        ["config"] => Request::GetConfig,
        ["config", key, value] => Request::SetConfig { config: changed_config(key, value)? },
        ["rescan"] => Request::Rescan,
        ["quit"] => Request::Quit,
        _ => return Err("I do not understand that; see 'lumora help'".into()),
    };
    let resp = call(req.clone())?;
    if json {
        println!("{}", resp.data);
        return Ok(());
    }
    match req {
        Request::Status => {
            let s: Status = resp.parse()?;
            println!("lumorad {}: {}", s.version, if s.scene.on { "lights on" } else { "lights off" });
            if let Some(p) = &s.profile {
                println!("profile: {p}");
            }
            for (t, e) in &s.scene.effects {
                println!("  {:<28} {}", if t == "*" { "all devices" } else { t }, e.mode.cli_name());
            }
            println!("frames per second: {}", s.fps);
            print!("memory: {:.1} MB", s.memory_kb as f32 / 1024.0);
            if s.helper_memory_kb > 0 {
                print!(" + {:.1} MB for OpenRGB", s.helper_memory_kb as f32 / 1024.0);
            }
            println!();
            s.warnings.iter().for_each(|w| println!("warning: {w}"));
        }
        Request::Devices => {
            let list: Vec<DeviceEntry> = resp.parse()?;
            if list.is_empty() {
                println!("no devices found; 'lumora status' shows known problems");
            }
            for d in list {
                println!("{}  ({}, {:?}, via {})", d.device.id, d.device.name, d.device.kind, d.plugin);
                for (i, z) in d.device.zones.iter().enumerate() {
                    println!("    {}/{i}  {} - {} LED{}", d.device.id, z.name, z.leds, if z.leds == 1 { "" } else { "s" });
                }
            }
        }
        Request::Profiles => resp.parse::<Vec<String>>()?.iter().for_each(|p| println!("{p}")),
        Request::GetConfig => println!("{}", serde_json::to_string_pretty(&resp.data).unwrap_or_default()),
        _ => {}
    }
    Ok(())
}

fn changed_config(key: &str, value: &str) -> Result<Config> {
    let mut c: Config = call(Request::GetConfig)?.parse()?;
    match key {
        "allow-strobe" => {
            c.allow_strobe = switch(value)?;
            if c.allow_strobe {
                eprintln!("Warning: flashing lights can trigger seizures in people with photosensitive epilepsy.");
            }
        }
        "allow-key-input" => c.allow_key_input = switch(value)?,
        "openrgb-launch" => c.openrgb.launch = if value == "off" { String::new() } else { value.into() },
        "openrgb-stop-when-idle" => c.openrgb.stop_when_idle = switch(value)?,
        "openrgb-port" => c.openrgb.port = value.parse().map_err(|_| "not a port number")?,
        _ => return Err(format!("unknown option '{key}'")),
    }
    Ok(c)
}

fn service_path() -> Result<std::path::PathBuf> {
    let name = if cfg!(windows) { "lumorad.exe" } else { "lumorad" };
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(me.parent().map(|d| d.join(name)).filter(|p| p.exists()).unwrap_or_else(|| name.into()))
}

fn start() -> Result<()> {
    if Client::connect().is_ok() {
        return Ok(());
    }
    let mut cmd = std::process::Command::new(service_path()?);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0); // survive Ctrl+C in this terminal
    cmd.spawn().map_err(|e| format!("cannot start lumorad: {e}"))?;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        if Client::connect().is_ok() {
            return Ok(());
        }
    }
    Err("the service did not come up; run 'lumorad' directly to see why".into())
}

#[cfg(unix)]
mod autostart {
    /// The packages install a systemd user unit.
    pub fn set(on: bool) -> Result<(), String> {
        let action = if on { "enable" } else { "disable" };
        let r = std::process::Command::new("systemctl").args(["--user", action, "lumora.service"]).status();
        match r {
            Ok(s) if s.success() => Ok(()),
            Ok(_) => Err("systemctl reported an error (is lumora.service installed?)".into()),
            Err(e) => Err(format!("cannot run systemctl: {e}")),
        }
    }
}
#[cfg(windows)]
mod autostart {
    /// A per-user Run entry: no administrator rights, visible in Task Manager.
    pub fn set(on: bool) -> Result<(), String> {
        const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let mut c = std::process::Command::new("reg");
        if on {
            let exe = format!("\"{}\"", super::service_path()?.display());
            c.args(["add", KEY, "/v", "Lumora", "/t", "REG_SZ", "/d", &exe, "/f"]);
        } else {
            c.args(["delete", KEY, "/v", "Lumora", "/f"]);
        }
        let out = c.output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
    }
}
