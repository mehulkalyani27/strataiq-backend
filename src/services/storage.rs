use crate::error::AppResult;

pub trait ObjectStorage {
    fn presign_upload(&self, key: &str, expires_secs: u64) -> AppResult<String>;
    fn signed_cdn_cookie(&self, path_prefix: &str, expires_secs: u64) -> AppResult<String>;
}
