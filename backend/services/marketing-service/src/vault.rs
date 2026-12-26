//! Keys of the company's accounts are kept encrypted (AES-256-GCM), and
//! notices from outside are checked by their signature.

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use aws_lc_rs::{hmac, rand};
use serde_json::Value;

#[derive(Clone)]
pub struct Vault([u8; 32]);

impl Vault {
    /// The key comes from the services' shared secret. When that changes, the
    /// accounts have to be connected again.
    pub fn new(secret: &str) -> Self {
        let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes()), b"marketing accounts v1");
        Self(tag.as_ref().try_into().expect("SHA-256 has 32 bytes"))
    }

    pub fn lock(&self, provider: &str, v: &Value) -> Vec<u8> {
        let key = RandomizedNonceKey::new(&AES_256_GCM, &self.0).expect("32-byte key");
        let mut data = v.to_string().into_bytes();
        let nonce = key.seal_in_place_append_tag(Aad::from(provider.as_bytes()), &mut data).expect("encryption");
        [nonce.as_ref().as_slice(), &data].concat()
    }

    pub fn open(&self, provider: &str, sealed: &[u8]) -> Option<Value> {
        let (nonce, data) = sealed.split_at_checked(NONCE_LEN)?;
        let key = RandomizedNonceKey::new(&AES_256_GCM, &self.0).ok()?;
        let mut data = data.to_vec();
        let plain = key.open_in_place(Nonce::try_assume_unique_for_key(nonce).ok()?, Aad::from(provider.as_bytes()), &mut data).ok()?;
        serde_json::from_slice(plain).ok()
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A long random word for addresses only the other side should know.
pub fn random_word() -> String {
    let mut b = [0u8; 24];
    rand::fill(&mut b).expect("system randomness");
    hex(&b)
}

pub fn sign(secret: &str, data: &[u8]) -> String {
    hex(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes()), data).as_ref())
}

pub fn same(a: &str, b: &str) -> bool {
    !b.is_empty() && aws_lc_rs::constant_time::verify_slices_are_equal(a.as_bytes(), b.as_bytes()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn locks_and_opens() {
        let v = Vault::new("a shared secret of the services, long");
        let sealed = v.lock("meta", &json!({ "token": "t" }));
        assert!(!sealed.windows(5).any(|w| w == b"token"));
        assert_eq!(v.open("meta", &sealed).unwrap()["token"], "t");
        assert!(v.open("google", &sealed).is_none());
        assert!(Vault::new("another secret").open("meta", &sealed).is_none());
        assert!(v.open("meta", b"short").is_none());
        assert!(same("a", "a") && !same("a", "b") && !same("", ""));
        // RFC 4231, test case 2
        assert_eq!(sign("Jefe", b"what do ya want for nothing?"), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    }
}
