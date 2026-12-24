//! Shared web utilities: errors, guards, roles and middleware.

use std::sync::{Mutex, MutexGuard, PoisonError};

pub mod middleware;

pub mod errors;
pub mod guards;
pub mod roles;

/// Nothing in this crate panics while holding a lock, so poisoning can be ignored.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
