//! SoundRow - DAW-style widget for editing individual sound definitions
//!
//! Layout:
//! ```text
//! ┌────────────┬───┬─────────────────────┬─────────────────────┐
//! │ tick_deep  │ ▶ │ [Vol control strip] │ [Pitch control strip│
//! └────────────┴───┴─────────────────────┴─────────────────────┘
//! ```
//!
//! Components:
//! - Label: sound name (fixed width ~120px, monospace, left-aligned)
//! - Play button: "▶" symbol, triggers preview via daemon
//! - Volume ValueControl: 0.0-2.0 range, step 0.05
//! - Pitch ValueControl: 0.5-2.0 range, step 0.01
//!
//! The play button sends `raw:sound_name` to the daemon for instant preview.
//! Value changes also trigger preview with 100ms debounce (handled by ValueControl).

use crate::client;
use crate::config::{FloatOrRange, SoundDef};
use gtk4::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

use super::ValueControl;

/// DAW-style sound row widget
///
/// Displays and controls a single sound definition with:
/// - Sound name label
/// - Preview button (▶)
/// - Volume control (0.0-2.0)
/// - Pitch control (0.5-2.0)
///
/// CSS classes applied:
/// - `.sound-row` - on container box
/// - `.sound-label` - on sound name label
pub struct SoundRow {
    /// Root container (horizontal box)
    container: gtk4::Box,

    /// Sound name (e.g., "tick_deep")
    name: String,

    /// Play button (▶)
    play_button: gtk4::Button,

    /// Volume control (0.0-2.0)
    volume_control: ValueControl,

    /// Pitch control (0.5-2.0)
    pitch_control: ValueControl,

    /// Change callback storage
    on_change: Rc<RefCell<Option<Box<dyn Fn(SoundDef)>>>>,

    /// Preview callback storage
    on_preview: Rc<RefCell<Option<Box<dyn Fn(&str)>>>>,
}

impl SoundRow {
    /// Create a new SoundRow widget
    ///
    /// # Arguments
    /// * `name` - Sound name (e.g., "tick_deep")
    /// * `def` - Sound definition with volume/pitch settings
    pub fn new(name: &str, def: &SoundDef) -> Self {
        // Container: horizontal box with all components
        let container = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        container.add_css_class("sound-row");
        container.set_margin_start(12);
        container.set_margin_end(12);
        container.set_margin_top(6);
        container.set_margin_bottom(6);

        // Sound name label (fixed width, monospace)
        let label = gtk4::Label::new(Some(name));
        label.set_width_chars(15);
        label.set_xalign(0.0); // Left-align
        label.add_css_class("sound-label");

        // Play button (▶)
        let play_button = gtk4::Button::with_label("▶");
        play_button.set_width_request(36);
        play_button.set_tooltip_text(Some("Preview sound"));

        // Extract initial volume/pitch from SoundDef
        let initial_volume = def
            .volume()
            .cloned()
            .unwrap_or(FloatOrRange::Constant(1.0));
        let initial_pitch = def
            .pitch()
            .cloned()
            .unwrap_or(FloatOrRange::Constant(1.0));

        // Volume control (0.0-2.0, step 0.05)
        let volume_control = ValueControl::new("Vol", 0.0, 2.0, 0.05);
        volume_control.set_value(&initial_volume);

        // Pitch control (0.5-2.0, step 0.01)
        let pitch_control = ValueControl::new("Pitch", 0.5, 2.0, 0.01);
        pitch_control.set_value(&initial_pitch);

        // Assemble layout
        container.append(&label);
        container.append(&play_button);
        container.append(volume_control.widget());
        container.append(pitch_control.widget());

        let row = Self {
            container,
            name: name.to_string(),
            play_button,
            volume_control,
            pitch_control,
            on_change: Rc::new(RefCell::new(None)),
            on_preview: Rc::new(RefCell::new(None)),
        };

        // Wire up play button
        row.connect_play_button();

        // Wire up value controls to trigger change callback
        row.connect_value_controls();

        row
    }

    /// Connect play button to preview callback
    fn connect_play_button(&self) {
        let sound_name = self.name.clone();
        let on_preview = self.on_preview.clone();

        self.play_button.connect_clicked(move |_| {
            // Invoke custom preview callback if set
            if let Some(ref callback) = *on_preview.borrow() {
                callback(&sound_name);
            } else {
                // Default: send `raw:sound_name` to daemon for preview
                // This bypasses event mappings and plays the sound directly
                if let Err(e) = client::send(&format!("raw:{}", sound_name)) {
                    tracing::warn!("Failed to send preview command to daemon: {}", e);
                }
            }
        });
    }

    /// Connect value controls to trigger change callback
    fn connect_value_controls(&self) {
        let sound_name = self.name.clone();

        // Clones for volume callback
        let on_change_vol = self.on_change.clone();
        let on_preview_vol = self.on_preview.clone();
        let volume_control_vol = self.volume_control.clone();
        let pitch_control_vol = self.pitch_control.clone();
        let name_vol = sound_name.clone();

        self.volume_control.connect_changed(move |_| {
            Self::trigger_change(
                &on_change_vol,
                &on_preview_vol,
                &name_vol,
                &volume_control_vol,
                &pitch_control_vol,
            );
        });

        // Clones for pitch callback
        let on_change_pitch = self.on_change.clone();
        let on_preview_pitch = self.on_preview.clone();
        let volume_control_pitch = self.volume_control.clone();
        let pitch_control_pitch = self.pitch_control.clone();
        let name_pitch = sound_name.clone();

        self.pitch_control.connect_changed(move |_| {
            Self::trigger_change(
                &on_change_pitch,
                &on_preview_pitch,
                &name_pitch,
                &volume_control_pitch,
                &pitch_control_pitch,
            );
        });
    }

    /// Trigger both change and preview callbacks
    ///
    /// Called when volume or pitch changes (debounced by ValueControl).
    fn trigger_change(
        on_change: &Rc<RefCell<Option<Box<dyn Fn(SoundDef)>>>>,
        on_preview: &Rc<RefCell<Option<Box<dyn Fn(&str)>>>>,
        sound_name: &str,
        volume_control: &ValueControl,
        pitch_control: &ValueControl,
    ) {
        // Construct updated SoundDef
        let def = Self::build_sound_def(volume_control, pitch_control);

        // Invoke change callback
        if let Some(ref callback) = *on_change.borrow() {
            callback(def);
        }

        // Trigger preview on value change (debounced)
        if let Some(ref callback) = *on_preview.borrow() {
            callback(sound_name);
        } else {
            // Default: send `raw:sound_name` to daemon
            if let Err(e) = client::send(&format!("raw:{}", sound_name)) {
                tracing::warn!("Failed to send preview command to daemon: {}", e);
            }
        }
    }

    /// Build a SoundDef from current control values
    fn build_sound_def(
        volume_control: &ValueControl,
        pitch_control: &ValueControl,
    ) -> SoundDef {
        // Note: We don't have the file name here, so we construct a partial SoundDef.
        // The caller should merge this with the existing file name.
        // For now, we'll use a placeholder. The actual integration should handle this properly.

        // Get current values
        let volume = volume_control.get_value();
        let pitch = pitch_control.get_value();

        // Construct Full variant (even with placeholder file)
        // The actual file name should be preserved by the caller
        SoundDef::Full {
            file: String::new(), // Placeholder - caller must fill this in
            volume: Some(volume),
            pitch: Some(pitch),
            lpf: None,
            hpf: None,
        }
    }

    /// Connect to SoundDef changes
    ///
    /// Callback receives updated SoundDef when volume/pitch changes.
    /// Note: The SoundDef will have an empty file field - caller should merge with existing def.
    pub fn connect_changed<F>(&self, f: F)
    where
        F: Fn(SoundDef) + 'static,
    {
        *self.on_change.borrow_mut() = Some(Box::new(f));
    }

    /// Connect to preview events
    ///
    /// Callback receives sound name when preview should play.
    /// If not set, defaults to sending `raw:sound_name` to daemon.
    pub fn connect_preview<F>(&self, f: F)
    where
        F: Fn(&str) + 'static,
    {
        *self.on_preview.borrow_mut() = Some(Box::new(f));
    }

    /// Get the current SoundDef from widget state
    ///
    /// Note: Returns a SoundDef with empty file field - caller should merge.
    pub fn get_sound_def(&self) -> SoundDef {
        Self::build_sound_def(&self.volume_control, &self.pitch_control)
    }

    /// Get the root widget for embedding in parent containers
    pub fn widget(&self) -> &gtk4::Box {
        &self.container
    }

    /// Get the sound name
    pub fn name(&self) -> &str {
        &self.name
    }
}

