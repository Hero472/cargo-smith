//! What every other folder may use.

use std::sync::{Mutex, MutexGuard, PoisonError};

pub mod errors;
pub mod limiter;

/// Nothing in this crate panics while holding a lock, so poisoning can be ignored.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
