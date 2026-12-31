//! Password hashing with bcrypt. It is slow on purpose, so the async functions
//! run it outside the async workers, and only a few at once.

use std::sync::Arc;

use actix_web::web;
use tokio::sync::Semaphore;

use crate::AuthError;

/// A valid hash with the same cost as [`hash`], of a discarded password.
const DUMMY_HASH: &str = "$2b$12$JIGF.81qNUVCL2bc8iJVOO3r5/.S.OM5RIXPZatT8B42KZ2uAbUfG";

pub(crate) fn hash(password: &str) -> Result<String, AuthError> {
    Ok(bcrypt::hash(password, bcrypt::DEFAULT_COST)?)
}

pub(crate) fn verify(password: &str, hash: &str) -> Result<bool, AuthError> {
    Ok(bcrypt::verify(password, hash)?)
}

/// Hashes and checks passwords, only so many at once. The others wait for their turn.
pub(crate) struct Passwords {
    slots: Arc<Semaphore>,
}

impl Passwords {
    pub fn new(at_once: usize) -> Self {
        let slots = Semaphore::new(at_once.min(Semaphore::MAX_PERMITS));
        Self {
            slots: Arc::new(slots),
        }
    }

    pub async fn hash(&self, password: &str) -> Result<String, AuthError> {
        let password = password.to_string();
        self.run(move || hash(&password)).await?
    }

    /// Checks a password. Without a hash the answer is `false` after the same time,
    /// so timing does not reveal which users exist.
    pub async fn verify(
        &self,
        password: &str,
        stored_hash: Option<&str>,
    ) -> Result<bool, AuthError> {
        let password = password.to_string();
        let exists = stored_hash.is_some();
        let stored_hash = stored_hash.unwrap_or(DUMMY_HASH).to_string();
        let matches = self.run(move || verify(&password, &stored_hash)).await??;
        Ok(exists && matches)
    }

    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, AuthError> {
        let slot = self.slots.clone().acquire_owned().await;
        let slot = slot.map_err(|e| AuthError::Internal(e.to_string()))?;
        web::block(move || {
            // Kept in here, because the work goes on even if the client disconnects.
            let _slot = slot;
            work()
        })
        .await
        .map_err(|e| AuthError::Internal(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use actix_web::rt;
    use futures_util::future::join_all;

    use super::*;

    #[test]
    fn password_round_trip() {
        let stored = hash("secret").unwrap();
        assert!(verify("secret", &stored).unwrap());
        assert!(!verify("other", &stored).unwrap());
        // "$2b$12$": the dummy must have the same algorithm and cost.
        assert_eq!(stored[..7], DUMMY_HASH[..7]);
        assert!(!verify("secret", DUMMY_HASH).unwrap());
    }

    #[actix_web::test]
    async fn missing_users_never_match() {
        let passwords = Passwords::new(1);
        assert!(!passwords.verify("secret", None).await.unwrap());
    }

    #[actix_web::test]
    async fn only_so_many_run_at_once() {
        let passwords = Passwords::new(2);
        let (running, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let work = || {
            let (running, most) = (running.clone(), most.clone());
            move || {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(20));
                running.fetch_sub(1, Ordering::SeqCst);
            }
        };
        let done = join_all((0..8).map(|_| passwords.run(work()))).await;
        assert!(done.iter().all(Result::is_ok));
        assert_eq!(most.load(Ordering::SeqCst), 2);
    }

    #[actix_web::test]
    async fn disconnecting_does_not_free_a_slot_early() {
        let passwords = Arc::new(Passwords::new(1));
        let (started, has_started) = mpsc::channel();
        let (finish, may_finish) = mpsc::channel::<()>();
        let request = rt::spawn({
            let passwords = passwords.clone();
            async move {
                let work = move || {
                    started.send(()).unwrap();
                    let _ = may_finish.recv();
                };
                passwords.run(work).await
            }
        });
        while has_started.try_recv().is_err() {
            rt::time::sleep(Duration::from_millis(1)).await;
        }
        request.abort();
        assert!(request.await.is_err());
        assert_eq!(passwords.slots.available_permits(), 0);

        finish.send(()).unwrap();
        assert!(passwords.run(|| ()).await.is_ok());
    }
}
