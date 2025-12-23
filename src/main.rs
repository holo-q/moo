//! moo - Sub-3ms audio feedback daemon for the Spaceship
//!
//! Preloads sounds into memory via rodio and listens on a Unix socket.
//! Events trigger mapped sounds based on the active profile.
//!
//! Target latency: sound playback begins within one frame at 180Hz (~5.5ms)
//!
//! CLI:
//!   moo daemon             Run as daemon (listens on socket)
//!   moo send <event>       Send event to daemon (<1ms)
//!   moo <event>            Shorthand for 'moo send <event>'
//!   moo raw <sound>        Play sound directly (debugging only)
//!   moo status             Show daemon status
//!   moo reload             Tell daemon to reload config
//!
//!   moo profile            Show current profile and stats
//!   moo profile <name>     Switch to profile
//!   moo profile --list     List events in current profile
//!   moo profiles           List all available profiles
//!
//!   moo ls                 List all events and sound assets
//!   moo preview <sound>    Preview a sound by name
//!   moo sounds             List all available sounds
//!
//!   moo gui                Open configuration GUI (requires gtk-gui feature)
//!
//! Config: ~/Workspace/sfx.toml
//! Socket: $XDG_RUNTIME_DIR/moo.sock
//! Logs: journalctl -t moo -f

mod audio;
mod client;
mod config;
mod daemon;
mod watchers;

#[cfg(feature = "gtk-gui")]
mod gui;

use anyhow::Result;
use clap::{Parser, Subcommand};
use spaceship_std::logging::LoggingArgs;
use std::time::Duration;

use config::Config;

#[derive(Parser)]
#[command(name = "moo")]
#[command(about = "Sub-3ms audio feedback daemon")]
#[command(version)]
struct Cli {
    #[command(flatten)]
    logging: LoggingArgs,

    #[command(subcommand)]
    command: Option<Commands>,

    /// Bare event name (shorthand for 'moo send <event>')
    #[arg(trailing_var_arg = true)]
    event: Vec<String>,
}

#[derive(Subcommand)]
enum Commands {
    /// Run as daemon (listens on socket)
    Daemon,

    /// Send event to daemon (<1ms)
    Send {
        /// Event name to trigger
        event: String,
    },

    /// Play sound directly (debugging only)
    Raw {
        /// Sound name to play
        sound: String,
    },

    /// Show daemon status
    Status,

    /// Tell daemon to reload config
    Reload,

    /// Profile management
    Profile {
        /// Profile name to switch to (omit to show current)
        name: Option<String>,

        /// List events in current profile
        #[arg(long)]
        list: bool,
    },

    /// List all available profiles
    Profiles,

    /// Preview a sound by name
    Preview {
        /// Sound name to preview
        sound: String,
    },

    /// List all available sounds
    Sounds,

    /// List all events and sound assets
    Ls,

    /// Open configuration GUI
    #[cfg(feature = "gtk-gui")]
    Gui,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    // Initialize logging
    spaceship_std::init_logging!("moo", &cli.logging);

    // Handle bare event names (e.g., "moo clipboard_copy")
    if cli.command.is_none() && !cli.event.is_empty() {
        let event = cli.event.join(" ");
        return cmd_send(&event);
    }

    match cli.command {
        Some(Commands::Daemon) => cmd_daemon().await,
        Some(Commands::Send { event }) => cmd_send(&event),
        Some(Commands::Raw { sound }) => cmd_raw(&sound),
        Some(Commands::Status) => cmd_status(),
        Some(Commands::Reload) => cmd_reload(),
        Some(Commands::Profile { name, list }) => cmd_profile(name.as_deref(), list),
        Some(Commands::Profiles) => cmd_profiles(),
        Some(Commands::Preview { sound }) => cmd_preview(&sound),
        Some(Commands::Sounds) => cmd_sounds(),
        Some(Commands::Ls) => cmd_ls(),
        #[cfg(feature = "gtk-gui")]
        Some(Commands::Gui) => gui::run(),
        None => {
            // No command and no event - show help
            println!("moo - Sub-3ms audio feedback daemon\n");
            println!("Usage:");
            println!("  moo daemon             Run as daemon (listens on socket)");
            println!("  moo send <event>       Send event to daemon (<1ms)");
            println!("  moo <event>            Shorthand for 'moo send <event>'");
            println!("  moo raw <sound>        Play sound directly (debugging only)");
            println!("  moo status             Show daemon status");
            println!("  moo reload             Tell daemon to reload config\n");
            println!("  moo profile            Show current profile and stats");
            println!("  moo profile <name>     Switch to profile");
            println!("  moo profile --list     List events in current profile");
            println!("  moo profiles           List all available profiles\n");
            println!("  moo ls                 List all events and sound assets");
            println!("  moo preview <sound>    Preview a sound by name");
            println!("  moo sounds             List all available sounds\n");
            println!("  moo gui                Open configuration GUI (requires gtk-gui feature)");
            Ok(())
        }
    }
}

/// Run the daemon
async fn cmd_daemon() -> Result<()> {
    daemon::run().await
}

/// Send an event to the daemon (fire-and-forget for speed)
fn cmd_send(event: &str) -> Result<()> {
    client::send(event)?;
    Ok(())
}

/// Play a sound directly via the daemon
fn cmd_raw(sound: &str) -> Result<()> {
    client::send(&format!("raw:{}", sound))?;
    Ok(())
}

/// Show daemon status
fn cmd_status() -> Result<()> {
    if !client::is_daemon_running() {
        println!("Daemon not running (socket does not exist)");
        return Ok(());
    }

    match client::send_recv("status", Duration::from_secs(2)) {
        Ok(response) => {
            println!("Daemon running\n");
            for line in response.lines() {
                if let Some((key, value)) = line.split_once(':') {
                    println!("  {}: {}", key, value);
                }
            }
        }
        Err(e) => {
            println!("Daemon not responding: {}", e);
        }
    }
    Ok(())
}

/// Tell daemon to reload config
fn cmd_reload() -> Result<()> {
    match client::send_recv("reload", Duration::from_secs(5)) {
        Ok(response) => {
            if response == "reloaded" {
                println!("Config reloaded");
            } else {
                println!("Reload response: {}", response);
            }
        }
        Err(e) => {
            println!("Failed to reload: {}", e);
        }
    }
    Ok(())
}

/// Profile management
fn cmd_profile(name: Option<&str>, list: bool) -> Result<()> {
    let config = Config::load()?;

    if list {
        // List events in current profile
        let profile_name = config.current_profile_name();
        let profile = config.current_profile()
            .ok_or_else(|| anyhow::anyhow!("Profile not found"))?;

        println!("Profile: {}\n", profile_name);
        let mut events: Vec<_> = profile.iter().collect();
        events.sort_by_key(|(k, _)| *k);

        for (event, mapping) in events {
            println!("  {} → {}", event, mapping.sound_name());
        }
        println!("\n{} events", profile.len());
    } else if let Some(name) = name {
        // Switch profile
        config.set_profile(name)?;
        println!("Switched to profile: {}", name);

        // Tell daemon to reload
        if client::is_daemon_running() {
            client::send("reload")?;
        }
    } else {
        // Show current profile
        let profile_name = config.current_profile_name();
        let profile = config.current_profile()
            .ok_or_else(|| anyhow::anyhow!("Profile not found"))?;

        println!("Current profile: {}", profile_name);
        println!("Events mapped: {}", profile.len());
        println!("Sounds loaded: {}", config.sounds.len());
        println!("\nUse 'moo profile --list' to see event mappings");
    }
    Ok(())
}

/// List all profiles
fn cmd_profiles() -> Result<()> {
    let config = Config::load()?;
    let current = config.current_profile_name();

    println!("Available profiles:\n");
    let mut profiles: Vec<_> = config.profiles.iter().collect();
    profiles.sort_by_key(|(k, _)| *k);

    for (name, events) in profiles {
        let marker = if name == &current { "●" } else { "○" };
        println!("  {} {} ({} events)", marker, name, events.len());
    }
    Ok(())
}

/// Preview a sound
fn cmd_preview(sound: &str) -> Result<()> {
    let config = Config::load()?;

    if let Some(path) = config.sound_path(sound) {
        println!("Playing: {} ({})", sound, path.display());
        let status = std::process::Command::new("pw-play")
            .arg(&path)
            .status()?;

        if !status.success() {
            anyhow::bail!("pw-play failed");
        }
    } else {
        println!("Unknown sound: {}", sound);
        println!("\nAvailable sounds:");
        cmd_sounds()?;
    }
    Ok(())
}

/// List all sounds
fn cmd_sounds() -> Result<()> {
    let config = Config::load()?;

    println!("Available sounds:\n");
    let mut sounds: Vec<_> = config.sounds.iter().collect();
    sounds.sort_by_key(|(k, _)| *k);

    for (name, def) in sounds {
        println!("  {} → {}", name, def.file());
    }
    Ok(())
}

/// List all events and sound assets
fn cmd_ls() -> Result<()> {
    use std::collections::HashSet;

    let config = Config::load()?;
    let current_profile = config.current_profile_name();

    // ═══════════════════════════════════════════════════════════════════════════
    // Sound Assets
    // ═══════════════════════════════════════════════════════════════════════════
    println!("═══ Sound Assets ═══\n");
    let mut sounds: Vec<_> = config.sounds.iter().collect();
    sounds.sort_by_key(|(k, _)| *k);

    for (name, def) in &sounds {
        let props = match def {
            config::SoundDef::Simple(_) => String::new(),
            config::SoundDef::Full { volume, pitch, lpf, hpf, .. } => {
                let mut parts = Vec::new();
                if let Some(v) = volume {
                    parts.push(format!("vol:{}", format_float_or_range(v)));
                }
                if let Some(p) = pitch {
                    parts.push(format!("pitch:{}", format_float_or_range(p)));
                }
                if let Some(l) = lpf {
                    parts.push(format!("lpf:{}Hz", l));
                }
                if let Some(h) = hpf {
                    parts.push(format!("hpf:{}Hz", h));
                }
                if parts.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", parts.join(", "))
                }
            }
        };
        println!("  {} → {}{}", name, def.file(), props);
    }
    println!("\n  {} sounds", sounds.len());

    // ═══════════════════════════════════════════════════════════════════════════
    // Events (across all profiles)
    // ═══════════════════════════════════════════════════════════════════════════
    println!("\n═══ Events ═══\n");

    // Collect all unique events across all profiles
    let mut all_events: HashSet<&str> = HashSet::new();
    for profile_events in config.profiles.values() {
        for event_name in profile_events.keys() {
            all_events.insert(event_name.as_str());
        }
    }

    // Sort events and get max width for alignment
    let mut events: Vec<_> = all_events.into_iter().collect();
    events.sort();
    let max_event_len = events.iter().map(|e| e.len()).max().unwrap_or(0);

    // Sort profile names for consistent ordering (current profile first)
    let mut profile_names: Vec<_> = config.profiles.keys().collect();
    profile_names.sort_by(|a, b| {
        if *a == &current_profile { std::cmp::Ordering::Less }
        else if *b == &current_profile { std::cmp::Ordering::Greater }
        else { a.cmp(b) }
    });

    for event in &events {
        // Build inline mappings: ●rhythmic:confirm ○immersive:confirm
        let mappings: Vec<String> = profile_names.iter().filter_map(|profile_name| {
            config.profiles.get(*profile_name).and_then(|profile_events| {
                profile_events.get(*event).map(|mapping| {
                    let marker = if *profile_name == &current_profile { "●" } else { "○" };
                    format!("{}{}:{}", marker, profile_name, mapping.sound_name())
                })
            })
        }).collect();

        println!("  {:width$}  {}", event, mappings.join("  "), width = max_event_len);
    }
    println!("\n  {} events across {} profiles", events.len(), config.profiles.len());

    // ═══════════════════════════════════════════════════════════════════════════
    // Semantic Rules
    // ═══════════════════════════════════════════════════════════════════════════
    if config.has_semantic_rules() {
        println!("\n═══ Semantic Rules ═══\n");

        // Workspace rules
        let ws = &config.rules.workspace;
        if ws.to_empty.is_some() || ws.to_obscured.is_some() || ws.to_populated.is_some() || !ws.class_rules.is_empty() {
            println!("  Workspace:");
            if let Some(ref m) = ws.to_empty {
                println!("    empty → {}", m.sound_name());
            }
            if let Some(ref m) = ws.to_obscured {
                println!("    obscured → {}", m.sound_name());
            }
            if let Some(ref m) = ws.to_populated {
                println!("    populated → {}", m.sound_name());
            }
            let mut class_rules: Vec<_> = ws.class_rules.iter().collect();
            class_rules.sort_by_key(|(k, _)| *k);
            for (alias, mapping) in class_rules {
                println!("    {} → {}", alias, mapping.sound_name());
            }
        }

        // Window focus rules
        let wf = &config.rules.window_focus;
        if wf.default.is_some() || !wf.class_rules.is_empty() {
            println!("  Window Focus:");
            if let Some(ref m) = wf.default {
                println!("    default → {}", m.sound_name());
            }
            if wf.suppress_same_class {
                println!("    (suppress same class)");
            }
            if wf.suppress_same_alias {
                println!("    (suppress same alias)");
            }
            let mut class_rules: Vec<_> = wf.class_rules.iter().collect();
            class_rules.sort_by_key(|(k, _)| *k);
            for (alias, mapping) in class_rules {
                println!("    {} → {}", alias, mapping.sound_name());
            }
        }
    }

    println!("\n  Current profile: {}", current_profile);
    Ok(())
}

/// Format FloatOrRange for display
fn format_float_or_range(for_: &config::FloatOrRange) -> String {
    match for_ {
        config::FloatOrRange::Constant(v) => format!("{:.2}", v),
        config::FloatOrRange::Range { min, max } => format!("{:.2}~{:.2}", min, max),
    }
}
