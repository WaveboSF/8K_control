//! Whether the app may rest. On a phone it goes on in the background for a while; then it should leave the network and the battery alone,
//! unless a film or the switching of the devices still needs it. On a computer it never rests.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static HIDDEN: AtomicBool = AtomicBool::new(false);
static NEEDED: AtomicBool = AtomicBool::new(false);

/// The phone shows something else.
#[cfg(target_os = "android")]
pub fn hidden(now: bool) {
    HIDDEN.store(now, Relaxed);
}

/// A film runs, or devices are being switched.
pub fn needed(now: bool) {
    NEEDED.store(now, Relaxed);
}

pub fn rests() -> bool {
    HIDDEN.load(Relaxed) && !NEEDED.load(Relaxed)
}
