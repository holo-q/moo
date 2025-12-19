//! Audio playback via rodio
//!
//! Sounds are preloaded into memory at startup to eliminate disk I/O latency.
//! Target: sound playback begins within one frame at 180Hz (~5.5ms).
//!
//! Architecture:
//! - SoundBank holds decoded audio data in memory
//! - PlaybackParams captures per-play variations (sampled from ranges)
//! - AudioEngine manages the rodio output stream

use anyhow::{Context, Result};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

use crate::config::{Config, EventMapping, FloatOrRange, SoundDef};

// ═══════════════════════════════════════════════════════════════════════════════
// Sound Data - preloaded audio bytes in memory
// ═══════════════════════════════════════════════════════════════════════════════

/// Preloaded sound data with its base audio properties
#[derive(Clone)]
pub struct SoundData {
    /// Raw audio bytes (WAV format)
    pub bytes: Arc<Vec<u8>>,
    /// Base volume from sound definition
    pub volume: Option<FloatOrRange>,
    /// Base pitch from sound definition
    pub pitch: Option<FloatOrRange>,
    /// Low-pass filter cutoff (Hz)
    #[allow(dead_code)]
    pub lpf: Option<f32>,
    /// High-pass filter cutoff (Hz)
    #[allow(dead_code)]
    pub hpf: Option<f32>,
}

impl SoundData {
    /// Load a sound file into memory
    pub fn load(path: &Path, def: &SoundDef) -> Result<Self> {
        let bytes = std::fs::read(path)
            .with_context(|| format!("Failed to read sound file: {}", path.display()))?;

        Ok(SoundData {
            bytes: Arc::new(bytes),
            volume: def.volume().cloned(),
            pitch: def.pitch().cloned(),
            lpf: match def {
                SoundDef::Full { lpf, .. } => *lpf,
                _ => None,
            },
            hpf: match def {
                SoundDef::Full { hpf, .. } => *hpf,
                _ => None,
            },
        })
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// Sound Bank - collection of preloaded sounds
// ═══════════════════════════════════════════════════════════════════════════════

/// Collection of preloaded sounds, indexed by name
#[derive(Default)]
pub struct SoundBank {
    sounds: HashMap<String, SoundData>,
}

impl SoundBank {
    /// Load all sounds defined in config
    pub fn load(config: &Config) -> Result<Self> {
        let mut sounds = HashMap::new();
        let mut loaded = 0;
        let mut failed = 0;

        for (name, def) in &config.sounds {
            let path = config.meta.sounds_dir.join(def.file());
            match SoundData::load(&path, def) {
                Ok(data) => {
                    let size_kb = data.bytes.len() / 1024;
                    debug!(sound = %name, file = %def.file(), size_kb, "Loaded sound");
                    sounds.insert(name.clone(), data);
                    loaded += 1;
                }
                Err(e) => {
                    warn!(sound = %name, error = %e, "Failed to load sound");
                    failed += 1;
                }
            }
        }

        info!(loaded, failed, "Sound bank ready");
        Ok(SoundBank { sounds })
    }

    /// Get a sound by name
    pub fn get(&self, name: &str) -> Option<&SoundData> {
        self.sounds.get(name)
    }

    /// List all sound names
    pub fn names(&self) -> Vec<&str> {
        self.sounds.keys().map(|s| s.as_str()).collect()
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// Playback Parameters - resolved values for a single play
// ═══════════════════════════════════════════════════════════════════════════════

/// Parameters for a single sound playback, with all ranges sampled
#[derive(Debug, Clone)]
pub struct PlaybackParams {
    pub volume: f32,
    pub speed: f32, // pitch is implemented via playback speed
}

impl Default for PlaybackParams {
    fn default() -> Self {
        PlaybackParams {
            volume: 1.0,
            speed: 1.0,
        }
    }
}

impl PlaybackParams {
    /// Resolve playback params from sound definition and optional event override
    pub fn resolve(sound: &SoundData, event_mapping: Option<&EventMapping>) -> Self {
        // Priority: event override > sound definition > default
        let volume = event_mapping
            .and_then(|m| m.volume())
            .or(sound.volume.as_ref())
            .map(|v| v.sample())
            .unwrap_or(1.0);

        let speed = event_mapping
            .and_then(|m| m.pitch())
            .or(sound.pitch.as_ref())
            .map(|v| v.sample())
            .unwrap_or(1.0);

        PlaybackParams { volume, speed }
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// Audio Engine - rodio output management
// ═══════════════════════════════════════════════════════════════════════════════

/// Audio engine managing rodio output stream
///
/// Keeps the output stream alive for the lifetime of the daemon.
/// Sound playback is fire-and-forget via detached sinks.
pub struct AudioEngine {
    _stream: OutputStream,
    handle: OutputStreamHandle,
}

impl AudioEngine {
    /// Initialize the audio engine
    pub fn new() -> Result<Self> {
        let (stream, handle) = OutputStream::try_default()
            .context("Failed to open audio output - check PipeWire/PulseAudio")?;

        info!("Audio engine initialized");
        Ok(AudioEngine {
            _stream: stream,
            handle,
        })
    }

    /// Play a sound with the given parameters
    ///
    /// This is fire-and-forget - playback continues in the background.
    /// Target latency: <3ms from call to audio output.
    pub fn play(&self, sound: &SoundData, params: &PlaybackParams) -> Result<()> {
        // Create decoder from in-memory bytes
        let cursor = Cursor::new(sound.bytes.as_ref().clone());
        let source = Decoder::new(BufReader::new(cursor))
            .context("Failed to decode sound")?;

        // Apply volume and speed (pitch)
        let source = source
            .amplify(params.volume)
            .speed(params.speed);

        // Create sink and play
        let sink = Sink::try_new(&self.handle)
            .context("Failed to create audio sink")?;
        sink.append(source);
        sink.detach(); // Fire and forget

        Ok(())
    }

    /// Play a sound file directly (for preview/debugging)
    pub fn play_file(&self, path: &Path) -> Result<()> {
        let file = File::open(path)
            .with_context(|| format!("Failed to open: {}", path.display()))?;
        let source = Decoder::new(BufReader::new(file))
            .context("Failed to decode sound file")?;

        let sink = Sink::try_new(&self.handle)
            .context("Failed to create audio sink")?;
        sink.append(source);
        sink.detach();

        Ok(())
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// High-level API - event-based playback
// ═══════════════════════════════════════════════════════════════════════════════

/// Unified sound system combining bank, config, and engine
pub struct SoundSystem {
    pub config: Config,
    pub bank: SoundBank,
    pub engine: AudioEngine,
    /// Track recent sound plays for deduplication
    /// Key: sound name, Value: last play time
    recent_sounds: HashMap<String, Instant>,
}

impl SoundSystem {
    /// Initialize the complete sound system
    pub fn new() -> Result<Self> {
        let config = Config::load()?;
        let bank = SoundBank::load(&config)?;
        let engine = AudioEngine::new()?;

        let profile = config.current_profile_name();
        let dedupe_ms = config.meta.dedupe_window_ms;
        info!(profile = %profile, dedupe_ms, "Sound system ready");

        Ok(SoundSystem {
            config,
            bank,
            engine,
            recent_sounds: HashMap::new(),
        })
    }

    /// Reload configuration (called on SIGHUP or profile switch)
    pub fn reload(&mut self) -> Result<()> {
        info!("Reloading sound system configuration");
        self.config = Config::load()?;
        self.bank = SoundBank::load(&self.config)?;
        let profile = self.config.current_profile_name();
        info!(profile = %profile, "Configuration reloaded");
        Ok(())
    }

    /// Trigger an event - plays the mapped sound for the current profile
    ///
    /// Returns Ok(true) if sound played, Ok(false) if skipped (unmapped or deduped)
    pub fn trigger(&mut self, event: &str) -> Result<bool> {
        let profile = match self.config.current_profile() {
            Some(p) => p,
            None => {
                warn!("No current profile configured");
                return Ok(false);
            }
        };

        let mapping = match profile.get(event) {
            Some(m) => m,
            None => {
                // Check if user sent a sound name instead of an event name
                if self.bank.get(event).is_some() {
                    warn!(
                        event = %event,
                        "Event not mapped - but '{}' is a sound name. Use: moo raw {}",
                        event, event
                    );
                } else {
                    debug!(event = %event, "Event not mapped in current profile");
                }
                return Ok(false);
            }
        };

        let sound_name = mapping.sound_name();

        // Sound-level deduplication: suppress if same sound played within window
        let dedupe_ms = self.config.meta.dedupe_window_ms;
        if dedupe_ms > 0 {
            let now = Instant::now();
            if let Some(last_played) = self.recent_sounds.get(sound_name) {
                if last_played.elapsed() < Duration::from_millis(dedupe_ms) {
                    debug!(event = %event, sound = %sound_name, "Suppressed (dedupe)");
                    return Ok(false);
                }
            }
            self.recent_sounds.insert(sound_name.to_string(), now);
        }

        let sound = match self.bank.get(sound_name) {
            Some(s) => s,
            None => {
                warn!(event = %event, sound = %sound_name, "Sound not found in bank");
                return Ok(false);
            }
        };

        let params = PlaybackParams::resolve(sound, Some(mapping));
        debug!(event = %event, sound = %sound_name, volume = %params.volume, speed = %params.speed, "Playing");
        self.engine.play(sound, &params)?;

        Ok(true)
    }

    /// Play a sound directly by name (bypasses profile mapping)
    pub fn play_sound(&self, sound_name: &str) -> Result<bool> {
        let sound = match self.bank.get(sound_name) {
            Some(s) => s,
            None => {
                warn!(sound = %sound_name, "Sound not found");
                return Ok(false);
            }
        };

        let params = PlaybackParams::resolve(sound, None);
        debug!(sound = %sound_name, volume = %params.volume, speed = %params.speed, "Playing raw");
        self.engine.play(sound, &params)?;

        Ok(true)
    }

    /// Preview a sound by name using pw-play (synchronous, for CLI)
    pub fn preview_sound(&self, sound_name: &str) -> Result<()> {
        let path = self.config.sound_path(sound_name)
            .ok_or_else(|| anyhow::anyhow!("Unknown sound: {}", sound_name))?;

        // Use pw-play for preview (synchronous, user can hear it complete)
        let status = std::process::Command::new("pw-play")
            .arg(&path)
            .status()
            .context("Failed to run pw-play")?;

        if !status.success() {
            anyhow::bail!("pw-play failed");
        }
        Ok(())
    }
}
