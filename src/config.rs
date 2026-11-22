//! Versioned, bounded configuration with atomic replacement.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use wireless_battery::device::DeviceKind;

pub const SLOT_COUNT: usize = 16;
pub const CONFIG_FILE: &str = "traffic-monitor-battery.json";
pub const MIN_POLL_SECONDS: u32 = 5;
pub const MAX_POLL_SECONDS: u32 = 3600;
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

/// A stable device identity, independent of discovery order or connection state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub key: String,
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub kind: DeviceKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub schema_version: u32,
    pub poll_interval_secs: u32,
    pub preview: bool,
    /// Draw the percent text inside each tile; when false the tile is icon-only.
    #[serde(default)]
    pub show_percent: bool,
    pub ignored_devices: String,
    /// Stable device keys the user unchecked in the options dialog.
    #[serde(default)]
    pub hidden_keys: Vec<String>,
    pub bindings: Vec<Option<Binding>>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: 1,
            poll_interval_secs: 60,
            preview: false,
            show_percent: false,
            ignored_devices: String::new(),
            hidden_keys: Vec::new(),
            bindings: vec![None; SLOT_COUNT],
        }
    }
}

impl Config {
    pub fn validate(&self) -> io::Result<()> {
        let invalid = |message| io::Error::new(io::ErrorKind::InvalidData, message);
        if self.schema_version != 1 {
            return Err(invalid("unsupported battery configuration schema_version"));
        }
        if !(MIN_POLL_SECONDS..=MAX_POLL_SECONDS).contains(&self.poll_interval_secs) {
            return Err(invalid("poll_interval_secs must be between 5 and 3600"));
        }
        if self.bindings.len() != SLOT_COUNT {
            return Err(invalid("bindings must contain exactly 16 entries"));
        }
        if self.ignored_devices.len() > 16_384 {
            return Err(invalid("ignored_devices exceeds its size limit"));
        }
        for token in self
            .ignored_devices
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .filter(|part| !part.is_empty())
        {
            if wireless_battery::model::parse_ignored(token).len() != 1 {
                return Err(invalid(
                    "ignored_devices requires hexadecimal VID:PID pairs",
                ));
            }
        }
        if self.hidden_keys.len() > SLOT_COUNT {
            return Err(invalid("hidden_keys exceeds the slot count"));
        }
        for key in &self.hidden_keys {
            if key.is_empty() || key.len() > 16_384 || key.contains('\0') {
                return Err(invalid("invalid hidden device key"));
            }
        }
        let mut keys = BTreeSet::new();
        for binding in self.bindings.iter().flatten() {
            if binding.key.is_empty()
                || binding.key.len() > 16_384
                || binding.name.len() > 2048
                || binding.label.chars().count() > 24
                || binding.key.contains('\0')
                || binding.name.contains('\0')
                || binding.label.contains('\0')
            {
                return Err(invalid("invalid battery slot binding"));
            }
            if !keys.insert(&binding.key) {
                return Err(invalid(
                    "a device cannot be bound to multiple battery slots",
                ));
            }
        }
        Ok(())
    }

    pub fn load(dir: &Path) -> io::Result<Self> {
        let file = match File::open(dir.join(CONFIG_FILE)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        file.take(MAX_CONFIG_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_CONFIG_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "battery configuration exceeds 1 MiB",
            ));
        }
        let config: Self = serde_json::from_slice(&bytes)?;
        config.validate()?;
        Ok(config)
    }

    pub fn save(&self, dir: &Path) -> io::Result<()> {
        self.validate()?;
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        fs::create_dir_all(dir)?;
        let (mut file, temporary) = create_temporary(dir)?;
        let result = (|| {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            replace(&temporary, &dir.join(CONFIG_FILE))
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }
}

fn create_temporary(dir: &Path) -> io::Result<(File, PathBuf)> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    for _ in 0..16 {
        let path = dir.join(format!(
            ".{CONFIG_FILE}.{}.{}.tmp",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate a battery configuration temporary file",
    ))
}

#[cfg(not(windows))]
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

#[cfg(windows)]
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let from: Vec<_> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<_> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: both pointers refer to live NUL-terminated UTF-16 path buffers.
    if unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn binding(key: &str) -> Option<Binding> {
        Some(Binding {
            key: key.into(),
            name: "Mouse".into(),
            label: "Mouse".into(),
            kind: DeviceKind::Mouse,
        })
    }

    #[test]
    fn minimal_config_is_complete_and_not_in_preview_by_default() {
        let config: Config = serde_json::from_str("{}").unwrap();
        config.validate().unwrap();
        assert_eq!(config.bindings.len(), SLOT_COUNT);
        assert!(!config.preview);
        assert_eq!(config.poll_interval_secs, 60);
    }

    #[test]
    fn invalid_configuration_never_silently_reassigns_devices() {
        let mut config = Config::default();
        config.bindings[0] = binding("same");
        config.bindings[1] = binding("same");
        assert!(config.validate().is_err());
        config.bindings[1] = None;
        config.validate().unwrap();
        config.schema_version = 2;
        assert!(config.validate().is_err());
        assert!(serde_json::from_str::<Config>("{\"prevew\":true}").is_err());
    }

    #[test]
    fn invalid_poll_intervals_and_hardware_filters_are_rejected() {
        for seconds in [0, 4, 3601, u32::MAX] {
            let config = Config {
                poll_interval_secs: seconds,
                ..Config::default()
            };
            assert!(config.validate().is_err());
        }
        let mut config = Config {
            ignored_devices: "046d:c547, 28bd:0947".into(),
            ..Config::default()
        };
        config.validate().unwrap();
        config.ignored_devices = "1046d:c547".into();
        assert!(config.validate().is_err());
    }

    #[test]
    fn atomic_replacement_preserves_complete_unicode_config() {
        let dir = std::env::temp_dir().join(format!(
            "tm-battery-config-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut config = Config::default();
        config.bindings[2] = Some(Binding {
            key: "hid:мышь🎮".into(),
            name: "Беспроводная мышь".into(),
            label: "Мышь".into(),
            kind: DeviceKind::Mouse,
        });
        config.save(&dir).unwrap();
        config.poll_interval_secs = 120;
        config.save(&dir).unwrap();
        assert_eq!(Config::load(&dir).unwrap(), config);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::write(dir.join(CONFIG_FILE), "{corrupt").unwrap();
        assert!(Config::load(&dir).is_err());
        assert_eq!(
            fs::read_to_string(dir.join(CONFIG_FILE)).unwrap(),
            "{corrupt"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
