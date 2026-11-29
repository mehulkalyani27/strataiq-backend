use std::path::{Path, PathBuf};

use async_trait::async_trait;
use bytes::Bytes;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::{fs, io::AsyncWriteExt};
use uuid::Uuid;

use crate::{
    constants::{ALLOWED_UPLOAD_EXTENSIONS, MAX_PATH_SEGMENT_LEN, MAX_UPLOAD_BYTES},
    error::{AppError, AppResult},
};

#[derive(Debug, Clone, Serialize)]
pub struct StoredObject {
    pub relative_path: String,
    pub size_bytes: u64,
    pub sha256: String,
}

/// Storage seam: `LocalFsStorage` today; a cloud implementation can be added behind the same trait.
#[async_trait]
pub trait StorageProvider: Send + Sync + std::fmt::Debug {
    async fn store_upload(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        filename: &str,
        data: Bytes,
    ) -> AppResult<StoredObject>;

    fn resolve_artifact_path(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        version: &str,
        relative_path: &str,
    ) -> AppResult<PathBuf>;

    async fn write_bundle_file(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        version: &str,
        relative_path: &str,
        data: Bytes,
    ) -> AppResult<()>;

    fn public_artifact_url(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        version: &str,
        relative_path: &str,
    ) -> AppResult<String>;
}

/// A single path component: ASCII letters, digits, `.`, `_`, `-`; never `.`/`..` or a hidden file.
pub fn validate_segment(segment: &str) -> AppResult<&str> {
    let valid_chars = segment
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if segment.is_empty()
        || segment.len() > MAX_PATH_SEGMENT_LEN
        || !valid_chars
        || segment.starts_with('.')
    {
        return Err(AppError::BadRequest(format!(
            "invalid path segment: {segment:?}"
        )));
    }
    Ok(segment)
}

pub fn validate_relative_path(relative_path: &str) -> AppResult<Vec<&str>> {
    relative_path.split('/').map(validate_segment).collect()
}

fn validate_upload_filename(filename: &str) -> AppResult<&str> {
    validate_segment(filename)?;
    let extension = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match extension {
        Some(ext) if ALLOWED_UPLOAD_EXTENSIONS.contains(&ext.as_str()) => Ok(filename),
        _ => Err(AppError::UnsupportedMediaType(format!(
            "expected one of: {}",
            ALLOWED_UPLOAD_EXTENSIONS.join(", ")
        ))),
    }
}

#[derive(Debug, Clone)]
pub struct LocalFsStorage {
    root: PathBuf,
    public_base_url: String,
}

impl LocalFsStorage {
    pub fn new(root: PathBuf, public_base_url: String) -> Self {
        Self {
            root,
            public_base_url: public_base_url.trim_end_matches('/').to_owned(),
        }
    }

    fn project_dir(&self, tenant_id: Uuid, project_id: Uuid) -> PathBuf {
        self.root
            .join("tenants")
            .join(tenant_id.to_string())
            .join("projects")
            .join(project_id.to_string())
    }

    /// Defends against symlinks inside the storage tree that point outside the root.
    fn ensure_within_root(&self, path: &Path) -> AppResult<()> {
        let canonical = match std::fs::canonicalize(path) {
            Ok(canonical) => canonical,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                return Err(AppError::Internal(format!(
                    "cannot resolve {}: {e}",
                    path.display()
                )))
            }
        };
        let canonical_root = std::fs::canonicalize(&self.root).map_err(|e| {
            AppError::Internal(format!(
                "storage root {} is unavailable: {e}",
                self.root.display()
            ))
        })?;
        if canonical.starts_with(&canonical_root) {
            Ok(())
        } else {
            Err(AppError::BadRequest(
                "path escapes the storage root".to_owned(),
            ))
        }
    }
}

#[async_trait]
impl StorageProvider for LocalFsStorage {
    async fn store_upload(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        filename: &str,
        data: Bytes,
    ) -> AppResult<StoredObject> {
        let filename = validate_upload_filename(filename)?;
        if data.len() > MAX_UPLOAD_BYTES {
            return Err(AppError::PayloadTooLarge);
        }
        let directory = self.project_dir(tenant_id, project_id).join("uploads");
        let io_error = |e: std::io::Error| AppError::Internal(format!("storage write failed: {e}"));
        fs::create_dir_all(&directory).await.map_err(io_error)?;
        self.ensure_within_root(&directory)?;

        let final_path = directory.join(filename);
        let temp_path = directory.join(format!(".{filename}.{}.tmp", Uuid::new_v4()));
        let mut file = fs::File::create(&temp_path).await.map_err(io_error)?;
        file.write_all(&data).await.map_err(io_error)?;
        file.flush().await.map_err(io_error)?;
        drop(file);
        fs::rename(&temp_path, &final_path)
            .await
            .map_err(io_error)?;

        Ok(StoredObject {
            relative_path: format!("tenants/{tenant_id}/projects/{project_id}/uploads/{filename}"),
            size_bytes: data.len() as u64,
            sha256: hex::encode(Sha256::digest(&data)),
        })
    }

    fn resolve_artifact_path(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        version: &str,
        relative_path: &str,
    ) -> AppResult<PathBuf> {
        validate_segment(version)?;
        let mut path = self
            .project_dir(tenant_id, project_id)
            .join("bundles")
            .join(version);
        for segment in validate_relative_path(relative_path)? {
            path.push(segment);
        }
        self.ensure_within_root(&path)?;
        Ok(path)
    }

    async fn write_bundle_file(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        version: &str,
        relative_path: &str,
        data: Bytes,
    ) -> AppResult<()> {
        let target = self.resolve_artifact_path(tenant_id, project_id, version, relative_path)?;
        let io_error = |e: std::io::Error| AppError::Internal(format!("storage write failed: {e}"));
        let parent = target
            .parent()
            .ok_or_else(|| AppError::Internal("no parent directory".to_owned()))?;
        fs::create_dir_all(parent).await.map_err(io_error)?;
        let temp = parent.join(format!(".{}.tmp", Uuid::new_v4()));
        fs::write(&temp, &data).await.map_err(io_error)?;
        fs::rename(&temp, &target).await.map_err(io_error)
    }

    fn public_artifact_url(
        &self,
        tenant_id: Uuid,
        project_id: Uuid,
        version: &str,
        relative_path: &str,
    ) -> AppResult<String> {
        validate_segment(version)?;
        validate_relative_path(relative_path)?;
        Ok(format!(
            "{}/storage/tenants/{tenant_id}/projects/{project_id}/bundles/{version}/{relative_path}",
            self.public_base_url
        ))
    }
}
