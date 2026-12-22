//! Time from `main` to the first drawn window, for `--startup-times`.

use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();

/// Starts the clock. Without this call [`step`] does nothing.
pub fn measure() {
    let _ = START.set(Instant::now());
}

/// Says that `name` is done.
pub fn step(name: &str) {
    if let Some(start) = START.get() {
        eprintln!("{:7.1} ms  {name}", start.elapsed().as_secs_f64() * 1e3);
    }
}
