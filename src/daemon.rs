//! Daemon mode - Unix socket server for sub-3ms event triggering
//!
//! The daemon preloads all sounds and listens on a Unix socket.
//! Clients send event names as plain text, daemon plays the mapped sound.
//!
//! Socket: $XDG_RUNTIME_DIR/moo.sock
//!
//! Protocol (simple text):
//! - `event:<name>` - Trigger an event (e.g., "event:clipboard_copy")
//! - `raw:<name>` - Play sound directly (e.g., "raw:tick")
//! - `reload` - Reload config (also triggered by SIGHUP)
//! - `status` - Return daemon status
//! - `ping` - Health check
//!
//! Architecture:
//! Audio playback MUST happen on the main thread (rodio OutputStream isn't Send).
//! We use channels to communicate between the socket handler and audio thread.

use anyhow::{Context, Result};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::net::UnixDatagram;
use tokio::sync::mpsc;
use tracing::{debug, error, info, warn};

use crate::audio::SoundSystem;
use crate::config::{socket_path, ClassMatcher, Config};
use crate::watchers::{self, WatcherConfig};

/// Message types from clients
#[derive(Debug)]
pub enum Message {
    Event(String),
    Raw(String),
    Reload,
    Status,
    Ping,
    Unknown(String),
}

impl Message {
    /// Parse a message from raw bytes
    pub fn parse(data: &[u8]) -> Self {
        let s = String::from_utf8_lossy(data).trim().to_string();

        if s.starts_with("event:") {
            Message::Event(s.strip_prefix("event:").unwrap().to_string())
        } else if s.starts_with("raw:") {
            Message::Raw(s.strip_prefix("raw:").unwrap().to_string())
        } else if s == "reload" {
            Message::Reload
        } else if s == "status" {
            Message::Status
        } else if s == "ping" {
            Message::Ping
        } else {
            // Bare event name (shorthand)
            Message::Event(s)
        }
    }
}

/// Commands sent to the audio thread
#[derive(Debug)]
enum AudioCommand {
    TriggerEvent(String),
    PlayRaw(String),
    Reload,
}

/// Stats shared between threads (atomic counters)
struct Stats {
    events_handled: AtomicU64,
    sounds_played: AtomicU64,
}

impl Stats {
    fn new() -> Self {
        Stats {
            events_handled: AtomicU64::new(0),
            sounds_played: AtomicU64::new(0),
        }
    }
}

/// Run the daemon
pub async fn run() -> Result<()> {
    // Stats shared between socket handler and audio thread
    let stats = Arc::new(Stats::new());

    // Channel for audio commands (includes reload from SIGHUP)
    let (audio_tx, audio_rx) = mpsc::unbounded_channel::<AudioCommand>();

    // Set up socket
    let sock_path = socket_path();
    if sock_path.exists() {
        std::fs::remove_file(&sock_path)
            .with_context(|| format!("Failed to remove old socket: {}", sock_path.display()))?;
    }

    let socket = Arc::new(
        UnixDatagram::bind(&sock_path)
            .with_context(|| format!("Failed to bind socket: {}", sock_path.display()))?,
    );

    info!(socket = %sock_path.display(), "Daemon listening");

    // Spawn SIGHUP handler - sends Reload command through main channel
    let sighup_tx = audio_tx.clone();
    tokio::spawn(async move {
        handle_sighup(sighup_tx).await;
    });

    // Load config for semantic rules
    // This is separate from the audio thread's config to allow rules checking at watcher level
    let sfx_config = match Config::load() {
        Ok(c) => Arc::new(c),
        Err(e) => {
            warn!(error = %e, "Failed to load config for semantic rules, using simple watchers");
            Arc::new(Config {
                meta: crate::config::Meta {
                    default_profile: "rhythmic".to_string(),
                    sounds_dir: std::path::PathBuf::new(),
                    dedupe_window_ms: 50,
                },
                sounds: std::collections::HashMap::new(),
                kitty: None,
                profiles: std::collections::HashMap::new(),
                rules: Default::default(),
            })
        }
    };

    // Load class aliases from rules.toml (or embedded defaults via spaceship-std)
    let class_matcher = match ClassMatcher::load() {
        Ok(m) => {
            info!(
                aliases = m.aliases().count(),
                "Loaded class aliases"
            );
            Arc::new(m)
        }
        Err(e) => {
            warn!(error = %e, "Failed to load rules.toml, using embedded defaults");
            Arc::new(ClassMatcher::defaults())
        }
    };

    // Start system event watchers (workspace changes, etc.)
    // Watchers send event names that get forwarded to the audio thread
    // Uses semantic watchers when rules are defined, otherwise simple watchers
    let (watcher_tx, mut watcher_rx) = mpsc::unbounded_channel::<String>();
    let watcher_config = WatcherConfig::new();

    // Always use semantic watchers now that we have embedded default aliases
    if sfx_config.has_semantic_rules() || class_matcher.aliases().count() > 0 {
        info!(
            has_workspace_rules = sfx_config.rules.workspace.to_empty.is_some()
                || sfx_config.rules.workspace.to_populated.is_some()
                || !sfx_config.rules.workspace.class_rules.is_empty(),
            has_focus_rules = sfx_config.rules.window_focus.default.is_some()
                || !sfx_config.rules.window_focus.class_rules.is_empty(),
            "Using semantic watchers with rules"
        );
        watchers::start_semantic_watchers(
            watcher_config,
            sfx_config.clone(),
            class_matcher.clone(),
            watcher_tx,
        );
    } else {
        info!("Using simple watchers (no rules defined)");
        watchers::start_watchers(watcher_config, watcher_tx);
    }

    // Forward watcher events to audio thread
    let watcher_audio_tx = audio_tx.clone();
    let watcher_stats = Arc::clone(&stats);
    tokio::spawn(async move {
        while let Some(event) = watcher_rx.recv().await {
            watcher_stats.events_handled.fetch_add(1, Ordering::Relaxed);
            if watcher_audio_tx.send(AudioCommand::TriggerEvent(event)).is_err() {
                warn!("Audio channel closed, stopping watcher forwarder");
                break;
            }
        }
    });

    // Spawn audio thread (runs on std thread, not tokio, to own the OutputStream)
    let audio_stats = Arc::clone(&stats);
    std::thread::spawn(move || {
        audio_thread(audio_rx, audio_stats);
    });

    // Main event loop - socket handling
    let mut buf = [0u8; 1024];
    loop {
        match socket.recv_from(&mut buf).await {
            Ok((len, addr)) => {
                let msg = Message::parse(&buf[..len]);
                debug!(?msg, "Received");

                let response = handle_message(&msg, &audio_tx, &stats);

                // Send response if client provided an address
                if let Some(path) = addr.as_pathname() {
                    if let Err(e) = socket.send_to(response.as_bytes(), path).await {
                        debug!(error = %e, "Failed to send response");
                    }
                }
            }
            Err(e) => {
                error!(error = %e, "Socket receive error");
            }
        }
    }
}

/// Handle a parsed message (called from socket handler)
fn handle_message(msg: &Message, audio_tx: &mpsc::UnboundedSender<AudioCommand>, stats: &Stats) -> String {
    match msg {
        Message::Event(event) => {
            stats.events_handled.fetch_add(1, Ordering::Relaxed);
            if audio_tx.send(AudioCommand::TriggerEvent(event.clone())).is_ok() {
                "ok".to_string()
            } else {
                "error:audio_thread_dead".to_string()
            }
        }
        Message::Raw(sound) => {
            if audio_tx.send(AudioCommand::PlayRaw(sound.clone())).is_ok() {
                "ok".to_string()
            } else {
                "error:audio_thread_dead".to_string()
            }
        }
        Message::Reload => {
            if audio_tx.send(AudioCommand::Reload).is_ok() {
                "reloaded".to_string()
            } else {
                "error:audio_thread_dead".to_string()
            }
        }
        Message::Status => {
            // Note: profile/sounds count are stale if audio thread hasn't processed reload
            // This is acceptable for status display
            let events = stats.events_handled.load(Ordering::Relaxed);
            let played = stats.sounds_played.load(Ordering::Relaxed);
            format!(
                "profile:active\nsounds:loaded\nevents:{}\nplayed:{}",
                events, played
            )
        }
        Message::Ping => "pong".to_string(),
        Message::Unknown(s) => {
            warn!(message = %s, "Unknown message");
            "unknown".to_string()
        }
    }
}

/// Audio thread - owns the SoundSystem and processes commands
fn audio_thread(
    mut cmd_rx: mpsc::UnboundedReceiver<AudioCommand>,
    stats: Arc<Stats>,
) {
    // Initialize sound system
    let mut system = match SoundSystem::new() {
        Ok(s) => s,
        Err(e) => {
            error!(error = %e, "Failed to initialize sound system");
            return;
        }
    };

    let profile = system.config.current_profile_name();
    info!(profile = %profile, "Audio thread ready");

    // Process commands (blocking receive on std thread)
    loop {
        match cmd_rx.blocking_recv() {
            Some(AudioCommand::TriggerEvent(event)) => {
                match system.trigger(&event) {
                    Ok(true) => {
                        stats.sounds_played.fetch_add(1, Ordering::Relaxed);
                    }
                    Ok(false) => {
                        // Logging handled in trigger() with helpful hints
                    }
                    Err(e) => {
                        warn!(event = %event, error = %e, "Playback failed");
                    }
                }
            }
            Some(AudioCommand::PlayRaw(sound)) => {
                match system.play_sound(&sound) {
                    Ok(true) => {
                        stats.sounds_played.fetch_add(1, Ordering::Relaxed);
                    }
                    Ok(false) => {
                        debug!(sound = %sound, "Sound not found");
                    }
                    Err(e) => {
                        warn!(sound = %sound, error = %e, "Playback failed");
                    }
                }
            }
            Some(AudioCommand::Reload) => {
                info!("Reloading config");
                if let Err(e) = system.reload() {
                    error!(error = %e, "Failed to reload config");
                }
            }
            None => {
                info!("Command channel closed, shutting down audio thread");
                break;
            }
        }
    }
}

/// Handle SIGHUP for config reload
///
/// Sends AudioCommand::Reload through the main command channel so the
/// audio thread processes it immediately (no separate channel polling needed).
async fn handle_sighup(audio_tx: mpsc::UnboundedSender<AudioCommand>) {
    use tokio::signal::unix::{signal, SignalKind};

    let mut hup = match signal(SignalKind::hangup()) {
        Ok(s) => s,
        Err(e) => {
            error!(error = %e, "Failed to register SIGHUP handler");
            return;
        }
    };

    loop {
        hup.recv().await;
        info!("Received SIGHUP, triggering config reload");
        if audio_tx.send(AudioCommand::Reload).is_err() {
            error!("Failed to send reload command to audio thread");
            break;
        }
    }
}
