//! Keys of the connected accounts are kept encrypted (AES-256-GCM).

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use aws_lc_rs::hmac;
use serde_json::Value;

#[derive(Clone)]
pub struct Vault([u8; 32]);

impl Vault {
    /// The key comes from the services' shared secret. When that changes, the
    /// accounts have to be connected again.
    pub fn new(secret: &str) -> Self {
        let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes()), b"help accounts v1");
        Self(tag.as_ref().try_into().expect("SHA-256 has 32 bytes"))
    }

    pub fn lock(&self, channel: &str, v: &Value) -> Vec<u8> {
        let key = RandomizedNonceKey::new(&AES_256_GCM, &self.0).expect("32-byte key");
        let mut data = v.to_string().into_bytes();
        let nonce = key.seal_in_place_append_tag(Aad::from(channel.as_bytes()), &mut data).expect("encryption");
        [nonce.as_ref().as_slice(), &data].concat()
    }

    pub fn open(&self, channel: &str, sealed: &[u8]) -> Option<Value> {
        let (nonce, data) = sealed.split_at_checked(NONCE_LEN)?;
        let key = RandomizedNonceKey::new(&AES_256_GCM, &self.0).ok()?;
        let mut data = data.to_vec();
        let plain = key.open_in_place(Nonce::try_assume_unique_for_key(nonce).ok()?, Aad::from(channel.as_bytes()), &mut data).ok()?;
        serde_json::from_slice(plain).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn locks_and_opens() {
        let v = Vault::new("a shared secret of the services, long");
        let sealed = v.lock("email", &json!({ "password": "p" }));
        assert!(!sealed.windows(8).any(|w| w == b"password"));
        assert_eq!(v.open("email", &sealed).unwrap()["password"], "p");
        assert!(v.open("whatsapp", &sealed).is_none());
        assert!(Vault::new("another secret").open("email", &sealed).is_none());
        assert!(v.open("email", b"short").is_none());
    }
}
