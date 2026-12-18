use crate::error::{Result, VireventError};
use crate::preset::AppConfig;
use std::fmt;
use std::str::FromStr;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};

/// Parsed global hotkey compatible with Win32 `RegisterHotKey` (anti-cheat safe, zero keyboard hook).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HotkeySpec {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub vk: u32,
}

impl HotkeySpec {
    pub fn to_win32(self) -> (HOT_KEY_MODIFIERS, u32) {
        let mut mods = MOD_NOREPEAT;
        if self.ctrl {
            mods |= MOD_CONTROL;
        }
        if self.alt {
            mods |= MOD_ALT;
        }
        if self.shift {
            mods |= MOD_SHIFT;
        }
        if self.win {
            mods |= MOD_WIN;
        }
        (mods, self.vk)
    }

    /// Canonical compact string stored in `config.toml` (e.g. `"Ctrl+Alt+1"`).
    pub fn canonical_string(self) -> String {
        self.format_joined("+")
    }

    /// Spaced label for UI badges (e.g. `"Ctrl + Alt + 1"`).
    pub fn ui_label(self) -> String {
        self.format_joined(" + ")
    }

    fn format_joined(self, sep: &str) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.ctrl {
            parts.push("Ctrl".to_string());
        }
        if self.alt {
            parts.push("Alt".to_string());
        }
        if self.shift {
            parts.push("Shift".to_string());
        }
        if self.win {
            parts.push("Win".to_string());
        }
        parts.push(vk_to_name(self.vk));
        parts.join(sep)
    }
}

impl fmt::Display for HotkeySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.canonical_string())
    }
}

impl FromStr for HotkeySpec {
    type Err = VireventError;

    fn from_str(s: &str) -> Result<Self> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Err(VireventError::InvalidFormat {
                field: "hotkey",
                value: s.to_string(),
                expected: "modifier + key (e.g. 'Ctrl+Alt+1' or 'Ctrl+Shift+F1')",
            });
        }

        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut win = false;
        let mut main_vk: Option<u32> = None;

        for raw_token in trimmed.split('+') {
            let tok = raw_token.trim().to_ascii_uppercase();
            if tok.is_empty() {
                continue;
            }
            match tok.as_str() {
                "CTRL" | "CONTROL" => ctrl = true,
                "ALT" | "OPTION" => alt = true,
                "SHIFT" | "MAJ" => shift = true,
                "WIN" | "SUPER" | "META" | "CMD" => win = true,
                key_tok => {
                    if main_vk.is_some() {
                        return Err(VireventError::InvalidFormat {
                            field: "hotkey",
                            value: s.to_string(),
                            expected: "single non-modifier key (e.g. 'Ctrl+Alt+1')",
                        });
                    }
                    main_vk = Some(name_to_vk(key_tok).ok_or_else(|| VireventError::InvalidFormat {
                        field: "hotkey key",
                        value: raw_token.trim().to_string(),
                        expected: "A-Z, 0-9, F1-F24, Tab, Space, Home, End, PgUp, PgDn, or Arrow key",
                    })?);
                }
            }
        }

        let vk = main_vk.ok_or_else(|| VireventError::InvalidFormat {
            field: "hotkey",
            value: s.to_string(),
            expected: "modifier + main key (e.g. 'Ctrl+Alt+1')",
        })?;

        // Require at least one modifier unless it is a dedicated function key F1..F24
        let is_function_key = (0x70..=0x87).contains(&vk);
        if !(ctrl || alt || shift || win || is_function_key) {
            return Err(VireventError::InvalidFormat {
                field: "hotkey",
                value: s.to_string(),
                expected: "at least one modifier (Ctrl, Alt, Shift, Win) or F1-F24",
            });
        }

        Ok(Self {
            ctrl,
            alt,
            shift,
            win,
            vk,
        })
    }
}

/// Converts a GPUI keystroke name (e.g. `"1"`, `"a"`, `"f1"`, `"tab"`, `"up"`) into a Windows Virtual-Key code.
pub fn gpui_key_to_vk(key: &str) -> Option<u32> {
    name_to_vk(&key.trim().to_ascii_uppercase())
}

fn name_to_vk(upper: &str) -> Option<u32> {
    if upper.len() == 1 {
        let b = upper.as_bytes()[0];
        if b.is_ascii_uppercase() || b.is_ascii_digit() {
            return Some(u32::from(b));
        }
    }

    if let Some(rest) = upper.strip_prefix('F')
        && let Ok(n) = rest.parse::<u32>()
        && (1..=24).contains(&n)
    {
        return Some(0x70 + (n - 1));
    }

    if let Some(rest) = upper.strip_prefix("NUMPAD")
        && let Ok(n) = rest.parse::<u32>()
        && n <= 9
    {
        return Some(0x60 + n);
    }

    match upper {
        "TAB" => Some(0x09),
        "SPACE" | "SPACEBAR" => Some(0x20),
        "PAGEUP" | "PGUP" => Some(0x21),
        "PAGEDOWN" | "PGDN" => Some(0x22),
        "END" => Some(0x23),
        "HOME" => Some(0x24),
        "LEFT" | "ARROWLEFT" => Some(0x25),
        "UP" | "ARROWUP" => Some(0x26),
        "RIGHT" | "ARROWRIGHT" => Some(0x27),
        "DOWN" | "ARROWDOWN" => Some(0x28),
        "INSERT" | "INS" => Some(0x2D),
        "DELETE" | "DEL" => Some(0x2E),
        "BACKSPACE" => Some(0x08),
        "MINUS" | "-" => Some(0xBD),
        "EQUAL" | "=" | "PLUS" => Some(0xBB),
        _ => None,
    }
}

fn vk_to_name(vk: u32) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk).unwrap_or('?').to_string(),
        0x60..=0x69 => format!("Numpad{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        0x08 => "Backspace".to_string(),
        0x09 => "Tab".to_string(),
        0x20 => "Space".to_string(),
        0x21 => "PgUp".to_string(),
        0x22 => "PgDn".to_string(),
        0x23 => "End".to_string(),
        0x24 => "Home".to_string(),
        0x25 => "Left".to_string(),
        0x26 => "Up".to_string(),
        0x27 => "Right".to_string(),
        0x28 => "Down".to_string(),
        0x2D => "Insert".to_string(),
        0x2E => "Delete".to_string(),
        0xBB => "=".to_string(),
        0xBD => "-".to_string(),
        other => format!("VK_{other:02X}"),
    }
}

/// Checks if `candidate` conflicts with any existing preset hotkey or `settings.cycle_hotkey`,
/// ignoring `ignore_owner` (when editing that preset) or `"__cycle__"` (when editing cycle hotkey).
pub fn find_hotkey_conflict(
    cfg: &AppConfig,
    candidate: HotkeySpec,
    ignore_owner: Option<&str>,
) -> Option<String> {
    if ignore_owner != Some("__cycle__")
        && let Some(ref cycle_str) = cfg.settings.cycle_hotkey
        && let Ok(parsed) = HotkeySpec::from_str(cycle_str)
        && parsed == candidate
    {
        return Some("Cycle".to_string());
    }

    for (name, preset) in &cfg.presets {
        if ignore_owner == Some(name.as_str()) {
            continue;
        }
        if let Some(ref hk_str) = preset.hotkey
            && let Ok(parsed) = HotkeySpec::from_str(hk_str)
            && parsed == candidate
        {
            return Some(name.clone());
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_normalizes_hotkeys() {
        let hk = HotkeySpec::from_str("ctrl + alt + 1").unwrap();
        assert!(hk.ctrl && hk.alt && !hk.shift && !hk.win);
        assert_eq!(hk.canonical_string(), "Ctrl+Alt+1");
        assert_eq!(hk.ui_label(), "Ctrl + Alt + 1");

        let tab = HotkeySpec::from_str("Ctrl+Alt+Tab").unwrap();
        assert_eq!(tab.canonical_string(), "Ctrl+Alt+Tab");

        let f12 = HotkeySpec::from_str("F12").unwrap();
        assert_eq!(f12.canonical_string(), "F12");

        // Bare alphanumeric without modifier must be rejected
        assert!(HotkeySpec::from_str("1").is_err());
    }
}
