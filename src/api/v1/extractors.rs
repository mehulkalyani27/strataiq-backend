use axum::{extract::FromRequestParts, http::request::Parts};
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
