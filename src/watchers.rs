//! System event watchers - built-in hooks that trigger moo events
//!
//! Instead of external daemons piping to moo, these watchers run inside moo
//! and trigger events directly through the internal channel.
//!
//! Watchers:
//!   - workspace: Monitors _NET_CURRENT_DESKTOP for workspace switches
//!   - window_focus: Track active window changes via _NET_ACTIVE_WINDOW
//!
//! Semantic navigation (when rules are enabled):
//!   - Queries _NET_CLIENT_LIST for windows on target workspace
//!   - Queries WM_CLASS for window class detection
//!   - Fires class-specific or empty/populated events based on rules

use crate::config::{ClassMatcher, Config, WindowFocusEvent, WorkspaceEvent};
use std::sync::Arc;
use tokio::sync::mpsc;
use tracing::{debug, error, info, warn, trace};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{self, Atom, ConnectionExt as _, Window};
use x11rb::protocol::Event;

/// Watcher configuration from sfx.toml [watchers] section
#[derive(Debug, Clone, Default)]
pub struct WatcherConfig {
    /// Enable workspace switch detection
    pub workspace: bool,
    /// Event name to trigger on workspace switch
    pub workspace_event: String,
    /// Enable window focus detection
    pub window_focus: bool,
    /// Event name to trigger on window focus change
    pub window_focus_event: String,
}

impl WatcherConfig {
    pub fn new() -> Self {
        Self {
            workspace: true,
            workspace_event: "workspace_switch".to_string(),
            window_focus: true,
            window_focus_event: "window_focus".to_string(),
        }
    }
}

/// Semantic event message - includes both event name and optional override mapping
#[derive(Debug, Clone)]
pub struct SemanticEvent {
    /// Base event name (e.g., "workspace_switch", "workspace_switch:browsers")
    pub event: String,
    /// Optional sound override from rule match
    pub sound_override: Option<String>,
}

impl SemanticEvent {
    pub fn simple(event: String) -> Self {
        Self { event, sound_override: None }
    }

    pub fn with_override(event: String, sound: String) -> Self {
        Self { event, sound_override: Some(sound) }
    }
}

/// Start all enabled watchers
///
/// Each watcher runs as a tokio task and sends events through the provided channel.
/// Returns immediately after spawning tasks.
pub fn start_watchers(
    config: WatcherConfig,
    event_tx: mpsc::UnboundedSender<String>,
) {
    // Single X11 watcher handles both workspace and focus (same connection, same event mask)
    if config.workspace || config.window_focus {
        info!(
            workspace = config.workspace,
            window_focus = config.window_focus,
            "X11 property watcher starting"
        );
        let tx = event_tx.clone();
        tokio::spawn(async move {
            if let Err(e) = x11_property_watcher(tx, config).await {
                error!(error = %e, "X11 property watcher failed");
            }
        });
    }
}

/// Start semantic watchers with rule-based event resolution
///
/// Enhanced version that queries window information and applies rules
/// to determine which semantic events to fire.
pub fn start_semantic_watchers(
    config: WatcherConfig,
    sfx_config: Arc<Config>,
    class_matcher: Arc<ClassMatcher>,
    event_tx: mpsc::UnboundedSender<String>,
) {
    if config.workspace || config.window_focus {
        info!(
            workspace = config.workspace,
            window_focus = config.window_focus,
            has_rules = sfx_config.has_semantic_rules(),
            "X11 semantic property watcher starting"
        );
        let tx = event_tx.clone();
        tokio::spawn(async move {
            if let Err(e) = x11_semantic_property_watcher(tx, config, sfx_config, class_matcher).await {
                error!(error = %e, "X11 semantic property watcher failed");
            }
        });
    }
}

/// Unified X11 property watcher for root window events (simple mode)
///
/// Watches multiple properties on the root window:
///   - _NET_CURRENT_DESKTOP: workspace switches
///   - _NET_ACTIVE_WINDOW: window focus changes
///
/// Single connection, single event loop - more efficient than separate watchers.
/// Includes retry logic for robustness during startup.
async fn x11_property_watcher(
    event_tx: mpsc::UnboundedSender<String>,
    config: WatcherConfig,
) -> anyhow::Result<()> {
    const MAX_RETRIES: u32 = 5;
    let mut attempt = 0;

    loop {
        let tx = event_tx.clone();
        let cfg = config.clone();

        let result = tokio::task::spawn_blocking(move || {
            x11_property_watcher_blocking(tx, cfg)
        })
        .await?;

        match result {
            Ok(()) => {
                info!("X11 simple watcher exited cleanly");
                break Ok(());
            }
            Err(e) => {
                attempt += 1;
                if attempt > MAX_RETRIES {
                    error!(
                        error = %e,
                        attempts = attempt,
                        "X11 simple watcher failed after max retries"
                    );
                    break Err(e);
                }

                let delay_secs = 1u64 << (attempt - 1);
                warn!(
                    error = %e,
                    attempt = attempt,
                    retry_in_secs = delay_secs,
                    "X11 simple watcher failed, will retry"
                );
                tokio::time::sleep(std::time::Duration::from_secs(delay_secs)).await;
            }
        }
    }
}

/// Semantic X11 property watcher with rule-based event resolution
///
/// Includes retry logic: if X11 connection fails, retries up to 5 times
/// with exponential backoff (1s, 2s, 4s, 8s, 16s). This handles cases where
/// moo starts before X11 is fully ready.
async fn x11_semantic_property_watcher(
    event_tx: mpsc::UnboundedSender<String>,
    config: WatcherConfig,
    sfx_config: Arc<Config>,
    class_matcher: Arc<ClassMatcher>,
) -> anyhow::Result<()> {
    const MAX_RETRIES: u32 = 5;
    let mut attempt = 0;

    loop {
        let tx = event_tx.clone();
        let cfg = config.clone();
        let sfx = sfx_config.clone();
        let matcher = class_matcher.clone();

        let result = tokio::task::spawn_blocking(move || {
            x11_semantic_property_watcher_blocking(tx, cfg, sfx, matcher)
        })
        .await?;

        match result {
            Ok(()) => {
                // Clean exit (channel closed) - don't retry
                info!("X11 watcher exited cleanly");
                break Ok(());
            }
            Err(e) => {
                attempt += 1;
                if attempt > MAX_RETRIES {
                    error!(
                        error = %e,
                        attempts = attempt,
                        "X11 watcher failed after max retries, giving up"
                    );
                    break Err(e);
                }

                let delay_secs = 1u64 << (attempt - 1); // 1, 2, 4, 8, 16
                warn!(
                    error = %e,
                    attempt = attempt,
                    retry_in_secs = delay_secs,
                    "X11 watcher failed, will retry"
                );
                tokio::time::sleep(std::time::Duration::from_secs(delay_secs)).await;
            }
        }
    }
}

/// Blocking implementation of X11 property watcher (simple mode)
fn x11_property_watcher_blocking(
    event_tx: mpsc::UnboundedSender<String>,
    config: WatcherConfig,
) -> anyhow::Result<()> {
    use std::time::{Duration, Instant};

    // Connect to X11 display
    let (conn, screen_num) = x11rb::connect(None)?;
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;

    // Intern atoms for properties we care about
    let desktop_atom = if config.workspace {
        Some(conn.intern_atom(false, b"_NET_CURRENT_DESKTOP")?.reply()?.atom)
    } else {
        None
    };

    let active_window_atom = if config.window_focus {
        Some(conn.intern_atom(false, b"_NET_ACTIVE_WINDOW")?.reply()?.atom)
    } else {
        None
    };

    // Subscribe to PropertyNotify events on root window
    conn.change_window_attributes(
        root,
        &xproto::ChangeWindowAttributesAux::new()
            .event_mask(xproto::EventMask::PROPERTY_CHANGE),
    )?;
    conn.flush()?;

    debug!(
        ?desktop_atom,
        ?active_window_atom,
        root = root,
        "X11 property watcher ready"
    );

    // Track current values to avoid duplicate events
    let mut current_desktop: Option<u32> = None;
    let mut current_window: Option<u32> = None;

    // Debounce: suppress window_focus if workspace_switch just fired
    // (workspace switches always change active window too)
    let mut last_workspace_switch: Option<Instant> = None;
    let debounce_window = Duration::from_millis(50);

    // Read initial values (don't fire events on startup)
    if let Some(atom) = desktop_atom {
        if let Ok(reply) = conn.get_property(false, root, atom, xproto::AtomEnum::CARDINAL, 0, 1)?.reply() {
            current_desktop = reply.value32().and_then(|mut v| v.next());
        }
    }
    if let Some(atom) = active_window_atom {
        if let Ok(reply) = conn.get_property(false, root, atom, xproto::AtomEnum::WINDOW, 0, 1)?.reply() {
            current_window = reply.value32().and_then(|mut v| v.next());
        }
    }

    // Event loop - fire immediately on PropertyNotify, then update tracking
    // This minimizes latency by not doing sync property reads before firing
    loop {
        let event = conn.wait_for_event()?;

        if let Event::PropertyNotify(prop_event) = event {
            // Workspace change - fire FIRST, then update tracking
            if Some(prop_event.atom) == desktop_atom {
                // Fire immediately - sound dedupe will handle rapid events
                debug!("Workspace PropertyNotify");
                last_workspace_switch = Some(Instant::now());
                if event_tx.send(config.workspace_event.clone()).is_err() {
                    warn!("Event channel closed");
                    break;
                }

                // Update tracking in background (for logging/debugging only)
                if let Ok(reply) = conn.get_property(false, root, prop_event.atom, xproto::AtomEnum::CARDINAL, 0, 1)?.reply() {
                    current_desktop = reply.value32().and_then(|mut v| v.next());
                }
            }

            // Window focus change
            if Some(prop_event.atom) == active_window_atom {
                // Check debounce BEFORE firing (workspace switch suppresses focus)
                let debounced = last_workspace_switch
                    .map_or(false, |t| t.elapsed() < debounce_window);

                if !debounced {
                    // Read value to check if it's a real focus (not unfocus to 0)
                    if let Ok(reply) = conn.get_property(false, root, prop_event.atom, xproto::AtomEnum::WINDOW, 0, 1)?.reply() {
                        if let Some(window) = reply.value32().and_then(|mut v| v.next()) {
                            let changed = current_window.map_or(true, |prev| prev != window);
                            current_window = Some(window);

                            if changed && window != 0 {
                                debug!(window = window, "Window focus changed");
                                if event_tx.send(config.window_focus_event.clone()).is_err() {
                                    warn!("Event channel closed");
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(())
}

/// Blocking implementation of X11 semantic property watcher
///
/// Enhanced version that queries window information and applies rules
/// to generate semantic events like "workspace_switch:browsers" or "workspace_switch:empty"
fn x11_semantic_property_watcher_blocking(
    event_tx: mpsc::UnboundedSender<String>,
    config: WatcherConfig,
    sfx_config: Arc<Config>,
    class_matcher: Arc<ClassMatcher>,
) -> anyhow::Result<()> {
    use std::time::{Duration, Instant};

    // Connect to X11 display
    let (conn, screen_num) = x11rb::connect(None)?;
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;

    // Intern all atoms we need
    let atoms = X11Atoms::intern(&conn)?;

    // Subscribe to PropertyNotify events on root window
    conn.change_window_attributes(
        root,
        &xproto::ChangeWindowAttributesAux::new()
            .event_mask(xproto::EventMask::PROPERTY_CHANGE),
    )?;
    conn.flush()?;

    debug!(
        ?atoms,
        root = root,
        "X11 semantic property watcher ready"
    );

    // Track current values to avoid duplicate events
    let mut current_desktop: Option<u32> = None;
    let mut current_window: Option<u32> = None;
    // Track window class/alias for same-class suppression
    let mut current_window_class: Option<String> = None;
    let mut current_window_alias: Option<String> = None;

    // Debounce: suppress window_focus if workspace_switch just fired
    let mut last_workspace_switch: Option<Instant> = None;
    let debounce_window = Duration::from_millis(50);

    // Read initial values (don't fire events on startup)
    current_desktop = get_current_desktop(&conn, root, atoms.net_current_desktop);
    if let Some(atom) = atoms.net_active_window {
        if let Ok(reply) = conn.get_property(false, root, atom, xproto::AtomEnum::WINDOW, 0, 1)?.reply() {
            current_window = reply.value32().and_then(|mut v| v.next());
        }
    }

    info!(
        current_desktop = ?current_desktop,
        has_semantic_rules = sfx_config.has_semantic_rules(),
        "X11 semantic watcher initialized"
    );

    // Event loop
    loop {
        let event = conn.wait_for_event()?;

        if let Event::PropertyNotify(prop_event) = event {
            // Workspace change
            if Some(prop_event.atom) == atoms.net_current_desktop && config.workspace {
                last_workspace_switch = Some(Instant::now());

                // Get new workspace number
                let new_desktop = get_current_desktop(&conn, root, atoms.net_current_desktop);
                debug!(old = ?current_desktop, new = ?new_desktop, "Workspace changed");

                if let Some(desktop) = new_desktop {
                    // Query workspace state (windows, classes, minimized count)
                    let ws_state = get_workspace_state(
                        &conn,
                        root,
                        desktop,
                        &atoms,
                    );

                    trace!(
                        desktop = desktop,
                        total = ws_state.total_windows,
                        minimized = ws_state.minimized_count,
                        visible_classes = ?ws_state.visible_classes,
                        is_obscured = ws_state.is_obscured(),
                        "Workspace state"
                    );

                    // Resolve which event to fire using rules
                    let (event_type, mapping) = sfx_config.resolve_workspace_event(
                        &ws_state.visible_classes,
                        ws_state.is_obscured(),
                        &class_matcher,
                    );

                    // Build event name
                    let event_name = match &event_type {
                        WorkspaceEvent::Default => config.workspace_event.clone(),
                        WorkspaceEvent::Empty => format!("{}:empty", config.workspace_event),
                        WorkspaceEvent::Obscured => format!("{}:obscured", config.workspace_event),
                        WorkspaceEvent::Populated => format!("{}:populated", config.workspace_event),
                        WorkspaceEvent::ClassMatch(alias) => format!("{}:{}", config.workspace_event, alias),
                    };

                    debug!(
                        event = %event_name,
                        event_type = ?event_type,
                        has_override = mapping.is_some(),
                        "Firing semantic workspace event"
                    );

                    if event_tx.send(event_name).is_err() {
                        warn!("Event channel closed");
                        break;
                    }

                    current_desktop = new_desktop;
                }
            }

            // Window focus change
            if Some(prop_event.atom) == atoms.net_active_window && config.window_focus {
                let debounced = last_workspace_switch
                    .map_or(false, |t| t.elapsed() < debounce_window);

                if !debounced {
                    if let Ok(reply) = conn.get_property(
                        false, root, prop_event.atom, xproto::AtomEnum::WINDOW, 0, 1
                    )?.reply() {
                        if let Some(window) = reply.value32().and_then(|mut v| v.next()) {
                            let changed = current_window.map_or(true, |prev| prev != window);
                            current_window = Some(window);

                            if changed && window != 0 {
                                // Get window class for the focused window
                                let wm_class = get_window_class(&conn, window, atoms.wm_class);

                                // Resolve alias for class-based matching
                                let alias = wm_class.as_deref()
                                    .and_then(|c| class_matcher.match_class(c))
                                    .map(|s| s.to_string());

                                // Check same-class/alias suppression (compare to PREVIOUS class)
                                let prev_class = current_window_class.clone();
                                let prev_alias = current_window_alias.clone();

                                let suppress = {
                                    let same_alias = sfx_config.rules.window_focus.suppress_same_alias
                                        && alias.is_some()
                                        && alias == prev_alias;
                                    let same_class = sfx_config.rules.window_focus.suppress_same_class
                                        && wm_class.is_some()
                                        && wm_class == prev_class;
                                    same_alias || same_class
                                };

                                // Update tracking state
                                current_window_class = wm_class.clone();
                                current_window_alias = alias;

                                if suppress {
                                    trace!(
                                        window = window,
                                        class = ?wm_class,
                                        prev_class = ?prev_class,
                                        "Suppressed focus event (same class/alias)"
                                    );
                                    continue;
                                }

                                trace!(window = window, class = ?wm_class, "Window focus");

                                // Resolve which event to fire
                                let (event_type, _mapping) = sfx_config.resolve_window_focus_event(
                                    wm_class.as_deref(),
                                    &class_matcher,
                                );

                                // Build event name
                                let event_name = match &event_type {
                                    WindowFocusEvent::Default => config.window_focus_event.clone(),
                                    WindowFocusEvent::ClassMatch(alias) => {
                                        format!("{}:{}", config.window_focus_event, alias)
                                    }
                                };

                                debug!(
                                    event = %event_name,
                                    window = window,
                                    class = ?wm_class,
                                    "Firing semantic focus event"
                                );

                                if event_tx.send(event_name).is_err() {
                                    warn!("Event channel closed");
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(())
}

/// Collection of X11 atoms used for property queries
#[derive(Debug)]
struct X11Atoms {
    net_current_desktop: Option<Atom>,
    net_active_window: Option<Atom>,
    net_client_list: Option<Atom>,
    net_wm_desktop: Option<Atom>,
    wm_class: Option<Atom>,
    net_wm_state: Option<Atom>,
    net_wm_state_hidden: Option<Atom>,
}

impl X11Atoms {
    fn intern(conn: &impl Connection) -> anyhow::Result<Self> {
        Ok(Self {
            net_current_desktop: Some(conn.intern_atom(false, b"_NET_CURRENT_DESKTOP")?.reply()?.atom),
            net_active_window: Some(conn.intern_atom(false, b"_NET_ACTIVE_WINDOW")?.reply()?.atom),
            net_client_list: Some(conn.intern_atom(false, b"_NET_CLIENT_LIST")?.reply()?.atom),
            net_wm_desktop: Some(conn.intern_atom(false, b"_NET_WM_DESKTOP")?.reply()?.atom),
            wm_class: Some(conn.intern_atom(false, b"WM_CLASS")?.reply()?.atom),
            net_wm_state: Some(conn.intern_atom(false, b"_NET_WM_STATE")?.reply()?.atom),
            net_wm_state_hidden: Some(conn.intern_atom(false, b"_NET_WM_STATE_HIDDEN")?.reply()?.atom),
        })
    }
}

/// Get current desktop number
fn get_current_desktop(conn: &impl Connection, root: Window, atom: Option<Atom>) -> Option<u32> {
    let atom = atom?;
    conn.get_property(false, root, atom, xproto::AtomEnum::CARDINAL, 0, 1)
        .ok()?
        .reply()
        .ok()?
        .value32()
        .and_then(|mut v| v.next())
}

/// Get WM_CLASS for a window
///
/// Returns the instance name (first string) which is typically the application class.
fn get_window_class(conn: &impl Connection, window: Window, atom: Option<Atom>) -> Option<String> {
    let atom = atom?;
    let reply = conn.get_property(false, window, atom, xproto::AtomEnum::STRING, 0, 256)
        .ok()?
        .reply()
        .ok()?;

    // WM_CLASS is two null-terminated strings: instance\0class\0
    // We want the second one (class) as it's more stable
    let value = reply.value;
    if value.is_empty() {
        return None;
    }

    // Find the second string (after first null byte)
    let mut parts = value.split(|&b| b == 0);
    let _instance = parts.next(); // Skip instance name
    let class = parts.next()?;

    if class.is_empty() {
        // Fall back to instance name if class is empty
        let instance = value.split(|&b| b == 0).next()?;
        String::from_utf8(instance.to_vec()).ok()
    } else {
        String::from_utf8(class.to_vec()).ok()
    }
}

/// Workspace state returned from window queries
struct WorkspaceState {
    /// Classes of visible (non-minimized) windows
    visible_classes: Vec<String>,
    /// Total number of windows on workspace (including minimized)
    total_windows: usize,
    /// Number of minimized (hidden) windows
    minimized_count: usize,
}

impl WorkspaceState {
    /// Check if workspace is completely empty (no windows)
    fn is_empty(&self) -> bool {
        self.total_windows == 0
    }

    /// Check if workspace is obscured (has windows but all minimized - the fog)
    fn is_obscured(&self) -> bool {
        self.total_windows > 0 && self.minimized_count == self.total_windows
    }
}

/// Check if a window has the HIDDEN state (minimized)
fn is_window_hidden(conn: &impl Connection, window: Window, atoms: &X11Atoms) -> bool {
    let state_atom = match atoms.net_wm_state {
        Some(a) => a,
        None => return false,
    };
    let hidden_atom = match atoms.net_wm_state_hidden {
        Some(a) => a,
        None => return false,
    };

    let reply = match conn.get_property(false, window, state_atom, xproto::AtomEnum::ATOM, 0, 32) {
        Ok(cookie) => match cookie.reply() {
            Ok(r) => r,
            Err(_) => return false,
        },
        Err(_) => return false,
    };

    // Check if _NET_WM_STATE_HIDDEN is in the state list
    if let Some(atoms_iter) = reply.value32() {
        for atom in atoms_iter {
            if atom == hidden_atom {
                return true;
            }
        }
    }
    false
}

/// Get workspace state: visible classes, total windows, and minimized count
///
/// Queries _NET_CLIENT_LIST for all windows, filters by _NET_WM_DESKTOP,
/// and returns state information about the workspace.
fn get_workspace_state(
    conn: &impl Connection,
    root: Window,
    target_desktop: u32,
    atoms: &X11Atoms,
) -> WorkspaceState {
    let mut state = WorkspaceState {
        visible_classes: Vec::new(),
        total_windows: 0,
        minimized_count: 0,
    };

    // Get client list
    let client_list_atom = match atoms.net_client_list {
        Some(a) => a,
        None => return state,
    };

    let desktop_atom = match atoms.net_wm_desktop {
        Some(a) => a,
        None => return state,
    };

    let reply = match conn.get_property(false, root, client_list_atom, xproto::AtomEnum::WINDOW, 0, 1024) {
        Ok(cookie) => match cookie.reply() {
            Ok(r) => r,
            Err(_) => return state,
        },
        Err(_) => return state,
    };

    let windows: Vec<Window> = match reply.value32() {
        Some(iter) => iter.collect(),
        None => return state,
    };

    // Filter windows by desktop and collect their state
    for window in windows {
        // Get window's desktop
        let window_desktop = match conn.get_property(
            false, window, desktop_atom, xproto::AtomEnum::CARDINAL, 0, 1
        ) {
            Ok(cookie) => match cookie.reply() {
                Ok(r) => r.value32().and_then(|mut v| v.next()),
                Err(_) => continue,
            },
            Err(_) => continue,
        };

        // Check if window is on target desktop (or sticky: 0xFFFFFFFF)
        match window_desktop {
            Some(d) if d == target_desktop || d == 0xFFFFFFFF => {
                state.total_windows += 1;

                // Check if window is minimized
                let is_hidden = is_window_hidden(conn, window, atoms);
                if is_hidden {
                    state.minimized_count += 1;
                } else {
                    // Window is visible, get its class
                    if let Some(class) = get_window_class(conn, window, atoms.wm_class) {
                        if !class.is_empty() {
                            state.visible_classes.push(class);
                        }
                    }
                }
            }
            _ => continue,
        }
    }

    state
}
