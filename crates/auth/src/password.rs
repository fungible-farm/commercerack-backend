//! argon2id (RustCrypto defaults: m=19MiB, t=2, p=1 — OWASP baseline).

use argon2::Argon2;
use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use commercerack_core::Error;

pub const MIN_LEN: usize = 10;
/// Cap input so an unauthenticated caller can't make Argon2 chew arbitrarily large bodies.
pub const MAX_LEN: usize = 128;

/// PHC string, e.g. `$argon2id$v=19$m=19456,t=2,p=1$…`.
pub fn hash(password: &str) -> Result<String, Error> {
    if password.chars().count() < MIN_LEN {
        return Err(Error::invalid(format!(
            "password must be at least {MIN_LEN} characters"
        )));
    }
    if password.chars().count() > MAX_LEN {
        return Err(Error::invalid(format!(
            "password must be at most {MAX_LEN} characters"
        )));
    }
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| Error::Internal(e.to_string()))
}

/// `false` for wrong password or malformed hash. `None` hash still burns one verify (timing parity).
#[must_use]
pub fn verify(password: &str, phc: Option<&str>) -> bool {
    // 🤓 fixed dummy hash so unknown-email logins cost the same as wrong-password logins
    const DUMMY: &str = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$Q9c3DWo2r5dVdB3E2t4u+WqXGJ3FnpBJ0x1Yd7OgEJw";
    if password.len() > MAX_LEN * 4 {
        return false; // > MAX_LEN chars can never have been hashed; skip the Argon2 cost
    }
    let target = phc.unwrap_or(DUMMY);
    let ok = PasswordHash::new(target).is_ok_and(|h| {
        Argon2::default()
            .verify_password(password.as_bytes(), &h)
            .is_ok()
    });
    ok && phc.is_some()
}

#[cfg(test)]
mod tests {
    #[test]
    fn roundtrip_and_reject() {
        let h = super::hash("correct horse battery").expect("hash");
        assert!(h.starts_with("$argon2id$"));
        assert!(super::verify("correct horse battery", Some(&h)));
        assert!(!super::verify("wrong password!!", Some(&h)));
        assert!(!super::verify("correct horse battery", None));
        assert!(super::hash("short").is_err());
        assert!(super::hash(&"x".repeat(super::MAX_LEN + 1)).is_err());
        assert!(!super::verify(
            &"x".repeat(super::MAX_LEN * 4 + 1),
            Some(&h)
        ));
    }
}
