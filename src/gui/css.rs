//! GTK4 CSS styling for moo GUI
//!
//! Design principles:
//! - Boxy aesthetic (border-radius: 0-2px max)
//! - Monospace font throughout
//! - Value controls are unified strips: toggle button flush against slider
//! - Uses @theme_selected_bg_color for accent (adapts to GTK theme)
//! - Compact padding for DAW-style information density
//!
//! Key widget hierarchy:
//!   .value-control-strip
//!     ├─ .value-toggle (left edge, flush against slider)
//!     └─ .value-slider (right side, shares background with toggle)
//!
//! Range mode: single slider track with two handles for min/max

use gtk4::CssProvider;

const CSS: &str = r#"
/* ════════════════════════════════════════════════════════════════════════
   GLOBAL - Monospace font throughout
   ════════════════════════════════════════════════════════════════════════ */

window {
    font-family: monospace;
    font-size: 10pt;
}

* {
    outline-width: 0;
    outline-offset: 0;
}

/* ════════════════════════════════════════════════════════════════════════
   MAIN WINDOW
   ════════════════════════════════════════════════════════════════════════ */

.moo-window {
    background: @theme_bg_color;
    padding: 0;
}

/* ════════════════════════════════════════════════════════════════════════
   HEADER BAR - Profile selector and global controls
   ════════════════════════════════════════════════════════════════════════ */

headerbar {
    background: shade(@theme_bg_color, 0.95);
    border-bottom: 1px solid shade(@theme_bg_color, 0.7);
    min-height: 38px;
    padding: 4px 8px;
    border-radius: 0;
}

headerbar button {
    border-radius: 2px;
    border: 1px solid shade(@theme_bg_color, 0.7);
    padding: 4px 12px;
    min-height: 24px;
}

headerbar button:hover {
    background: shade(@theme_bg_color, 1.05);
}

headerbar button:active {
    background: @theme_selected_bg_color;
    color: @theme_selected_fg_color;
}

/* Profile selector dropdown */
.profile-selector {
    min-width: 200px;
    border-radius: 2px;
}

/* ════════════════════════════════════════════════════════════════════════
   SOUND ROWS - Main content area
   ════════════════════════════════════════════════════════════════════════ */

.sound-row {
    background: @theme_base_color;
    border-bottom: 1px solid shade(@theme_bg_color, 0.85);
    padding: 6px 12px;
    min-height: 40px;
}

.sound-row:hover {
    background: shade(@theme_base_color, 1.02);
}

.sound-label {
    font-family: monospace;
    font-weight: bold;
    font-size: 9pt;
    color: @theme_fg_color;
    min-width: 150px;
}

.sound-path {
    font-family: monospace;
    font-size: 8pt;
    color: alpha(@theme_fg_color, 0.6);
}

/* ════════════════════════════════════════════════════════════════════════
   VALUE CONTROL STRIP - Unified toggle + slider(s)

   Structure:
     .value-control-strip (container with shared background)
       ├─ .value-toggle (left edge, no right border)
       └─ .value-slider (right side, no left border)

   The toggle and slider are visually conjoined - they share a background
   and borders, creating one unified boxy control strip.
   ════════════════════════════════════════════════════════════════════════ */

.value-control-strip {
    background: shade(@theme_base_color, 0.95);
    border: 1px solid shade(@theme_bg_color, 0.7);
    border-radius: 2px;
    padding: 0;
    margin: 0;
}

/* Toggle button (left side of strip) */
.value-toggle {
    background: transparent;
    border: none;
    border-right: 1px solid shade(@theme_bg_color, 0.7);
    border-radius: 0;
    padding: 4px 8px;
    min-width: 60px;
    min-height: 28px;
    font-family: monospace;
    font-size: 8pt;
    color: alpha(@theme_fg_color, 0.7);
}

.value-toggle:hover {
    background: shade(@theme_base_color, 1.02);
    color: @theme_fg_color;
}

.value-toggle:checked {
    background: @theme_selected_bg_color;
    color: @theme_selected_fg_color;
    font-weight: bold;
}

.value-toggle:checked:hover {
    background: shade(@theme_selected_bg_color, 1.1);
}

/* Slider container (right side of strip) */
.value-slider {
    background: transparent;
    border: none;
    border-radius: 0;
    padding: 0 8px;
    min-height: 28px;
}

/* ════════════════════════════════════════════════════════════════════════
   SCALE (SLIDER) - Boxy horizontal sliders
   ════════════════════════════════════════════════════════════════════════ */

scale {
    min-height: 28px;
    padding: 0;
}

scale trough {
    min-height: 6px;
    min-width: 120px;
    border-radius: 0;
    background: shade(@theme_base_color, 0.85);
    border: 1px solid shade(@theme_bg_color, 0.6);
}

scale highlight {
    border-radius: 0;
    background: @theme_selected_bg_color;
}

scale slider {
    min-width: 12px;
    min-height: 20px;
    border-radius: 1px;
    background: @theme_fg_color;
    border: 1px solid shade(@theme_bg_color, 0.5);
    margin: -8px 0;
}

scale slider:hover {
    background: @theme_selected_bg_color;
    border-color: @theme_selected_bg_color;
}

scale slider:active {
    background: @theme_selected_bg_color;
    box-shadow: 0 0 0 2px alpha(@theme_selected_bg_color, 0.3);
}

/* Value label on slider */
scale value {
    font-family: monospace;
    font-size: 8pt;
    color: @theme_fg_color;
    background: shade(@theme_base_color, 0.9);
    border: 1px solid shade(@theme_bg_color, 0.7);
    border-radius: 2px;
    padding: 2px 6px;
}

/* ════════════════════════════════════════════════════════════════════════
   RANGE MODE - Two handles on same track
   ════════════════════════════════════════════════════════════════════════ */

.range-slider scale trough {
    /* Wider track to accommodate two handles */
    min-width: 180px;
}

.range-slider scale slider {
    /* Differentiate min/max handles via color or marker */
    background: @theme_fg_color;
}

.range-slider scale slider:first-child {
    /* Min handle (left) */
    border-left: 2px solid @theme_selected_bg_color;
}

.range-slider scale slider:last-child {
    /* Max handle (right) */
    border-right: 2px solid @theme_selected_bg_color;
}

/* ════════════════════════════════════════════════════════════════════════
   LABELS AND TEXT
   ════════════════════════════════════════════════════════════════════════ */

label {
    font-family: monospace;
    color: @theme_fg_color;
}

.dim-label {
    color: alpha(@theme_fg_color, 0.6);
    font-size: 8pt;
}

.section-header {
    font-weight: bold;
    font-size: 9pt;
    padding: 8px 12px 4px 12px;
    color: @theme_selected_bg_color;
    border-bottom: 1px solid shade(@theme_bg_color, 0.85);
}

/* ════════════════════════════════════════════════════════════════════════
   ENTRY FIELDS
   ════════════════════════════════════════════════════════════════════════ */

entry {
    font-family: monospace;
    font-size: 9pt;
    background: @theme_base_color;
    border: 1px solid shade(@theme_bg_color, 0.7);
    border-radius: 2px;
    padding: 4px 8px;
    min-height: 28px;
}

entry:focus {
    border-color: @theme_selected_bg_color;
    box-shadow: 0 0 0 1px alpha(@theme_selected_bg_color, 0.3);
}

/* ════════════════════════════════════════════════════════════════════════
   SCROLLED WINDOWS
   ════════════════════════════════════════════════════════════════════════ */

scrolledwindow {
    background: @theme_base_color;
}

scrollbar {
    background: transparent;
}

scrollbar slider {
    background: alpha(@theme_fg_color, 0.3);
    border-radius: 2px;
    min-width: 8px;
    min-height: 40px;
}

scrollbar slider:hover {
    background: alpha(@theme_fg_color, 0.5);
}

scrollbar slider:active {
    background: @theme_selected_bg_color;
}

/* ════════════════════════════════════════════════════════════════════════
   TOOLTIPS
   ════════════════════════════════════════════════════════════════════════ */

tooltip {
    background: shade(@theme_bg_color, 0.9);
    color: @theme_fg_color;
    border: 1px solid shade(@theme_bg_color, 0.6);
    border-radius: 2px;
    padding: 4px 8px;
}

tooltip * {
    font-family: monospace;
    font-size: 8pt;
}

/* ════════════════════════════════════════════════════════════════════════
   BUTTONS - Generic styling for action buttons
   ════════════════════════════════════════════════════════════════════════ */

button {
    font-family: monospace;
    background: @theme_base_color;
    border: 1px solid shade(@theme_bg_color, 0.7);
    border-radius: 2px;
    padding: 4px 12px;
    min-height: 28px;
}

button:hover {
    background: shade(@theme_base_color, 1.05);
    border-color: @theme_selected_bg_color;
}

button:active {
    background: @theme_selected_bg_color;
    color: @theme_selected_fg_color;
}

button.destructive-action {
    color: #ff4444;
    border-color: #ff4444;
}

button.destructive-action:hover {
    background: #ff4444;
    color: @theme_selected_fg_color;
}

button.suggested-action {
    background: @theme_selected_bg_color;
    color: @theme_selected_fg_color;
    font-weight: bold;
}

button.suggested-action:hover {
    background: shade(@theme_selected_bg_color, 1.1);
}

/* ════════════════════════════════════════════════════════════════════════
   EVENT MAPPING EDITOR - Grid/table view
   ════════════════════════════════════════════════════════════════════════ */

.event-row {
    background: @theme_base_color;
    border-bottom: 1px solid shade(@theme_bg_color, 0.85);
    padding: 4px 8px;
}

.event-row:hover {
    background: shade(@theme_base_color, 1.02);
}

.event-name {
    font-family: monospace;
    font-weight: bold;
    font-size: 8pt;
    color: @theme_selected_bg_color;
    min-width: 120px;
}

.event-sound {
    font-family: monospace;
    font-size: 8pt;
    color: @theme_fg_color;
}

/* ════════════════════════════════════════════════════════════════════════
   STATUSBAR
   ════════════════════════════════════════════════════════════════════════ */

.statusbar {
    background: shade(@theme_bg_color, 0.95);
    border-top: 1px solid shade(@theme_bg_color, 0.7);
    padding: 4px 12px;
    min-height: 24px;
}

.statusbar label {
    font-family: monospace;
    font-size: 8pt;
    color: alpha(@theme_fg_color, 0.7);
}

/* ════════════════════════════════════════════════════════════════════════
   DIALOGS
   ════════════════════════════════════════════════════════════════════════ */

dialog {
    background: @theme_bg_color;
    border-radius: 2px;
}

dialog headerbar {
    border-radius: 0;
}

dialog .dialog-content {
    padding: 12px;
}
"#;

/// Apply CSS styling to the GTK application
///
/// Loads the CSS from the embedded string and applies it via CssProvider.
/// Should be called during application initialization, before building widgets.
///
/// # Errors
/// Returns an error if the CSS fails to parse or load.
pub fn apply_styles() -> anyhow::Result<()> {
    let provider = CssProvider::new();
    provider.load_from_data(CSS);

    // Apply to default screen/display
    gtk4::style_context_add_provider_for_display(
        &gtk4::gdk::Display::default().expect("Failed to get default display"),
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    tracing::info!("Applied moo GUI CSS styling");
    Ok(())
}
