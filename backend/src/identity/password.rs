use super::{ApiError, Result};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use rand::rngs::OsRng;
use tokio::sync::Semaphore;

// Keep each permit inside the worker even if its HTTP request is cancelled.
static SLOTS: Semaphore = Semaphore::const_new(4);
async fn work<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let permit = SLOTS.try_acquire().map_err(|_| ApiError::Busy)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        f()
    })
    .await
    .map_err(|_| ApiError::Busy)?
}

pub(super) async fn hash(password: String) -> Result<String> {
    if !(12..=256).contains(&password.len()) {
        return Err(ApiError::Invalid);
    }
    work(move || {
        Argon2::default()
            .hash_password(password.as_bytes(), &SaltString::generate(&mut OsRng))
            .map(|hash| hash.to_string())
            .map_err(|_| ApiError::Busy)
    })
    .await
}

pub(super) async fn verify(password: String, stored: Option<String>) -> Result<()> {
    // Unknown accounts incur the same Argon2id work as an incorrect password.
    const DUMMY: &str = "$argon2id$v=19$m=19456,t=2,p=1$c3VwcGx5bG9vcC1kdW1teQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    work(move || {
        let hash =
            PasswordHash::new(stored.as_deref().unwrap_or(DUMMY)).map_err(|_| ApiError::Login)?;
        if Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok()
            && stored.is_some()
        {
            Ok(())
        } else {
            Err(ApiError::Login)
        }
    })
    .await
}
