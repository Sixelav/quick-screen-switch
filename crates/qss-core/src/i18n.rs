use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use windows::Win32::Globalization::GetUserDefaultUILanguage;

use crate::error::{QssError, Result};
use crate::model::DisplayOrientation;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguagePref {
    #[default]
    Auto,
    Fr,
    En,
}

impl LanguagePref {
    pub fn resolve(self) -> Locale {
        match self {
            Self::Auto => detect_system_locale(),
            Self::Fr => Locale::Fr,
            Self::En => Locale::En,
        }
    }
}

impl fmt::Display for LanguagePref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => write!(f, "auto"),
            Self::Fr => write!(f, "fr"),
            Self::En => write!(f, "en"),
        }
    }
}

impl FromStr for LanguagePref {
    type Err = QssError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" | "system" => Ok(Self::Auto),
            "fr" | "french" | "francais" | "français" => Ok(Self::Fr),
            "en" | "english" => Ok(Self::En),
            _ => Err(QssError::InvalidFormat {
                field: "language",
                value: s.to_string(),
                expected: "'auto', 'fr', or 'en'",
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePref {
    #[default]
    Auto,
    Dark,
    Light,
}

impl ThemePref {
    pub fn is_dark(self) -> bool {
        match self {
            Self::Dark => true,
            Self::Light => false,
            Self::Auto => crate::startup::is_system_dark_mode(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    Fr,
    En,
}

/// Detects the user's Windows UI language (`fr-*` -> `Locale::Fr`, otherwise `Locale::En`).
pub fn detect_system_locale() -> Locale {
    // SAFETY: `GetUserDefaultUILanguage` takes no arguments and always returns a valid LANGID.
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    let primary_lang = lang_id & 0x03FF;
    if primary_lang == 0x000C {
        Locale::Fr
    } else {
        Locale::En
    }
}

impl Locale {
    pub const fn strings(self) -> &'static Strings {
        match self {
            Self::Fr => &STRINGS_FR,
            Self::En => &STRINGS_EN,
        }
    }

    pub const fn orientation_label(self, o: DisplayOrientation) -> &'static str {
        let s = self.strings();
        match o {
            DisplayOrientation::Landscape => s.orientation_landscape,
            DisplayOrientation::Portrait => s.orientation_portrait,
            DisplayOrientation::LandscapeFlipped => s.orientation_landscape_flipped,
            DisplayOrientation::PortraitFlipped => s.orientation_portrait_flipped,
        }
    }
}

pub struct Strings {
    pub app_name: &'static str,
    pub app_subtitle: &'static str,
    pub my_presets: &'static str,
    pub active_badge: &'static str,
    pub cycle_badge: &'static str,
    pub no_shortcut: &'static str,
    pub sidebar_screens_short: &'static str,
    pub sidebar_off_short: &'static str,
    pub new_preset_btn: &'static str,
    pub new_from_current_title: &'static str,
    pub new_from_current_desc: &'static str,
    pub new_blank_title: &'static str,
    pub new_blank_desc: &'static str,

    pub preset_inline_label: &'static str,
    pub layout_prefix: &'static str,
    pub refresh_btn: &'static str,
    pub settings_btn: &'static str,
    pub canvas_hint: &'static str,
    pub zoom_fit_btn: &'static str,
    pub identify_btn: &'static str,
    pub empty_canvas_title: &'static str,
    pub empty_canvas_desc: &'static str,

    pub shelf_title: &'static str,
    pub shelf_hint: &'static str,
    pub shelf_empty_placeholder: &'static str,
    pub extend_btn: &'static str,
    pub cable_unplugged: &'static str,
    pub primary_badge: &'static str,
    pub make_primary_btn: &'static str,
    pub is_primary_btn: &'static str,

    pub inspector_subtitle: &'static str,
    pub mode_label: &'static str,
    pub mode_extend: &'static str,
    pub mode_clone_prefix: &'static str,
    pub mode_disabled: &'static str,
    pub resolution_label: &'static str,
    pub refresh_rate_label: &'static str,
    pub dpi_scale_label: &'static str,
    pub recommended_short: &'static str,
    pub orientation_label: &'static str,
    pub orientation_landscape: &'static str,
    pub orientation_portrait: &'static str,
    pub orientation_landscape_flipped: &'static str,
    pub orientation_portrait_flipped: &'static str,
    pub hdr_label: &'static str,
    pub hdr_unsupported: &'static str,

    pub preset_name_placeholder: &'static str,
    pub record_hotkey_placeholder: &'static str,
    pub recording_hotkey_prompt: &'static str,
    pub quick_cycle_label: &'static str,
    pub duplicate_btn: &'static str,
    pub export_preset_btn: &'static str,
    pub delete_btn: &'static str,
    pub apply_now_btn: &'static str,
    pub delete_key_label: &'static str,

    pub unsaved_changes: &'static str,
    pub saved_synced: &'static str,
    pub reset_btn: &'static str,
    pub test_screens_btn: &'static str,
    pub save_btn: &'static str,
    pub save_and_apply_btn: &'static str,

    // Onboarding
    pub onboarding_eyebrow: &'static str,
    pub onboarding_title: &'static str,
    pub onboarding_desc: &'static str,
    pub onboarding_cta_current: &'static str,
    pub onboarding_cta_blank: &'static str,
    pub onboarding_import_link: &'static str,

    // Settings popover
    pub settings_title: &'static str,
    pub settings_sec_appearance: &'static str,
    pub settings_language: &'static str,
    pub lang_auto: &'static str,
    pub theme_auto: &'static str,
    pub theme_dark: &'static str,
    pub theme_light: &'static str,
    pub settings_sec_behavior: &'static str,
    pub settings_autostart: &'static str,
    pub settings_notifications: &'static str,
    pub settings_cycle_hotkey: &'static str,
    pub settings_sec_backup: &'static str,
    pub settings_import_btn: &'static str,
    pub settings_export_btn: &'static str,
    pub settings_open_folder: &'static str,

    // Import / Hardware Remapping modal
    pub import_modal_title: &'static str,
    pub import_mode_merge: &'static str,
    pub import_mode_replace: &'static str,
    pub import_remap_title: &'static str,
    pub import_remap_keep_original: &'static str,
    pub import_confirm_btn: &'static str,
    pub cancel_btn: &'static str,

    // 15-second confirmation modal
    pub confirm_modal_title: &'static str,
    pub confirm_modal_tested_prefix: &'static str,
    pub confirm_modal_auto_revert: &'static str,
    pub confirm_modal_hint: &'static str,
    pub confirm_revert_btn: &'static str,
    pub confirm_keep_btn: &'static str,

    // Unsaved changes guard modal (close & preset switch)
    pub unsaved_close_badge: &'static str,
    pub unsaved_close_title: &'static str,
    pub unsaved_close_desc_prefix: &'static str,
    pub unsaved_close_desc_suffix: &'static str,
    pub unsaved_close_discard_btn: &'static str,
    pub unsaved_switch_title: &'static str,
    pub unsaved_switch_desc_suffix: &'static str,
    pub unsaved_switch_discard_btn: &'static str,

    // System Tray & Dynamic Island Overlays
    pub tray_individual_screens: &'static str,
    pub tray_quick_screens_header: &'static str,
    pub tray_save_current: &'static str,
    pub tray_open_editor: &'static str,
    pub tray_autostart: &'static str,
    pub tray_quit: &'static str,
    pub tray_off_tag: &'static str,
    pub undo_pill_title_prefix: &'static str,
    pub undo_pill_subtitle: &'static str,
    pub undo_pill_btn: &'static str,
}

pub const STRINGS_FR: Strings = Strings {
    app_name: "Quick Screen Switch",
    app_subtitle: "Windows 11 · GPUI",
    my_presets: "Mes Presets",
    active_badge: "ACTIF",
    cycle_badge: "Cycle",
    no_shortcut: "Aucun raccourci",
    sidebar_screens_short: "écrans",
    sidebar_off_short: "off",
    new_preset_btn: "+ Nouveau preset",
    new_from_current_title: "À partir de l'affichage actuel",
    new_from_current_desc: "Reprend la disposition Windows active",
    new_blank_title: "Preset vierge",
    new_blank_desc: "Canevas vide · écrans dans le tiroir",

    preset_inline_label: "Preset",
    layout_prefix: "Disposition — ",
    refresh_btn: "Rafraîchir",
    settings_btn: "Paramètres",
    canvas_hint: "Drag & Drop 360° ⇄ Tiroir · Clavier directionnel · Rotation reflétée",
    zoom_fit_btn: "Recadrer",
    identify_btn: "Identifier",
    empty_canvas_title: "Canevas vierge",
    empty_canvas_desc: "Glissez-déposez un écran depuis le tiroir inférieur (ou cliquez sur « + Étendre ») pour composer votre preset.",

    shelf_title: "En veille & débranchés",
    shelf_hint: "Glisser-déposer ⇄ canevas ou cliquer sur + Étendre",
    shelf_empty_placeholder: "Aucun écran en veille — glissez un écran actif ici pour couper son signal",
    extend_btn: "+ Étendre",
    cable_unplugged: "Câble débranché",
    primary_badge: "Principal",
    make_primary_btn: "Définir comme principal",
    is_primary_btn: "Écran Principal (0, 0)",

    inspector_subtitle: "Inspecteur · Écran",
    mode_label: "Mode",
    mode_extend: "Étendre",
    mode_clone_prefix: "Dupliquer : ",
    mode_disabled: "Signal coupé (Veille)",
    resolution_label: "Résolution",
    refresh_rate_label: "Fréquence",
    dpi_scale_label: "Échelle DPI",
    recommended_short: "Rec.",
    orientation_label: "Orientation",
    orientation_landscape: "Paysage (0°)",
    orientation_portrait: "Portrait (90°)",
    orientation_landscape_flipped: "Paysage inv. (180°)",
    orientation_portrait_flipped: "Portrait inv. (270°)",
    hdr_label: "HDR",
    hdr_unsupported: "HDR non supporté",

    preset_name_placeholder: "Nom du preset",
    record_hotkey_placeholder: "Raccourci...",
    recording_hotkey_prompt: "Appuyez sur vos touches...",
    quick_cycle_label: "Cycle rapide",
    duplicate_btn: "Dupliquer",
    export_preset_btn: "Exporter (.toml)",
    delete_btn: "Supprimer",
    apply_now_btn: "Appliquer",
    delete_key_label: "Suppr",

    unsaved_changes: "Modifications non enregistrées · config.toml",
    saved_synced: "Synchronisé · config.toml",
    reset_btn: "Réinitialiser",
    test_screens_btn: "Tester sur mes écrans",
    save_btn: "Enregistrer",
    save_and_apply_btn: "Enregistrer & Appliquer",

    onboarding_eyebrow: "Premier lancement · Topologie Windows détectée",
    onboarding_title: "Aucun preset enregistré",
    onboarding_desc: "Voici vos écrans actuellement détectés via EDID. Enregistrez cette disposition en un clic ou partez d'un canevas vierge.",
    onboarding_cta_current: "Créer mon premier preset à partir de mon affichage actuel",
    onboarding_cta_blank: "Commencer avec un preset vierge",
    onboarding_import_link: "Ou importer une configuration existante (.toml)",

    settings_title: "Paramètres",
    settings_sec_appearance: "1. Apparence & Langue",
    settings_language: "Langue",
    lang_auto: "Système (Auto)",
    theme_auto: "Auto",
    theme_dark: "Sombre",
    theme_light: "Clair",
    settings_sec_behavior: "2. Comportement & Arrière-plan",
    settings_autostart: "Lancer au démarrage",
    settings_notifications: "Bandeau de secours (8s)",
    settings_cycle_hotkey: "Cycle favoris",
    settings_sec_backup: "3. Sauvegarde & Données",
    settings_import_btn: "Importer .toml",
    settings_export_btn: "Exporter .toml",
    settings_open_folder: "Ouvrir %APPDATA%\\quick-screen-switch",

    import_modal_title: "Importer une configuration (.toml)",
    import_mode_merge: "Fusionner avec mes presets",
    import_mode_replace: "Remplacer toute ma configuration",
    import_remap_title: "Ré-association matérielle des écrans",
    import_remap_keep_original: "Conserver l'identifiant d'origine",
    import_confirm_btn: "Importer",
    cancel_btn: "Annuler",

    confirm_modal_title: "Conserver cette configuration ?",
    confirm_modal_tested_prefix: "Configuration testée : ",
    confirm_modal_auto_revert: "Retour automatique à l'affichage précédent",
    confirm_modal_hint: "Si l'affichage reste noir, n'appuyez sur rien : topologie, fréquences, HDR, échelle DPI et orientation seront rétablis à 0 s.",
    confirm_revert_btn: "Rétablir (Échap)",
    confirm_keep_btn: "Conserver (Entrée)",

    unsaved_close_badge: "Non enregistré",
    unsaved_close_title: "Quitter avec des modifications ?",
    unsaved_close_desc_prefix: "Souhaitez-vous enregistrer vos changements dans ",
    unsaved_close_desc_suffix: " avant de fermer ?",
    unsaved_close_discard_btn: "Quitter sans enregistrer",
    unsaved_switch_title: "Changer de preset ?",
    unsaved_switch_desc_suffix: " avant de continuer ?",
    unsaved_switch_discard_btn: "Continuer sans enregistrer",

    tray_individual_screens: "Écrans individuels",
    tray_quick_screens_header: "Écrans rapides (EDID)",
    tray_save_current: "Enregistrer l'affichage actuel...",
    tray_open_editor: "Ouvrir l'éditeur de presets...",
    tray_autostart: "Lancer au démarrage de Windows",
    tray_quit: "Quitter",
    tray_off_tag: "Coupé",
    undo_pill_title_prefix: "Écran principal → ",
    undo_pill_subtitle: "Bascule depuis le System Tray",
    undo_pill_btn: "Annuler",
};

pub const STRINGS_EN: Strings = Strings {
    app_name: "Quick Screen Switch",
    app_subtitle: "Windows 11 · GPUI",
    my_presets: "My Presets",
    active_badge: "ACTIVE",
    cycle_badge: "Cycle",
    no_shortcut: "No shortcut",
    sidebar_screens_short: "screens",
    sidebar_off_short: "off",
    new_preset_btn: "+ New preset",
    new_from_current_title: "From current display",
    new_from_current_desc: "Captures the active Windows layout",
    new_blank_title: "Blank preset",
    new_blank_desc: "Empty canvas · displays in standby shelf",

    preset_inline_label: "Preset",
    layout_prefix: "Layout — ",
    refresh_btn: "Refresh",
    settings_btn: "Settings",
    canvas_hint: "360° Drag & Drop ⇄ Shelf · Arrow keys nudge · Live rotation",
    zoom_fit_btn: "Zoom Fit",
    identify_btn: "Identify",
    empty_canvas_title: "Blank canvas",
    empty_canvas_desc: "Drag & drop a display from the bottom shelf (or click \"+ Extend\") to compose your preset.",

    shelf_title: "Standby & unplugged",
    shelf_hint: "Drag & drop ⇄ canvas or click + Extend",
    shelf_empty_placeholder: "No display in standby — drag an active display here to disconnect",
    extend_btn: "+ Extend",
    cable_unplugged: "Cable unplugged",
    primary_badge: "Primary",
    make_primary_btn: "Set as primary",
    is_primary_btn: "Primary Display (0, 0)",

    inspector_subtitle: "Inspector · Display",
    mode_label: "Mode",
    mode_extend: "Extend",
    mode_clone_prefix: "Duplicate: ",
    mode_disabled: "Disconnect (Standby)",
    resolution_label: "Resolution",
    refresh_rate_label: "Refresh rate",
    dpi_scale_label: "DPI Scale",
    recommended_short: "Rec.",
    orientation_label: "Orientation",
    orientation_landscape: "Landscape (0°)",
    orientation_portrait: "Portrait (90°)",
    orientation_landscape_flipped: "Landscape flipped (180°)",
    orientation_portrait_flipped: "Portrait flipped (270°)",
    hdr_label: "HDR",
    hdr_unsupported: "HDR unsupported",

    preset_name_placeholder: "Preset name",
    record_hotkey_placeholder: "Shortcut...",
    recording_hotkey_prompt: "Press key combo...",
    quick_cycle_label: "Quick cycle",
    duplicate_btn: "Duplicate",
    export_preset_btn: "Export (.toml)",
    delete_btn: "Delete",
    apply_now_btn: "Apply",
    delete_key_label: "Del",

    unsaved_changes: "Unsaved changes · config.toml",
    saved_synced: "Synced · config.toml",
    reset_btn: "Reset",
    test_screens_btn: "Test on my screens",
    save_btn: "Save",
    save_and_apply_btn: "Save & Apply",

    onboarding_eyebrow: "First launch · Windows topology detected",
    onboarding_title: "No saved presets yet",
    onboarding_desc: "Here are your displays currently detected via EDID. Save this layout in one click or start from a blank canvas.",
    onboarding_cta_current: "Create my first preset from current display",
    onboarding_cta_blank: "Start with a blank preset",
    onboarding_import_link: "Or import an existing configuration (.toml)",

    settings_title: "Settings",
    settings_sec_appearance: "1. Appearance & Language",
    settings_language: "Language",
    lang_auto: "System (Auto)",
    theme_auto: "Auto",
    theme_dark: "Dark",
    theme_light: "Light",
    settings_sec_behavior: "2. Behavior & Background",
    settings_autostart: "Launch at Windows startup",
    settings_notifications: "Safety Undo pill (8s)",
    settings_cycle_hotkey: "Cycle favorites",
    settings_sec_backup: "3. Backup & Data",
    settings_import_btn: "Import .toml",
    settings_export_btn: "Export .toml",
    settings_open_folder: "Open %APPDATA%\\quick-screen-switch",

    import_modal_title: "Import configuration (.toml)",
    import_mode_merge: "Merge with my presets",
    import_mode_replace: "Replace entire configuration",
    import_remap_title: "Hardware display remapping",
    import_remap_keep_original: "Keep original hardware ID",
    import_confirm_btn: "Import",
    cancel_btn: "Cancel",

    confirm_modal_title: "Keep these display settings?",
    confirm_modal_tested_prefix: "Tested configuration: ",
    confirm_modal_auto_revert: "Automatic revert to previous display",
    confirm_modal_hint: "If your screen is black, do not press anything: topology, refresh rates, HDR, DPI scale, and orientation will revert at 0 s.",
    confirm_revert_btn: "Revert (Esc)",
    confirm_keep_btn: "Keep changes (Enter)",

    unsaved_close_badge: "Unsaved",
    unsaved_close_title: "Quit with unsaved changes?",
    unsaved_close_desc_prefix: "Would you like to save your changes to ",
    unsaved_close_desc_suffix: " before closing?",
    unsaved_close_discard_btn: "Quit without saving",
    unsaved_switch_title: "Switch preset?",
    unsaved_switch_desc_suffix: " before continuing?",
    unsaved_switch_discard_btn: "Continue without saving",

    tray_individual_screens: "Individual displays",
    tray_quick_screens_header: "Quick displays (EDID)",
    tray_save_current: "Save current display as preset...",
    tray_open_editor: "Open preset editor...",
    tray_autostart: "Launch at Windows startup",
    tray_quit: "Quit",
    tray_off_tag: "Off",
    undo_pill_title_prefix: "Primary display → ",
    undo_pill_subtitle: "Switched from System Tray",
    undo_pill_btn: "Undo",
};
