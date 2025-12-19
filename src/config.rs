//! Configuration parsing for sfx.toml
//!
//! Handles the FloatOrRange type that allows values like:
//! - `0.9` (constant)
//! - `"0.90~0.95"` (random range)
//!
//! Sound definitions support two formats:
//! - Simple: `tick = "tick.wav"`
//! - Full: `pulse_whisper = { file = "pulse-whisper.wav", volume = 0.9, pitch = "0.98~1.02" }`
//!
//! Profile event mappings support:
//! - Simple: `clipboard_copy = "tick"`
//! - Override: `yank = { sound = "tick_deep", pitch = "0.9~1.1" }`

use anyhow::{Context, Result};
use rand::Rng;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::path::PathBuf;

/// Path to sfx.toml - the single source of truth for sound configuration
pub fn sfx_toml_path() -> PathBuf {
    dirs::home_dir()
        .expect("HOME not set")
        .join("Workspace/sfx.toml")
}

/// Path to rules.toml - window class aliases for semantic navigation
pub fn rules_toml_path() -> PathBuf {
    dirs::home_dir()
        .expect("HOME not set")
        .join("Workspace/rules.toml")
}

/// Profile cache path - persists active profile across sessions
/// MUST match rofi-sfx's profile-cache path
pub fn profile_cache_path() -> PathBuf {
    dirs::home_dir()
        .expect("HOME not set")
        .join(".cache/sfx-profile")
}

/// Socket path for daemon IPC
pub fn socket_path() -> PathBuf {
    std::env::var("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/run/user/1000"))
        .join("moo.sock")
}

// ═══════════════════════════════════════════════════════════════════════════════
// FloatOrRange - allows float values to be constant or sampled from a range
// ═══════════════════════════════════════════════════════════════════════════════

/// A value that can be either a constant float or a range to sample from.
///
/// In TOML:
/// - Constant: `volume = 0.9`
/// - Range: `pitch = "0.98~1.02"`
#[derive(Debug, Clone)]
pub enum FloatOrRange {
    Constant(f32),
    Range { min: f32, max: f32 },
}

impl FloatOrRange {
    /// Sample a value - returns constant or random within range
    pub fn sample(&self) -> f32 {
        match self {
            FloatOrRange::Constant(v) => *v,
            FloatOrRange::Range { min, max } => {
                let mut rng = rand::thread_rng();
                rng.gen_range(*min..=*max)
            }
        }
    }
}

impl Default for FloatOrRange {
    fn default() -> Self {
        FloatOrRange::Constant(1.0)
    }
}

impl<'de> Deserialize<'de> for FloatOrRange {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        use serde::de::Error;

        // Try to deserialize as either a number or string
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum FloatOrString {
            Float(f32),
            String(String),
        }

        match FloatOrString::deserialize(deserializer)? {
            FloatOrString::Float(v) => Ok(FloatOrRange::Constant(v)),
            FloatOrString::String(s) => {
                // Parse range format: "0.90~0.95"
                if let Some((min_str, max_str)) = s.split_once('~') {
                    let min = min_str
                        .trim()
                        .parse::<f32>()
                        .map_err(|e| D::Error::custom(format!("invalid min in range: {}", e)))?;
                    let max = max_str
                        .trim()
                        .parse::<f32>()
                        .map_err(|e| D::Error::custom(format!("invalid max in range: {}", e)))?;
                    Ok(FloatOrRange::Range { min, max })
                } else {
                    // Try parsing as plain float string
                    let v = s
                        .parse::<f32>()
                        .map_err(|e| D::Error::custom(format!("invalid float: {}", e)))?;
                    Ok(FloatOrRange::Constant(v))
                }
            }
        }
    }
}

impl Serialize for FloatOrRange {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            // Serialize constant as plain float
            FloatOrRange::Constant(v) => serializer.serialize_f32(*v),
            // Serialize range as "min~max" string
            FloatOrRange::Range { min, max } => {
                let range_str = format!("{}~{}", min, max);
                serializer.serialize_str(&range_str)
            }
        }
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// Sound Definitions
// ═══════════════════════════════════════════════════════════════════════════════

/// A sound definition with optional audio properties.
///
/// In TOML:
/// - Simple: `tick = "tick.wav"`
/// - Full: `pulse_whisper = { file = "pulse-whisper.wav", volume = 0.9, pitch = "0.98~1.02" }`
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum SoundDef {
    Simple(String),
    Full {
        file: String,
        #[serde(default)]
        volume: Option<FloatOrRange>,
        #[serde(default)]
        pitch: Option<FloatOrRange>,
        /// Low-pass filter cutoff frequency (Hz)
        #[serde(default)]
        lpf: Option<f32>,
        /// High-pass filter cutoff frequency (Hz)
        #[serde(default)]
        hpf: Option<f32>,
    },
}

impl SoundDef {
    pub fn file(&self) -> &str {
        match self {
            SoundDef::Simple(f) => f,
            SoundDef::Full { file, .. } => file,
        }
    }

    pub fn volume(&self) -> Option<&FloatOrRange> {
        match self {
            SoundDef::Simple(_) => None,
            SoundDef::Full { volume, .. } => volume.as_ref(),
        }
    }

    pub fn pitch(&self) -> Option<&FloatOrRange> {
        match self {
            SoundDef::Simple(_) => None,
            SoundDef::Full { pitch, .. } => pitch.as_ref(),
        }
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// Event Mappings
// ═══════════════════════════════════════════════════════════════════════════════

/// An event mapping in a profile - references a sound with optional overrides.
///
/// In TOML:
/// - Simple: `clipboard_copy = "tick"`
/// - Override: `yank = { sound = "tick_deep", pitch = "0.9~1.1" }`
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum EventMapping {
    Simple(String),
    Override {
        sound: String,
        #[serde(default)]
        volume: Option<FloatOrRange>,
        #[serde(default)]
        pitch: Option<FloatOrRange>,
        #[serde(default)]
        lpf: Option<f32>,
        #[serde(default)]
        hpf: Option<f32>,
    },
}

impl EventMapping {
    pub fn sound_name(&self) -> &str {
        match self {
            EventMapping::Simple(s) => s,
            EventMapping::Override { sound, .. } => sound,
        }
    }

    pub fn volume(&self) -> Option<&FloatOrRange> {
        match self {
            EventMapping::Simple(_) => None,
            EventMapping::Override { volume, .. } => volume.as_ref(),
        }
    }

    pub fn pitch(&self) -> Option<&FloatOrRange> {
        match self {
            EventMapping::Simple(_) => None,
            EventMapping::Override { pitch, .. } => pitch.as_ref(),
        }
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// Rules System - Semantic Workspace Navigation
// ═══════════════════════════════════════════════════════════════════════════════
//
// Enables different sound triggers based on:
// - Workspace population (empty vs populated)
// - Window classes present on workspace
//
// Class aliases are defined in rules.toml, rules are defined in sfx.toml [rules]

/// Rules configuration from rules.toml - window class aliases
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct RulesConfig {
    #[serde(default)]
    pub meta: RulesMeta,
    /// Class set aliases: name -> list of window class patterns
    #[serde(default)]
    pub classes: HashMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct RulesMeta {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
}

impl RulesConfig {
    /// Load rules from rules.toml
    pub fn load() -> Result<Self> {
        let path = rules_toml_path();
        if !path.exists() {
            tracing::debug!("rules.toml not found, using empty rules");
            return Ok(Self::default());
        }
        let content = std::fs::read_to_string(&path)
            .with_context(|| format!("Failed to read {}", path.display()))?;
        let config: RulesConfig = toml::from_str(&content)
            .with_context(|| format!("Failed to parse {}", path.display()))?;
        Ok(config)
    }

    /// Check if a window class matches any alias
    ///
    /// Returns the alias name if matched, None otherwise.
    /// Matching is case-insensitive and supports substring matching.
    pub fn match_class(&self, wm_class: &str) -> Option<&str> {
        let wm_class_lower = wm_class.to_lowercase();
        for (alias, patterns) in &self.classes {
            for pattern in patterns {
                if wm_class_lower.contains(&pattern.to_lowercase()) {
                    return Some(alias);
                }
            }
        }
        None
    }

    /// Get all classes that match a given alias
    pub fn get_alias(&self, alias: &str) -> Option<&Vec<String>> {
        self.classes.get(alias)
    }
}

/// Workspace rules from sfx.toml [rules.workspace] section
///
/// Defines sound triggers for workspace navigation based on:
/// - Empty/populated/obscured state
/// - Window classes present
///
/// State priority: empty > obscured > class_match > populated
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct WorkspaceRules {
    /// Sound when switching to an empty workspace (no windows)
    #[serde(default)]
    pub to_empty: Option<EventMapping>,
    /// Sound when switching to an obscured workspace (has windows but all minimized)
    /// This creates the "fog" effect - windows exist but aren't visible
    #[serde(default)]
    pub to_obscured: Option<EventMapping>,
    /// Sound when switching to a populated workspace (default)
    #[serde(default)]
    pub to_populated: Option<EventMapping>,
    /// Class-specific sounds (alias -> sound mapping)
    #[serde(default, rename = "class")]
    pub class_rules: HashMap<String, EventMapping>,
}

/// Window focus rules from sfx.toml [rules.window_focus] section
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct WindowFocusRules {
    /// Default sound for window focus
    #[serde(default)]
    pub default: Option<EventMapping>,
    /// Class-specific focus sounds
    #[serde(default, rename = "class")]
    pub class_rules: HashMap<String, EventMapping>,
}

/// Top-level rules section in sfx.toml
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Rules {
    #[serde(default)]
    pub workspace: WorkspaceRules,
    #[serde(default)]
    pub window_focus: WindowFocusRules,
}

/// Result of matching workspace rules - determines which event to fire
#[derive(Debug, Clone)]
pub enum WorkspaceEvent {
    /// Standard workspace_switch event (no special rules matched)
    Default,
    /// Switching to empty workspace (no windows)
    Empty,
    /// Switching to obscured workspace (has windows but all minimized - the fog)
    Obscured,
    /// Switching to populated workspace (no class match)
    Populated,
    /// Switching to workspace with matched class (alias name)
    ClassMatch(String),
}

/// Result of matching window focus rules
#[derive(Debug, Clone)]
pub enum WindowFocusEvent {
    /// Standard window_focus event
    Default,
    /// Class-specific focus (alias name)
    ClassMatch(String),
}

// ═══════════════════════════════════════════════════════════════════════════════
// Top-level Config
// ═══════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Deserialize, Serialize)]
pub struct Meta {
    pub default_profile: String,
    pub sounds_dir: PathBuf,
    /// Dedupe window in milliseconds - suppress same sound within this window
    /// Default: 50ms. Set to 0 to disable.
    #[serde(default = "default_dedupe_window")]
    pub dedupe_window_ms: u64,
}

fn default_dedupe_window() -> u64 {
    50
}

#[derive(Debug, Deserialize, Serialize)]
pub struct KittyConfig {
    pub bell: String,
    #[serde(default)]
    pub visual_bell_duration: f32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Config {
    pub meta: Meta,
    pub sounds: HashMap<String, SoundDef>,
    #[serde(default)]
    pub kitty: Option<KittyConfig>,
    pub profiles: HashMap<String, HashMap<String, EventMapping>>,
    /// Semantic navigation rules (workspace/window_focus)
    #[serde(default)]
    pub rules: Rules,
}

impl Config {
    /// Load config from sfx.toml
    pub fn load() -> Result<Self> {
        let path = sfx_toml_path();
        let content = std::fs::read_to_string(&path)
            .with_context(|| format!("Failed to read {}", path.display()))?;
        let config: Config = toml::from_str(&content)
            .with_context(|| format!("Failed to parse {}", path.display()))?;
        Ok(config)
    }

    /// Get the current profile name (from cache or default)
    pub fn current_profile_name(&self) -> String {
        let cache_path = profile_cache_path();
        if cache_path.exists() {
            if let Ok(name) = std::fs::read_to_string(&cache_path) {
                let name = name.trim().to_string();
                if self.profiles.contains_key(&name) {
                    return name;
                }
            }
        }
        self.meta.default_profile.clone()
    }

    /// Get the current profile's event mappings
    pub fn current_profile(&self) -> Option<&HashMap<String, EventMapping>> {
        let name = self.current_profile_name();
        self.profiles.get(&name)
    }

    /// Set the active profile (writes to cache)
    pub fn set_profile(&self, name: &str) -> Result<()> {
        if !self.profiles.contains_key(name) {
            anyhow::bail!("Unknown profile: {}", name);
        }
        let cache_path = profile_cache_path();
        if let Some(parent) = cache_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&cache_path, name)?;
        Ok(())
    }

    /// List all profile names
    pub fn profile_names(&self) -> Vec<&str> {
        self.profiles.keys().map(|s| s.as_str()).collect()
    }

    /// List all sound names
    pub fn sound_names(&self) -> Vec<&str> {
        self.sounds.keys().map(|s| s.as_str()).collect()
    }

    /// Resolve full path to a sound file
    pub fn sound_path(&self, sound_name: &str) -> Option<PathBuf> {
        self.sounds
            .get(sound_name)
            .map(|def| self.meta.sounds_dir.join(def.file()))
    }

    /// Resolve workspace event based on rules
    ///
    /// Given workspace state, determines which event to fire.
    ///
    /// # Arguments
    /// * `window_classes` - Classes of visible (non-minimized) windows on workspace
    /// * `all_minimized` - True if workspace has windows but they're all minimized (the fog)
    /// * `rules_config` - Class alias definitions
    ///
    /// Priority: empty > obscured > class_match > populated > default
    pub fn resolve_workspace_event(
        &self,
        window_classes: &[String],
        all_minimized: bool,
        rules_config: &RulesConfig,
    ) -> (WorkspaceEvent, Option<&EventMapping>) {
        let rules = &self.rules.workspace;

        // Check if workspace is empty (no windows at all)
        if window_classes.is_empty() && !all_minimized {
            if let Some(ref mapping) = rules.to_empty {
                return (WorkspaceEvent::Empty, Some(mapping));
            }
        }

        // Check if workspace is obscured (has windows but all minimized - the fog)
        if all_minimized {
            if let Some(ref mapping) = rules.to_obscured {
                return (WorkspaceEvent::Obscured, Some(mapping));
            }
        }

        // Check for class-specific matches (first match wins)
        for wm_class in window_classes {
            if let Some(alias) = rules_config.match_class(wm_class) {
                if let Some(mapping) = rules.class_rules.get(alias) {
                    return (WorkspaceEvent::ClassMatch(alias.to_string()), Some(mapping));
                }
            }
        }

        // Populated workspace (has visible windows but no class match)
        if !window_classes.is_empty() {
            if let Some(ref mapping) = rules.to_populated {
                return (WorkspaceEvent::Populated, Some(mapping));
            }
        }

        // No rules matched - fire default event
        (WorkspaceEvent::Default, None)
    }

    /// Resolve window focus event based on rules
    ///
    /// Given the focused window's class, determines which event to fire.
    pub fn resolve_window_focus_event(
        &self,
        wm_class: Option<&str>,
        rules_config: &RulesConfig,
    ) -> (WindowFocusEvent, Option<&EventMapping>) {
        let rules = &self.rules.window_focus;

        // Check for class-specific match
        if let Some(class) = wm_class {
            if let Some(alias) = rules_config.match_class(class) {
                if let Some(mapping) = rules.class_rules.get(alias) {
                    return (WindowFocusEvent::ClassMatch(alias.to_string()), Some(mapping));
                }
            }
        }

        // Use default if set
        if let Some(ref mapping) = rules.default {
            return (WindowFocusEvent::Default, Some(mapping));
        }

        // No rules matched
        (WindowFocusEvent::Default, None)
    }

    /// Check if semantic rules are enabled (any rule is defined)
    pub fn has_semantic_rules(&self) -> bool {
        self.rules.workspace.to_empty.is_some()
            || self.rules.workspace.to_obscured.is_some()
            || self.rules.workspace.to_populated.is_some()
            || !self.rules.workspace.class_rules.is_empty()
            || self.rules.window_focus.default.is_some()
            || !self.rules.window_focus.class_rules.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_float_or_range_constant() {
        let for_: FloatOrRange = toml::from_str("0.9").unwrap();
        assert!(matches!(for_, FloatOrRange::Constant(v) if (v - 0.9).abs() < 0.001));
    }

    #[test]
    fn test_float_or_range_range() {
        let for_: FloatOrRange = toml::from_str("\"0.90~0.95\"").unwrap();
        if let FloatOrRange::Range { min, max } = for_ {
            assert!((min - 0.90).abs() < 0.001);
            assert!((max - 0.95).abs() < 0.001);
        } else {
            panic!("Expected Range");
        }
    }
}
