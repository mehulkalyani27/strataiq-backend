use axum::{
    body::Bytes,
    extract::{multipart::Field, FromRequestParts},
    http::request::Parts,
};
use uuid::Uuid;

use crate::error::AppError;

pub const TENANT_HEADER: &str = "x-tenant-id";

/// Placeholder for authenticated tenant resolution: reads `X-Tenant-Id` until auth is wired.
#[derive(Debug, Clone, Copy)]
pub struct TenantId(pub Uuid);

#[axum::async_trait]
impl<S: Send + Sync> FromRequestParts<S> for TenantId {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .headers
            .get(TENANT_HEADER)
            .and_then(|value| value.to_str().ok())
            .and_then(|raw| Uuid::parse_str(raw).ok())
            .map(TenantId)
            .ok_or_else(|| {
                AppError::BadRequest(format!("missing or invalid {TENANT_HEADER} header"))
            })
    }
}

/// Reads a multipart `file` part; a part without a filename is rejected instead of stored under an empty name.
pub async fn read_file_field(field: Field<'_>) -> Result<(String, Bytes), AppError> {
    let filename = field
        .file_name()
        .map(str::to_owned)
        .filter(|name| !name.trim().is_empty())
        .ok_or_else(|| AppError::BadRequest("the file part has no filename".to_owned()))?;
    let data = field
        .bytes()
        .await
        .map_err(|e| AppError::BadRequest(format!("invalid multipart body: {e}")))?;
    Ok((filename, data))
}
