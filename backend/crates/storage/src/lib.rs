//! Storage service – stores uploaded files on local disk under a content-
//! addressed path and records their SHA-256 for audit. An S3-compatible
//! backend can replace `LocalStore` behind the same interface later.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("file too large ({0} bytes, limit {1})")]
    TooLarge(usize, usize),
    #[error("invalid path")]
    BadPath,
}

#[derive(Debug, Clone)]
pub struct Stored {
    pub id: Uuid,
    pub sha256: String,
    pub size: usize,
    /// Path relative to the storage root.
    pub relative_path: String,
}

#[derive(Debug, Clone)]
pub struct LocalStore {
    root: PathBuf,
    max_bytes: usize,
}

impl LocalStore {
    pub fn new(root: impl Into<PathBuf>, max_bytes: usize) -> Self {
        Self { root: root.into(), max_bytes }
    }

    pub async fn put(&self, bytes: &[u8], ext: &str) -> Result<Stored, StorageError> {
        if bytes.len() > self.max_bytes {
            return Err(StorageError::TooLarge(bytes.len(), self.max_bytes));
        }
        let sha = hex::encode(Sha256::digest(bytes));
        let id = Uuid::new_v4();
        let ext: String = ext.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect::<String>().to_ascii_lowercase();
        let rel = format!("{}/{}/{}.{}", &sha[..2], &sha[2..4], id, if ext.is_empty() { "bin" } else { &ext });
        let full = self.root.join(&rel);
        if let Some(dir) = full.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        tokio::fs::write(&full, bytes).await?;
        Ok(Stored { id, sha256: sha, size: bytes.len(), relative_path: rel })
    }

    fn resolve(&self, relative_path: &str) -> Result<PathBuf, StorageError> {
        let p = Path::new(relative_path);
        if p.is_absolute() || p.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
            return Err(StorageError::BadPath);
        }
        Ok(self.root.join(p))
    }

    pub async fn get(&self, relative_path: &str) -> Result<Vec<u8>, StorageError> {
        Ok(tokio::fs::read(self.resolve(relative_path)?).await?)
    }

    /// Remove a stored file. A file that is already gone is not an error.
    pub async fn remove(&self, relative_path: &str) -> Result<(), StorageError> {
        match tokio::fs::remove_file(self.resolve(relative_path)?).await {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn put_and_get() {
        let dir = std::env::temp_dir().join(format!("estimator-store-{}", Uuid::new_v4()));
        let s = LocalStore::new(&dir, 1024);
        let st = s.put(b"hello", "dxf").await.unwrap();
        assert_eq!(st.sha256, "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824");
        assert_eq!(s.get(&st.relative_path).await.unwrap(), b"hello");
        assert!(s.get("../secret").await.is_err());
        assert!(s.remove("../secret").await.is_err());
        s.remove(&st.relative_path).await.unwrap();
        s.remove(&st.relative_path).await.unwrap();
        assert!(s.get(&st.relative_path).await.is_err());
        assert!(matches!(s.put(&[0u8; 2048], "x").await, Err(StorageError::TooLarge(..))));
        let _ = std::fs::remove_dir_all(dir);
    }
}
