//! GTK4 configuration GUI for moo
//!
//! Launch with: moo gui
//!
//! Provides a DAW-style interface for editing sfx.toml:
//! - Profile selector
//! - Sound rows with volume/pitch controls
//! - Event mappings editor
//!
//! Design philosophy:
//! - Monospace font throughout (maintains the terminal aesthetic)
//! - Boxy controls with minimal border radius (DAW/pro-audio feel)
//! - Value controls are unified strips: [Toggle][Slider(s)] visually conjoined
//! - Compact padding for information density
//! - Uses GTK theme accent colors via CSS variables
//! - Range mode shows two handles on the same track for min/max

mod app;
mod css;
mod state;
mod widgets;

use anyhow::Result;

/// Entry point for the GUI
pub fn run() -> Result<()> {
    app::run()
}
