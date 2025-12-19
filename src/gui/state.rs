//! GUI state management layer
//!
//! Wraps the Config struct with change tracking and provides methods for UI updates.
//! The state is shared across GTK widgets using `Rc<RefCell<GuiState>>`.
//!
//! Key responsibilities:
//! - Track whether config has been modified
//! - Provide methods for querying and updating config
//! - Handle save/reload operations
//! - Send reload messages to daemon after save

use anyhow::{Context, Result};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::client;
use crate::config::{sfx_toml_path, Config, EventMapping, SoundDef};

/// Shared state pattern for GTK widgets
pub type SharedState = Rc<RefCell<GuiState>>;

/// GUI state container with change tracking
#[derive(Debug)]
pub struct GuiState {
    /// The configuration loaded from sfx.toml
    config: Config,
    /// Has the config been modified since load/save?
    modified: bool,
    /// Currently selected profile name
    current_profile: String,
}

impl GuiState {
    /// Create new state from loaded config
    pub fn new(config: Config) -> Self {
        let current_profile = config.current_profile_name();
        Self {
            config,
            modified: false,
            current_profile,
        }
    }

    /// Check if config has unsaved changes
    pub fn is_modified(&self) -> bool {
        self.modified
    }

    /// Mark the config as modified (called after any edit)
    pub fn mark_modified(&mut self) {
        self.modified = true;
    }

    /// Save config to sfx.toml and notify daemon to reload
    pub fn save(&mut self) -> Result<()> {
        let path = sfx_toml_path();

        // Serialize to TOML
        let toml_string = toml::to_string_pretty(&self.config)
            .context("Failed to serialize config to TOML")?;

        // Write to disk
        std::fs::write(&path, toml_string)
            .with_context(|| format!("Failed to write config to {}", path.display()))?;

        // Clear modified flag
        self.modified = false;

        // Notify daemon to reload (fire-and-forget, daemon may not be running)
        // This uses the <1ms socket send path - no blocking
        client::send("reload").ok();

        Ok(())
    }

    /// Reload config from disk, discarding unsaved changes
    pub fn reload(&mut self) -> Result<()> {
        let config = Config::load()
            .context("Failed to reload config from disk")?;

        // Preserve current profile if it still exists
        let profile_exists = config.profiles.contains_key(&self.current_profile);
        if !profile_exists {
            self.current_profile = config.current_profile_name();
        }

        self.config = config;
        self.modified = false;

        Ok(())
    }

    /// Iterator over all sound definitions
    pub fn sounds(&self) -> impl Iterator<Item = (&str, &SoundDef)> {
        self.config.sounds.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Update a sound definition (marks as modified)
    pub fn update_sound(&mut self, name: &str, def: SoundDef) {
        self.config.sounds.insert(name.to_string(), def);
        self.mark_modified();
    }

    /// Get list of profile names
    pub fn profiles(&self) -> Vec<&str> {
        self.config.profile_names()
    }

    /// Get the currently selected profile name
    pub fn current_profile_name(&self) -> &str {
        &self.current_profile
    }

    /// Set the current profile (updates UI selection, doesn't change cache)
    ///
    /// To activate a profile system-wide, use `activate_profile()` instead.
    pub fn set_current_profile(&mut self, name: &str) {
        if self.config.profiles.contains_key(name) {
            self.current_profile = name.to_string();
        }
    }

    /// Activate a profile system-wide (updates cache + notifies daemon)
    pub fn activate_profile(&mut self, name: &str) -> Result<()> {
        self.config.set_profile(name)
            .with_context(|| format!("Failed to activate profile: {}", name))?;

        self.current_profile = name.to_string();

        // Notify daemon to reload profile (fire-and-forget)
        client::send("reload").ok();

        Ok(())
    }

    /// Get event mappings for the current profile
    pub fn current_events(&self) -> Option<&HashMap<String, EventMapping>> {
        self.config.profiles.get(&self.current_profile)
    }

    /// Direct access to underlying config (for advanced queries)
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Mutable access to underlying config (marks as modified)
    pub fn config_mut(&mut self) -> &mut Config {
        self.modified = true;
        &mut self.config
    }
}

/// Create a shared state instance for GTK widget access
pub fn new_shared(config: Config) -> SharedState {
    Rc::new(RefCell::new(GuiState::new(config)))
}
