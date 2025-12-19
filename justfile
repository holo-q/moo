# moo - Sound effects daemon

# Install moo binary to ~/.cargo/bin (with GUI)
install:
    cargo install --path . --features gtk-gui

# Install without GUI (lighter build)
install-minimal:
    cargo install --path .

# Build release (with GUI)
build:
    cargo build --release --features gtk-gui

# Build minimal (no GUI)
build-minimal:
    cargo build --release

# Run tests
test:
    cargo test

# Check types
check:
    cargo check --features gtk-gui

# Clean build artifacts
clean:
    cargo clean

# Run GUI (for testing)
gui:
    cargo run --features gtk-gui -- gui
