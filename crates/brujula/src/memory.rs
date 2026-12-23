// SPDX-License-Identifier: GPL-3.0-or-later
//! Giving memory back. The C library keeps what the program frees for the next time it is asked
//! for; after a job that takes hundreds of megabytes once (compiling the filter lists) that next
//! time never comes, and the browser stayed that big until it was closed.

use nodalia_gtk::gtk::gio;

/// Returns the memory that is free but still held to the system, off the main thread: other
/// threads go on working meanwhile.
pub fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    drop(gio::spawn_blocking(|| {
        // SAFETY: `malloc_trim` takes no pointers and may be called from any thread.
        unsafe { libc::malloc_trim(0) };
    }));
}
