use std::path::PathBuf;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, VireventError>;

#[derive(Debug, Error)]
pub enum VireventError {
    #[error("Win32 API error in {context}: code {code} ({message})")]
    Win32 {
        context: &'static str,
        code: u32,
        message: String,
    },

    #[error("GDI ChangeDisplaySettingsEx failed for '{device}': {reason} (code {code})")]
    GdiChangeFailed {
        device: String,
        code: i32,
        reason: &'static str,
    },

    #[error(
        "No connected display matched '{0}'. Run `virevent list` to see available monitor IDs and names."
    )]
    MonitorNotFound(String),

    #[error(
        "Selector '{query}' is ambiguous and matched multiple displays: {matches}. Specify the exact EDID ID (e.g. `SAM-75CB#0`)."
    )]
    AmbiguousMonitorSelector { query: String, matches: String },

    #[error("No other active display available to assign as primary before disabling this monitor")]
    NoFallbackPrimary,

    #[error("Cannot apply a topology or preset with zero active displays")]
    NoActiveDisplays,

    #[error("No free display source ID available on GPU adapter ({low:#x}:{high:#x})")]
    NoFreeSourceId { low: u32, high: i32 },

    #[error("Display configuration validation rejected by Windows driver (code {code}: {message})")]
    ValidationFailed { code: u32, message: String },

    #[error("HDR is not supported on display '{0}'")]
    HdrNotSupported(String),

    #[error("Preset '{0}' not found in configuration")]
    PresetNotFound(String),

    #[error(
        "Preset '{preset}' requires monitor '{monitor}', which is not currently connected (use `--allow-missing` to skip disconnected monitors)"
    )]
    PresetMonitorDisconnected { preset: String, monitor: String },

    #[error("Hotkey '{hotkey}' is already assigned to '{existing_owner}'")]
    HotkeyConflict {
        hotkey: String,
        existing_owner: String,
    },

    #[error("Invalid format for {field}: '{value}'. Expected {expected}")]
    InvalidFormat {
        field: &'static str,
        value: String,
        expected: &'static str,
    },

    #[error("Failed to determine user configuration directory (%APPDATA%)")]
    ConfigDirUnavailable,

    #[error(
        "File '{path}' is too large ({size_bytes} bytes; maximum allowed is {max_bytes} bytes)"
    )]
    FileTooLarge {
        path: PathBuf,
        size_bytes: u64,
        max_bytes: u64,
    },

    #[error("Configuration validation failed in '{path}': {reason}")]
    ConfigLimitExceeded { path: PathBuf, reason: String },

    #[error("I/O error accessing '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("Failed to parse TOML config '{path}': {source}")]
    TomlParse {
        path: PathBuf,
        #[source]
        source: Box<toml::de::Error>,
    },

    #[error("Failed to serialize TOML config: {0}")]
    TomlSerialize(#[from] Box<toml::ser::Error>),
}

impl VireventError {
    pub fn from_win32(context: &'static str, code: u32) -> Self {
        let message = match code {
            0 => "ERROR_SUCCESS".to_string(),
            5 => "ERROR_ACCESS_DENIED".to_string(),
            31 => "ERROR_GEN_FAILURE (device not functioning or mode unsupported)".to_string(),
            50 => "ERROR_NOT_SUPPORTED".to_string(),
            87 => "ERROR_INVALID_PARAMETER".to_string(),
            122 => "ERROR_INSUFFICIENT_BUFFER".to_string(),
            1409 => "ERROR_HOTKEY_ALREADY_REGISTERED".to_string(),
            1610 => "ERROR_BAD_CONFIGURATION".to_string(),
            _ => format!("Win32 error 0x{code:08X}"),
        };
        Self::Win32 {
            context,
            code,
            message,
        }
    }
}
