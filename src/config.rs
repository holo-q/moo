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
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;
use std::path::PathBuf;

/// Path to sfx.toml - the single source of truth for sound configuration
pub fn sfx_toml_path() -> PathBuf {
    dirs::home_dir()
        .expect("HOME not set")
        .join("Workspace/sfx.toml")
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

// ═══════════════════════════════════════════════════════════════════════════════
// Sound Definitions
// ═══════════════════════════════════════════════════════════════════════════════

/// A sound definition with optional audio properties.
///
/// In TOML:
/// - Simple: `tick = "tick.wav"`
/// - Full: `pulse_whisper = { file = "pulse-whisper.wav", volume = 0.9, pitch = "0.98~1.02" }`
#[derive(Debug, Clone, Deserialize)]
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
#[derive(Debug, Clone, Deserialize)]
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
// Top-level Config
// ═══════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Deserialize)]
pub struct Meta {
    pub default_profile: String,
    pub sounds_dir: PathBuf,
}

#[derive(Debug, Deserialize)]
pub struct KittyConfig {
    pub bell: String,
    #[serde(default)]
    pub visual_bell_duration: f32,
}

#[derive(Debug, Deserialize)]
pub struct Config {
    pub meta: Meta,
    pub sounds: HashMap<String, SoundDef>,
    #[serde(default)]
    pub kitty: Option<KittyConfig>,
    pub profiles: HashMap<String, HashMap<String, EventMapping>>,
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
