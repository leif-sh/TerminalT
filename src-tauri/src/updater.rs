use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::{diagnostics::DiagnosticLog, error::AppError};

const UPDATE_PROGRESS_EVENT: &str = "update-download-progress";
const TRUSTED_ARTIFACT_PREFIX: &str = "/leif-sh/TerminalT/releases/download/";
const MAX_UPDATE_BYTES: usize = 512 * 1024 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCandidate {
    current_version: String,
    version: String,
    date: Option<String>,
    notes: Option<String>,
    schema_migration: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateProgress {
    downloaded_bytes: usize,
    total_bytes: Option<u64>,
}

struct PreparedUpdate {
    update: Update,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct UpdateStoreInner {
    candidate: Option<Update>,
    prepared: Option<PreparedUpdate>,
}

#[derive(Default)]
pub struct UpdateStore {
    inner: Mutex<UpdateStoreInner>,
    cancelled: AtomicBool,
}

impl UpdateStore {
    pub async fn check(&self, app: &AppHandle) -> Result<Option<UpdateCandidate>, AppError> {
        self.cancelled.store(false, Ordering::Release);
        self.clear()?;
        let updater = app
            .updater_builder()
            .timeout(Duration::from_secs(15))
            .configure_client(|builder| {
                builder.redirect(reqwest::redirect::Policy::custom(|attempt| {
                    if attempt.previous().len() >= 5 {
                        attempt.stop()
                    } else if trusted_redirect_url(attempt.url().scheme(), attempt.url().host_str())
                    {
                        attempt.follow()
                    } else {
                        attempt.stop()
                    }
                }))
            })
            .build()
            .map_err(|error| map_check_error(&error.to_string()))?;
        let Some(update) = updater
            .check()
            .await
            .map_err(|error| map_check_error(&error.to_string()))?
        else {
            record(app, "update-check-current", None);
            return Ok(None);
        };
        validate_update(&update)?;
        let candidate = UpdateCandidate {
            current_version: update.current_version.clone(),
            version: update.version.clone(),
            date: update.date.map(|date| date.to_string()),
            notes: update.body.clone(),
            schema_migration: update
                .raw_json
                .get("schemaMigration")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
        };
        self.lock()?.candidate = Some(update);
        record(app, "update-check-available", None);
        Ok(Some(candidate))
    }

    pub async fn download(&self, app: &AppHandle) -> Result<(), AppError> {
        self.cancelled.store(false, Ordering::Release);
        let mut update = self.lock()?.candidate.clone().ok_or_else(|| {
            AppError::update(
                "UPDATE-DOWNLOAD-FAILED",
                "没有可下载的更新",
                "candidate missing",
                false,
            )
        })?;
        update.timeout = Some(Duration::from_secs(10 * 60));
        let expected_hash = manifest_hash(&update)?;
        let mut downloaded = 0usize;
        let bytes = update
            .download(
                |chunk, total| {
                    downloaded = downloaded.saturating_add(chunk);
                    let _ = app.emit(
                        UPDATE_PROGRESS_EVENT,
                        UpdateProgress {
                            downloaded_bytes: downloaded,
                            total_bytes: total,
                        },
                    );
                },
                || {},
            )
            .await
            .map_err(|error| map_download_error(&error.to_string()))?;
        if self.cancelled.load(Ordering::Acquire) {
            record(app, "update-download-cancelled", None);
            return Err(AppError::update(
                "UPDATE-DOWNLOAD-FAILED",
                "更新已取消",
                "download discarded after cancellation",
                true,
            ));
        }
        if bytes.len() > MAX_UPDATE_BYTES {
            return Err(AppError::update(
                "UPDATE-DOWNLOAD-FAILED",
                "更新包超过允许大小，已阻止安装",
                "update exceeds 512 MiB limit",
                false,
            ));
        }
        let actual_hash = format!("{:x}", Sha256::digest(&bytes));
        if !actual_hash.eq_ignore_ascii_case(&expected_hash) {
            record(app, "update-download-failed", Some("UPDATE-HASH-MISMATCH"));
            return Err(AppError::update(
                "UPDATE-HASH-MISMATCH",
                "更新包校验和不一致，已阻止安装",
                "downloaded artifact SHA-256 does not match manifest",
                false,
            ));
        }
        self.lock()?.prepared = Some(PreparedUpdate { update, bytes });
        record(app, "update-download-ready", None);
        Ok(())
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn take_prepared(&self) -> Result<(Update, Vec<u8>), AppError> {
        let prepared = self.lock()?.prepared.take().ok_or_else(|| {
            AppError::update(
                "UPDATE-INSTALL-FAILED",
                "更新包尚未准备好",
                "prepared update missing",
                false,
            )
        })?;
        Ok((prepared.update, prepared.bytes))
    }

    fn clear(&self) -> Result<(), AppError> {
        *self.lock()? = UpdateStoreInner::default();
        Ok(())
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, UpdateStoreInner>, AppError> {
        self.inner.lock().map_err(|_| {
            AppError::update(
                "UPDATE-CHECK-FAILED",
                "更新服务暂时不可用",
                "update store lock poisoned",
                true,
            )
        })
    }
}

pub fn install(update: Update, bytes: Vec<u8>, app: &AppHandle) -> Result<(), AppError> {
    record(app, "update-install-handoff", None);
    update.install(&bytes).map_err(|error| {
        AppError::update(
            "UPDATE-INSTALL-FAILED",
            "安装交接失败，可继续使用当前版本",
            safe_details(&error.to_string()),
            true,
        )
    })
}

fn validate_update(update: &Update) -> Result<(), AppError> {
    let current = parse_version(&update.current_version)?;
    let available = parse_version(&update.version)?;
    if available <= current {
        return Err(AppError::update(
            "UPDATE-MANIFEST-INVALID",
            "更新版本不高于当前版本",
            "downgrade or duplicate version rejected",
            false,
        ));
    }
    if !trusted_artifact_url(
        update.download_url.scheme(),
        update.download_url.host_str(),
        update.download_url.path(),
    ) {
        return Err(AppError::update(
            "UPDATE-MANIFEST-INVALID",
            "更新包来源不受信任",
            "artifact URL is outside the fixed HTTPS origin",
            false,
        ));
    }
    let minimum = update
        .raw_json
        .get("minimumDirectVersion")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| manifest_error("minimumDirectVersion missing"))?;
    if current < parse_version(minimum)? {
        return Err(AppError::update(
            "UPDATE-NOT-SUPPORTED",
            "当前版本不能直接升级，请使用完整安装包",
            "current version is below minimumDirectVersion",
            false,
        ));
    }
    manifest_hash(update)?;
    if update
        .raw_json
        .get("schemaMigration")
        .is_some_and(|value| !value.is_boolean())
    {
        return Err(manifest_error("schemaMigration must be boolean"));
    }
    Ok(())
}

fn trusted_artifact_url(scheme: &str, host: Option<&str>, path: &str) -> bool {
    scheme == "https" && host == Some("github.com") && path.starts_with(TRUSTED_ARTIFACT_PREFIX)
}

fn trusted_redirect_url(scheme: &str, host: Option<&str>) -> bool {
    scheme == "https"
        && matches!(
            host,
            Some("github.com" | "release-assets.githubusercontent.com")
        )
}

fn manifest_hash(update: &Update) -> Result<String, AppError> {
    let hash = update
        .raw_json
        .get("sha256")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| manifest_error("sha256 missing"))?;
    if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(manifest_error("sha256 invalid"));
    }
    Ok(hash.to_owned())
}

fn parse_version(version: &str) -> Result<(u64, u64, u64, u64), AppError> {
    let (core, release) = version
        .split_once('-')
        .ok_or_else(|| manifest_error("version must match MAJOR.MINOR.PATCH-N"))?;
    let mut parts = core.split('.');
    let parsed = (
        parts.next().and_then(|value| value.parse().ok()),
        parts.next().and_then(|value| value.parse().ok()),
        parts.next().and_then(|value| value.parse().ok()),
        release.parse().ok(),
    );
    if parts.next().is_some() {
        return Err(manifest_error("version has too many components"));
    }
    match parsed {
        (Some(major), Some(minor), Some(patch), Some(release)) => {
            Ok((major, minor, patch, release))
        }
        _ => Err(manifest_error("version contains a non-numeric component")),
    }
}

fn map_check_error(details: &str) -> AppError {
    let lower = details.to_ascii_lowercase();
    if lower.contains("endpoint") || lower.contains("unsupported") {
        AppError::update(
            "UPDATE-NOT-SUPPORTED",
            "当前构建未配置安全更新",
            safe_details(details),
            false,
        )
    } else if ["json", "release", "platform", "target", "semver", "version"]
        .iter()
        .any(|value| lower.contains(value))
    {
        AppError::update(
            "UPDATE-MANIFEST-INVALID",
            "更新清单无效",
            safe_details(details),
            false,
        )
    } else {
        AppError::update(
            "UPDATE-CHECK-FAILED",
            "无法检查更新，请稍后重试",
            safe_details(details),
            true,
        )
    }
}

fn map_download_error(details: &str) -> AppError {
    let lower = details.to_ascii_lowercase();
    if ["signature", "minisign", "public key", "base64"]
        .iter()
        .any(|value| lower.contains(value))
    {
        AppError::update(
            "UPDATE-SIGNATURE-INVALID",
            "更新签名无效，已阻止安装",
            safe_details(details),
            false,
        )
    } else {
        AppError::update(
            "UPDATE-DOWNLOAD-FAILED",
            "更新包下载失败，当前版本未受影响",
            safe_details(details),
            true,
        )
    }
}

fn manifest_error(details: &str) -> AppError {
    AppError::update("UPDATE-MANIFEST-INVALID", "更新清单无效", details, false)
}

fn safe_details(details: &str) -> String {
    if details.contains("http://") || details.contains("https://") {
        "updater request failed for the fixed release endpoint".to_owned()
    } else {
        details.chars().take(400).collect()
    }
}

fn record(app: &AppHandle, event: &str, code: Option<&str>) {
    app.state::<DiagnosticLog>()
        .record(event, code, "channel=stable");
}

#[cfg(test)]
mod tests {
    use super::{parse_version, trusted_artifact_url, trusted_redirect_url};

    #[test]
    fn project_versions_compare_numerically() {
        assert!(parse_version("0.1.0-10").unwrap() > parse_version("0.1.0-9").unwrap());
        assert!(parse_version("1.0.0-1").unwrap() > parse_version("0.9.9-99").unwrap());
    }

    #[test]
    fn invalid_project_versions_are_rejected() {
        assert!(parse_version("0.1.0").is_err());
        assert!(parse_version("0.1.0-beta").is_err());
        assert!(parse_version("0.1.0-1-extra").is_err());
    }

    #[test]
    fn artifact_origin_is_fixed_to_the_project_https_release_path() {
        assert!(trusted_artifact_url(
            "https",
            Some("github.com"),
            "/leif-sh/TerminalT/releases/download/v0.1.0-15/TerminalT.exe"
        ));
        assert!(!trusted_artifact_url(
            "http",
            Some("github.com"),
            "/leif-sh/TerminalT/releases/download/v0.1.0-15/TerminalT.exe"
        ));
        assert!(!trusted_artifact_url(
            "https",
            Some("example.com"),
            "/leif-sh/TerminalT/releases/download/v0.1.0-15/TerminalT.exe"
        ));
        assert!(!trusted_artifact_url(
            "https",
            Some("github.com"),
            "/another/project/releases/download/v0.1.0-15/TerminalT.exe"
        ));
        assert!(trusted_redirect_url(
            "https",
            Some("release-assets.githubusercontent.com")
        ));
        assert!(!trusted_redirect_url("https", Some("attacker.example")));
    }
}
