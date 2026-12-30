//! Synchronous conformance gate: runs the studio's `check-conformance` so a file that is well-formed but does not
//! meet the StrataIQ profile is answered with 422 at upload instead of failing later in the queue.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Deserialize;
use tokio::{process::Command, time::timeout};
use uuid::Uuid;

use crate::error::{AppError, AppResult};

const CONFORMANCE_TIMEOUT: Duration = Duration::from_secs(200);
const EXIT_NONCONFORMING: i32 = 3;
const MAX_LISTED: usize = 20;
const STDERR_TAIL_CHARS: usize = 400;

#[derive(Debug, Deserialize)]
struct Violation {
    rule: String,
    message: String,
    #[serde(default)]
    location: String,
}

#[derive(Debug, Deserialize)]
struct Report {
    profile: String,
    violations: Vec<Violation>,
}

fn render(filename: &str, stdout: &[u8]) -> AppResult<String> {
    let text = String::from_utf8_lossy(stdout);
    let last = text
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default();
    let report: Report = serde_json::from_str(last).map_err(|error| {
        AppError::Unavailable(format!(
            "the conformance check returned an unreadable report: {error}"
        ))
    })?;
    let mut lines: Vec<String> = report
        .violations
        .iter()
        .take(MAX_LISTED)
        .map(|v| {
            let place = if v.location.is_empty() {
                String::new()
            } else {
                format!(" ({})", v.location)
            };
            format!("- [{}] {}{place}", v.rule, v.message)
        })
        .collect();
    let hidden = report.violations.len().saturating_sub(MAX_LISTED);
    if hidden > 0 {
        lines.push(format!("- ... and {hidden} more"));
    }
    Ok(format!(
        "'{filename}' does not meet the StrataIQ conformance profile '{}' ({} violation(s)):\n{}",
        report.profile,
        report.violations.len(),
        lines.join("\n")
    ))
}

fn stderr_tail(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let trimmed = text.trim();
    let skip = trimmed.chars().count().saturating_sub(STDERR_TAIL_CHARS);
    trimmed.chars().skip(skip).collect()
}

async fn run(command: &Path, scratch: &Path, filename: &str, data: &[u8]) -> AppResult<()> {
    let extension = filename
        .rsplit_once('.')
        .map_or("", |(_, extension)| extension)
        .to_ascii_lowercase();
    let path: PathBuf = scratch.join(format!("upload.{extension}"));
    tokio::fs::create_dir_all(scratch)
        .await
        .map_err(|e| AppError::Internal(format!("conformance scratch directory: {e}")))?;
    tokio::fs::write(&path, data)
        .await
        .map_err(|e| AppError::Internal(format!("conformance scratch file: {e}")))?;
    let output = timeout(
        CONFORMANCE_TIMEOUT,
        Command::new(command)
            .arg("check-conformance")
            .arg(&path)
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| AppError::Unavailable("the conformance check timed out".to_owned()))?
    .map_err(|e| AppError::Unavailable(format!("could not run the conformance check: {e}")))?;
    match output.status.code() {
        Some(0) => Ok(()),
        Some(EXIT_NONCONFORMING) => Err(AppError::UnprocessableSource(render(
            filename,
            &output.stdout,
        )?)),
        _ => Err(AppError::Unavailable(format!(
            "the conformance check failed: {}",
            stderr_tail(&output.stderr)
        ))),
    }
}

/// 422 when the file does not conform; 503 when the check itself cannot run, so nothing unchecked gets through.
pub async fn check(command: &Path, filename: &str, data: &[u8]) -> AppResult<()> {
    let scratch = std::env::temp_dir().join(format!("strataiq-conformance-{}", Uuid::new_v4()));
    let outcome = run(command, &scratch, filename, data).await;
    if let Err(error) = tokio::fs::remove_dir_all(&scratch).await {
        if error.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!(%error, "could not remove the conformance scratch directory");
        }
    }
    outcome
}
