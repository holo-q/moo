//! Client module - send messages to the daemon via Unix socket
//!
//! The client sends fire-and-forget messages to minimize latency.
//! For commands that need responses (status, etc.), it creates a temporary
//! socket to receive the reply.

use anyhow::{Context, Result};
use std::os::unix::net::UnixDatagram;
use std::path::PathBuf;
use std::time::Duration;

use crate::config::socket_path;

/// Send a fire-and-forget message to the daemon
///
/// This is the fast path - no response expected, returns immediately.
/// Target latency: <1ms total.
pub fn send(message: &str) -> Result<()> {
    let sock_path = socket_path();

    // Create unbound socket for sending only
    let socket = UnixDatagram::unbound()
        .context("Failed to create socket")?;

    socket.send_to(message.as_bytes(), &sock_path)
        .with_context(|| format!("Failed to send to daemon at {}", sock_path.display()))?;

    Ok(())
}

/// Send a message and wait for response
///
/// Creates a temporary socket to receive the daemon's reply.
pub fn send_recv(message: &str, timeout: Duration) -> Result<String> {
    let sock_path = socket_path();

    // Create temporary socket for bidirectional communication
    let tmp_path = temp_socket_path();
    if tmp_path.exists() {
        std::fs::remove_file(&tmp_path).ok();
    }

    let socket = UnixDatagram::bind(&tmp_path)
        .with_context(|| format!("Failed to bind temporary socket: {}", tmp_path.display()))?;

    // Clean up on drop
    let _guard = TempSocketGuard(tmp_path.clone());

    socket.set_read_timeout(Some(timeout))
        .context("Failed to set socket timeout")?;

    socket.send_to(message.as_bytes(), &sock_path)
        .with_context(|| format!("Failed to send to daemon at {}", sock_path.display()))?;

    let mut buf = [0u8; 4096];
    let len = socket.recv(&mut buf)
        .context("Failed to receive response (is daemon running?)")?;

    let response = String::from_utf8_lossy(&buf[..len]).to_string();
    Ok(response)
}

/// Check if daemon is running by checking socket existence
pub fn is_daemon_running() -> bool {
    socket_path().exists()
}

/// Generate a unique temporary socket path for this client
fn temp_socket_path() -> PathBuf {
    let runtime_dir = std::env::var("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/run/user/1000"));

    runtime_dir.join(format!("moo-client-{}.sock", std::process::id()))
}

/// Guard to clean up temporary socket on drop
struct TempSocketGuard(PathBuf);

impl Drop for TempSocketGuard {
    fn drop(&mut self) {
        std::fs::remove_file(&self.0).ok();
    }
}
