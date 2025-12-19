//! Main application window for moo GUI
//!
//! Layout structure:
//! ┌─────────────────────────────────────────────────────────────┐
//! │ Profile: [dropdown▼]                    [Save] [Reload]     │
//! ├─────────────────────────────────────────────────────────────┤
//! │ Sounds                                                      │
//! │ ┌─────────────────────────────────────────────────────────┐ │
//! │ │ tick        ▶ [C|═══●═══] [C|═══●═══]                   │ │
//! │ │ tick_deep   ▶ [C|═══●═══] [R|══●══●══]                  │ │
//! │ │ step_in     ▶ [C|═══●═══] [C|═══●═══]                   │ │
//! │ │ ...                                                      │ │
//! │ └─────────────────────────────────────────────────────────┘ │
//! ├─────────────────────────────────────────────────────────────┤
//! │ Events (current profile)                                    │
//! │ ┌─────────────────────────────────────────────────────────┐ │
//! │ │ clipboard_copy  → [tick▼]                               │ │
//! │ │ window_focus    → [phase_shift▼]                        │ │
//! │ └─────────────────────────────────────────────────────────┘ │
//! └─────────────────────────────────────────────────────────────┘
//!
//! Responsibilities:
//! - Create GTK Application and main window
//! - Build UI hierarchy with header, sounds section, events section
//! - Wire up callbacks for profile changes, sound edits, save/reload
//! - Track modified state and update window title (add * when modified)
//!
//! Uses Rc<RefCell<>> pattern for state sharing between GTK callbacks.

use anyhow::{Context, Result};
use gtk4::prelude::*;
use gtk4::{
    Application, ApplicationWindow, Box as GtkBox, Button, DropDown, HeaderBar, Label, ListBox,
    Orientation, ScrolledWindow, StringList,
};
use std::cell::RefCell;
use std::rc::Rc;

use crate::config::Config;
use super::state::{GuiState, SharedState};
use super::widgets::SoundRow;

/// Entry point - creates GTK Application and runs the event loop
pub fn run() -> Result<()> {
    // Load config from sfx.toml
    let config = Config::load()
        .context("Failed to load config - is sfx.toml present?")?;

    // Create shared state for UI callbacks
    let state = Rc::new(RefCell::new(GuiState::new(config)));

    // Initialize GTK
    let app = Application::builder()
        .application_id("dev.spaceship.moo")
        .build();

    // Clone state for activate closure
    let state_clone = state.clone();
    app.connect_activate(move |app| {
        // Apply CSS styling (must be done after GTK init)
        if let Err(e) = super::css::apply_styles() {
            eprintln!("Failed to apply CSS: {}", e);
        }

        if let Err(e) = build_ui(app, state_clone.clone()) {
            eprintln!("Failed to build UI: {}", e);
            app.quit();
        }
    });

    // Run the GTK main loop
    app.run();

    Ok(())
}

/// Build the main window and all UI components
fn build_ui(app: &Application, state: SharedState) -> Result<()> {
    let window = ApplicationWindow::builder()
        .application(app)
        .title("moo - SFX Configuration")
        .default_width(800)
        .default_height(600)
        .build();

    window.add_css_class("moo-window");

    // Main container - vertical layout
    let main_box = GtkBox::new(Orientation::Vertical, 0);

    // Header bar with profile selector and action buttons
    let header = build_header(&window, state.clone());
    main_box.append(&header);

    // Sounds section (scrollable list of SoundRow widgets)
    let sounds_section = build_sounds_section(state.clone());
    main_box.append(&sounds_section);

    // Events section (current profile's event mappings)
    let events_section = build_events_section(state.clone());
    main_box.append(&events_section);

    window.set_child(Some(&main_box));
    window.present();

    Ok(())
}

/// Build header bar with profile selector and Save/Reload buttons
fn build_header(window: &ApplicationWindow, state: SharedState) -> HeaderBar {
    let header = HeaderBar::new();

    // Profile selector (left side)
    let profile_box = GtkBox::new(Orientation::Horizontal, 8);
    let profile_label = Label::new(Some("Profile:"));
    profile_box.append(&profile_label);

    // Build profile list (collect to owned strings to avoid borrow issues)
    let profiles: Vec<String> = state.borrow().profiles().iter().map(|s| s.to_string()).collect();
    let profile_refs: Vec<&str> = profiles.iter().map(|s| s.as_str()).collect();
    let profile_list = StringList::new(&profile_refs);
    let profile_dropdown = DropDown::new(Some(profile_list), None::<&gtk4::Expression>);
    profile_dropdown.add_css_class("profile-selector");

    // Set initial selection to current profile
    let current = state.borrow().current_profile_name().to_string();
    if let Some(idx) = profiles.iter().position(|p| *p == current) {
        profile_dropdown.set_selected(idx as u32);
    }

    // Wire up profile change callback
    let state_profile = state.clone();
    let window_profile = window.clone();
    profile_dropdown.connect_selected_notify(move |dropdown| {
        let selected_idx = dropdown.selected() as usize;
        // Collect to owned strings to avoid borrow issues
        let profiles: Vec<String> = state_profile.borrow().profiles().iter().map(|s| s.to_string()).collect();
        if let Some(profile_name) = profiles.get(selected_idx) {
            // Activate profile system-wide (updates cache + notifies daemon)
            if let Err(e) = state_profile.borrow_mut().activate_profile(profile_name) {
                eprintln!("Failed to activate profile {}: {}", profile_name, e);
            } else {
                tracing::info!("Activated profile: {}", profile_name);
                // Update window to show new profile's events
                update_window_title(&window_profile, &state_profile.borrow());
            }
        }
    });

    profile_box.append(&profile_dropdown);
    header.pack_start(&profile_box);

    // Action buttons (right side)
    let button_box = GtkBox::new(Orientation::Horizontal, 8);

    // Save button (suggested action style)
    let save_btn = Button::with_label("Save");
    save_btn.add_css_class("suggested-action");
    let state_save = state.clone();
    let window_save = window.clone();
    save_btn.connect_clicked(move |_| {
        if let Err(e) = state_save.borrow_mut().save() {
            eprintln!("Failed to save config: {}", e);
            // TODO: show error dialog
        } else {
            tracing::info!("Config saved successfully");
            update_window_title(&window_save, &state_save.borrow());
        }
    });

    // Reload button
    let reload_btn = Button::with_label("Reload");
    let state_reload = state.clone();
    let window_reload = window.clone();
    reload_btn.connect_clicked(move |_| {
        if let Err(e) = state_reload.borrow_mut().reload() {
            eprintln!("Failed to reload config: {}", e);
            // TODO: show error dialog
        } else {
            tracing::info!("Config reloaded from disk");
            update_window_title(&window_reload, &state_reload.borrow());
            // TODO: rebuild sounds and events sections
        }
    });

    button_box.append(&save_btn);
    button_box.append(&reload_btn);
    header.pack_end(&button_box);

    header
}

/// Build the sounds section - scrollable list of all sound definitions
fn build_sounds_section(state: SharedState) -> GtkBox {
    let section = GtkBox::new(Orientation::Vertical, 0);

    // Section header
    let header_label = Label::new(Some("Sounds"));
    header_label.set_halign(gtk4::Align::Start);
    header_label.add_css_class("section-header");
    section.append(&header_label);

    // Scrolled window containing sound rows
    let scrolled = ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .vexpand(true)
        .build();

    let list_box = ListBox::new();
    list_box.set_selection_mode(gtk4::SelectionMode::None);

    // Collect sound data (to avoid borrow issues)
    let sounds: Vec<_> = {
        let state_ref = state.borrow();
        state_ref
            .sounds()
            .map(|(name, def)| (name.to_string(), def.clone()))
            .collect()
    };

    // Create SoundRow widgets for each sound
    for (name, def) in sounds {
        let sound_row = SoundRow::new(&name, &def);
        list_box.append(sound_row.widget());
    }

    scrolled.set_child(Some(&list_box));
    section.append(&scrolled);

    section
}

/// Build the events section - shows current profile's event mappings
fn build_events_section(state: SharedState) -> GtkBox {
    let section = GtkBox::new(Orientation::Vertical, 0);

    // Section header
    let header_label = Label::new(Some("Events (current profile)"));
    header_label.set_halign(gtk4::Align::Start);
    header_label.add_css_class("section-header");
    section.append(&header_label);

    // Scrolled window containing event rows
    let scrolled = ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .min_content_height(150)
        .build();

    let list_box = ListBox::new();
    list_box.set_selection_mode(gtk4::SelectionMode::None);

    // Populate with event mappings from current profile
    if let Some(events) = state.borrow().current_events() {
        let mut event_list: Vec<(String, String)> = events
            .iter()
            .map(|(event, mapping)| (event.clone(), mapping.sound_name().to_string()))
            .collect();
        event_list.sort_by(|a, b| a.0.cmp(&b.0)); // Sort by event name

        for (event_name, sound_name) in event_list {
            let row = create_event_row(&event_name, &sound_name);
            list_box.append(&row);
        }
    }

    scrolled.set_child(Some(&list_box));
    section.append(&scrolled);

    section
}

/// Create an event mapping row (simple display for now)
fn create_event_row(event_name: &str, sound_name: &str) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 12);
    row.add_css_class("event-row");
    row.set_margin_start(8);
    row.set_margin_end(8);
    row.set_margin_top(4);
    row.set_margin_bottom(4);

    // Event name
    let event_label = Label::new(Some(event_name));
    event_label.add_css_class("event-name");
    event_label.set_width_chars(20);
    event_label.set_halign(gtk4::Align::Start);
    row.append(&event_label);

    // Arrow
    let arrow = Label::new(Some("→"));
    arrow.add_css_class("dim-label");
    row.append(&arrow);

    // Sound name
    let sound_label = Label::new(Some(sound_name));
    sound_label.add_css_class("event-sound");
    sound_label.set_halign(gtk4::Align::Start);
    sound_label.set_hexpand(true);
    row.append(&sound_label);

    row
}

/// Update window title to reflect modified state
fn update_window_title(window: &ApplicationWindow, state: &GuiState) {
    let title = if state.is_modified() {
        "moo - SFX Configuration *"
    } else {
        "moo - SFX Configuration"
    };
    window.set_title(Some(title));
}
