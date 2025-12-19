//! Custom widgets for the moo configuration GUI
//!
//! This module provides reusable UI components for the sound effects configuration interface:
//! - `SoundRow`: Displays and controls individual sound effect entries with volume/rate sliders
//! - `ValueControl`: Generic slider widget with label for numeric value adjustment

mod sound_row;
mod value_control;

pub use sound_row::SoundRow;
pub use value_control::ValueControl;
