//! Settings on disk. Files are written only when their content changed, and
//! replaced atomically so a power cut cannot leave half a file.
use lumora_core::{ipc::config_dir, proto::{Config, Scene}};
use serde::{Serialize, de::DeserializeOwned};
use std::{fs, io, path::{Path, PathBuf}};

fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(text) = fs::read_to_string(path) else { return T::default() };
    serde_json::from_str(&text).unwrap_or_else(|e| {
        eprintln!("{}: {e}; using defaults, the old file is kept as .bad", path.display());
        let _ = fs::rename(path, path.with_extension("bad"));
        T::default()
    })
}

fn save(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    if fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    let write = || -> io::Result<()> {
        fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, &text)?;
        fs::rename(&tmp, path)
    };
    write().map_err(|e| format!("cannot save {}: {e}", path.display()))
}

pub fn load_config() -> Config {
    load(&config_dir().join("config.json"))
}
pub fn save_config(c: &Config) -> Result<(), String> {
    save(&config_dir().join("config.json"), c)
}
pub fn load_scene() -> Scene {
    load(&config_dir().join("state.json"))
}
pub fn save_scene(s: &Scene) -> Result<(), String> {
    save(&config_dir().join("state.json"), s)
}

fn profile_path(name: &str) -> Result<PathBuf, String> {
    let ok = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_');
    if name.is_empty() || name.len() > 64 || name.trim() != name || !name.chars().all(ok) {
        return Err("profile names may contain letters, digits, spaces, '-' and '_'".into());
    }
    Ok(config_dir().join("profiles").join(format!("{name}.json")))
}
pub fn profiles() -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(config_dir().join("profiles"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(String::from))
        .collect();
    v.sort();
    v
}
pub fn save_profile(name: &str, s: &Scene) -> Result<(), String> {
    save(&profile_path(name)?, s)
}
pub fn load_profile(name: &str) -> Result<Scene, String> {
    let text = fs::read_to_string(profile_path(name)?).map_err(|_| format!("there is no profile '{name}'"))?;
    serde_json::from_str(&text).map_err(|e| format!("profile '{name}' is damaged: {e}"))
}
pub fn delete_profile(name: &str) -> Result<(), String> {
    fs::remove_file(profile_path(name)?).map_err(|_| format!("there is no profile '{name}'"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn profile_names_cannot_escape_the_folder() {
        for bad in ["", "../x", "a/b", "a\\b", ".hidden", "c:x", " a", "x\0"] {
            assert!(super::profile_path(bad).is_err(), "{bad:?}");
        }
        assert!(super::profile_path("Nacht Modus-2").is_ok());
    }
}
