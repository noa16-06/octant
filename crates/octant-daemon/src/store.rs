//! Settings, profiles and past sessions on disk.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use octant_core::profile::{valid_name, Profile, Settings, DEFAULT_PROFILE};
use octant_ipc::Session;
use serde::Serialize;

/// Sessions shown in the app.
const RECENT_SESSIONS: usize = 30;

pub struct Store {
    config: PathBuf,
    data: PathBuf,
}

impl Store {
    pub fn open() -> Result<Self> {
        let config = dirs::config_dir()
            .context("no config folder")?
            .join("octant");
        let data = dirs::data_dir().context("no data folder")?.join("octant");
        Self::at(config, data)
    }

    pub fn at(config: PathBuf, data: PathBuf) -> Result<Self> {
        fs::create_dir_all(config.join("profiles"))?;
        fs::create_dir_all(&data)?;
        Ok(Self { config, data })
    }

    pub fn settings(&self) -> Settings {
        read(&self.config.join("settings.json")).unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        write(&self.config.join("settings.json"), settings)
    }

    fn profile_path(&self, name: &str) -> Result<PathBuf> {
        if !valid_name(name) {
            bail!("profile names may use letters, numbers, spaces, - and _ (up to 40)");
        }
        Ok(self.config.join("profiles").join(format!("{name}.json")))
    }

    pub fn profiles(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.config.join("profiles"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let name = path.file_stem()?.to_str()?.to_owned();
                (path.extension()? == "json" && valid_name(&name)).then_some(name)
            })
            .collect();
        if !names.iter().any(|n| n == DEFAULT_PROFILE) {
            names.push(DEFAULT_PROFILE.to_owned());
        }
        names.sort_by_key(|n| (n != DEFAULT_PROFILE, n.to_lowercase()));
        names
    }

    /// Loads a profile. Only the default one exists without a file.
    pub fn profile(&self, name: &str) -> Result<Profile> {
        let path = self.profile_path(name)?;
        if !path.exists() && name == DEFAULT_PROFILE {
            return Ok(Profile::new(name));
        }
        let mut profile =
            read::<Profile>(&path).with_context(|| format!("cannot load profile {name}"))?;
        profile.name = name.to_owned();
        Ok(profile.checked())
    }

    pub fn create_profile(&self, name: &str) -> Result<Profile> {
        let path = self.profile_path(name)?;
        if path.exists() || name == DEFAULT_PROFILE {
            bail!("there is already a profile named {name}");
        }
        let profile = Profile::new(name);
        write(&path, &profile)?;
        Ok(profile)
    }

    pub fn save_profile(&self, profile: &Profile) -> Result<()> {
        write(&self.profile_path(&profile.name)?, profile)
    }

    pub fn delete_profile(&self, name: &str) -> Result<()> {
        if name == DEFAULT_PROFILE {
            bail!("the default profile cannot be deleted");
        }
        fs::remove_file(self.profile_path(name)?)
            .with_context(|| format!("cannot delete profile {name}"))
    }

    pub fn sessions(&self) -> Vec<Session> {
        let text = fs::read_to_string(self.data.join("sessions.jsonl")).unwrap_or_default();
        let all: Vec<Session> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        all[all.len().saturating_sub(RECENT_SESSIONS)..].to_vec()
    }

    pub fn add_session(&self, session: &Session) -> Result<()> {
        let mut line = serde_json::to_string(session)?;
        line.push('\n');
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.data.join("sessions.jsonl"))?
            .write_all(line.as_bytes())?;
        Ok(())
    }
}

fn read<T: for<'a> serde::Deserialize<'a>>(path: &Path) -> Result<T> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

/// Writes next to the file first, so a crash never leaves half a file.
fn write(path: &Path, value: &impl Serialize) -> Result<()> {
    let draft = path.with_extension("tmp");
    fs::write(&draft, serde_json::to_vec_pretty(value)?)?;
    fs::rename(&draft, path).with_context(|| format!("cannot save {}", path.display()))
}
