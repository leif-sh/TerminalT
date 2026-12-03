use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufRead, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use chrono::Utc;
use serde::Serialize;
use tokio::sync::{mpsc, oneshot};
use tokio::time;

use crate::{
    assets::atomic_write,
    error::AppError,
    models::{
        CastRecordingData, CastRecordingEvent, CastRecordingHeader, ScrollbackExportSummary,
        SessionLogFormat, SessionLogStatus, StartSessionLogRequest,
    },
};

const WRITER_CHANNEL_CAPACITY: usize = 256;
const MAX_SCROLLBACK_BYTES: usize = 32 * 1024 * 1024;
const MAX_CAST_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_CAST_EVENTS: usize = 500_000;

enum LogWriteEvent {
    Output {
        elapsed_secs: f64,
        text: String,
    },
    Resize {
        elapsed_secs: f64,
        columns: u16,
        rows: u16,
    },
    Stop,
}

#[derive(Clone)]
struct LogCounters {
    bytes_written: Arc<AtomicU64>,
    event_count: Arc<AtomicU64>,
    dropped_chunks: Arc<AtomicU64>,
}

impl LogCounters {
    fn new() -> Self {
        Self {
            bytes_written: Arc::new(AtomicU64::new(0)),
            event_count: Arc::new(AtomicU64::new(0)),
            dropped_chunks: Arc::new(AtomicU64::new(0)),
        }
    }
}

struct ActiveSessionLog {
    session_id: String,
    format: SessionLogFormat,
    path: String,
    strip_ansi: bool,
    started_at: String,
    started_instant: Instant,
    sender: mpsc::Sender<LogWriteEvent>,
    counters: LogCounters,
    completion: oneshot::Receiver<()>,
}

impl ActiveSessionLog {
    fn status(&self, active: bool) -> SessionLogStatus {
        SessionLogStatus {
            session_id: self.session_id.clone(),
            format: self.format,
            path: self.path.clone(),
            active,
            strip_ansi: self.strip_ansi,
            started_at: self.started_at.clone(),
            bytes_written: self.counters.bytes_written.load(Ordering::Relaxed),
            event_count: self.counters.event_count.load(Ordering::Relaxed),
            dropped_chunks: self.counters.dropped_chunks.load(Ordering::Relaxed),
        }
    }
}

pub struct SessionLogRegistry {
    app_data_dir: PathBuf,
    diagnostics_dir: PathBuf,
    active: Mutex<HashMap<(String, SessionLogFormat), ActiveSessionLog>>,
}

impl SessionLogRegistry {
    pub fn new(app_data_dir: PathBuf, diagnostics_dir: PathBuf) -> Self {
        Self {
            app_data_dir,
            diagnostics_dir,
            active: Mutex::new(HashMap::new()),
        }
    }

    pub fn validate_user_output_path(&self, raw: &str) -> Result<PathBuf, AppError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > 4096 || trimmed.contains(['\0', '\r', '\n']) {
            return Err(AppError::session_log(
                "SESSION-LOG-PATH-INVALID",
                "会话日志保存路径无效",
                "empty, oversized, or control-character path",
                false,
            ));
        }

        let target = PathBuf::from(trimmed);
        let file_name = target.file_name().and_then(|v| v.to_str()).unwrap_or("");
        if file_name.is_empty() || file_name == "." || file_name == ".." {
            return Err(AppError::session_log(
                "SESSION-LOG-PATH-INVALID",
                "请指定有效的文件名",
                "missing filename in session log path",
                false,
            ));
        }

        let parent = target.parent().ok_or_else(|| {
            AppError::session_log(
                "SESSION-LOG-PATH-INVALID",
                "会话日志目录不存在",
                "path has no parent directory",
                false,
            )
        })?;
        if !parent.is_dir() {
            return Err(AppError::session_log(
                "SESSION-LOG-PATH-INVALID",
                "会话日志保存目录不存在",
                format!("parent directory does not exist: {}", parent.display()),
                false,
            ));
        }

        let canonical_parent = fs::canonicalize(parent).map_err(|error| {
            AppError::session_log(
                "SESSION-LOG-PATH-INVALID",
                "无法解析会话日志保存目录",
                error.to_string(),
                false,
            )
        })?;
        let resolved = canonical_parent.join(file_name);

        for forbidden_dir in [&self.diagnostics_dir, &self.app_data_dir] {
            if let Ok(canonical_forbidden) = fs::canonicalize(forbidden_dir) {
                if resolved.starts_with(&canonical_forbidden)
                    || canonical_parent.starts_with(&canonical_forbidden)
                {
                    return Err(AppError::session_log(
                        "SESSION-LOG-ISOLATION-VIOLATION",
                        "会话日志与诊断日志物理隔离，请选择应用数据目录之外的保存位置",
                        format!(
                            "path falls inside isolated directory {}",
                            forbidden_dir.display()
                        ),
                        false,
                    ));
                }
            } else if resolved.starts_with(forbidden_dir) || parent.starts_with(forbidden_dir) {
                return Err(AppError::session_log(
                    "SESSION-LOG-ISOLATION-VIOLATION",
                    "会话日志与诊断日志物理隔离，请选择应用数据目录之外的保存位置",
                    format!(
                        "path falls inside isolated directory {}",
                        forbidden_dir.display()
                    ),
                    false,
                ));
            }
        }

        Ok(resolved)
    }

    pub fn start(&self, request: StartSessionLogRequest) -> Result<SessionLogStatus, AppError> {
        let session_id = request.session_id.trim().to_owned();
        if session_id.is_empty() {
            return Err(AppError::validation("会话 ID 不能为空"));
        }

        let target_path = self.validate_user_output_path(&request.path)?;
        let strip_ansi = match request.format {
            SessionLogFormat::PlainText => request.strip_ansi.unwrap_or(true),
            SessionLogFormat::AsciinemaCast => false,
        };

        let mut active = self.active.lock().map_err(|_| {
            AppError::session_log(
                "SESSION-LOG-IO-FAILED",
                "会话日志服务暂时不可用",
                "session log registry lock poisoned",
                true,
            )
        })?;
        let key = (session_id.clone(), request.format);
        if active.contains_key(&key) {
            return Err(AppError::session_log(
                "SESSION-LOG-ALREADY-ACTIVE",
                "当前会话已在录制该格式的日志",
                format!("session {session_id} already logging {:?}", request.format),
                false,
            ));
        }

        let file = File::create(&target_path).map_err(|error| {
            AppError::session_log(
                "SESSION-LOG-IO-FAILED",
                "无法创建会话日志文件",
                error.to_string(),
                false,
            )
        })?;
        let mut writer = BufWriter::new(file);
        let counters = LogCounters::new();
        let started_at = Utc::now();

        if request.format == SessionLogFormat::AsciinemaCast {
            #[derive(Serialize)]
            struct CastHeaderWrite<'a> {
                version: u16,
                width: u16,
                height: u16,
                timestamp: i64,
                #[serde(skip_serializing_if = "Option::is_none")]
                title: Option<&'a str>,
                env: HashMap<&'static str, &'static str>,
            }
            let mut env = HashMap::new();
            env.insert("TERM", "xterm-256color");
            let clean_title = request
                .title
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(|v| &v[..v.len().min(120)]);
            let header = CastHeaderWrite {
                version: 2,
                width: request.columns.unwrap_or(80).clamp(1, 1000),
                height: request.rows.unwrap_or(24).clamp(1, 1000),
                timestamp: started_at.timestamp(),
                title: clean_title,
                env,
            };
            let mut header_line = serde_json::to_string(&header).map_err(|error| {
                AppError::session_log(
                    "SESSION-LOG-IO-FAILED",
                    "无法序列化 .cast 录制头",
                    error.to_string(),
                    false,
                )
            })?;
            header_line.push('\n');
            writer.write_all(header_line.as_bytes()).map_err(|error| {
                AppError::session_log(
                    "SESSION-LOG-IO-FAILED",
                    "无法写入 .cast 录制头",
                    error.to_string(),
                    false,
                )
            })?;
            writer.flush().map_err(|error| {
                AppError::session_log(
                    "SESSION-LOG-IO-FAILED",
                    "无法刷新 .cast 录制头",
                    error.to_string(),
                    false,
                )
            })?;
            counters
                .bytes_written
                .fetch_add(header_line.len() as u64, Ordering::Relaxed);
        }

        let (sender, receiver) = mpsc::channel::<LogWriteEvent>(WRITER_CHANNEL_CAPACITY);
        let (completion_tx, completion_rx) = oneshot::channel();
        let writer_counters = counters.clone();
        let format = request.format;

        tauri::async_runtime::spawn_blocking(move || {
            run_log_writer_loop(writer, receiver, format, strip_ansi, writer_counters);
            let _ = completion_tx.send(());
        });

        let entry = ActiveSessionLog {
            session_id,
            format: request.format,
            path: target_path.display().to_string(),
            strip_ansi,
            started_at: started_at.to_rfc3339(),
            started_instant: Instant::now(),
            sender,
            counters,
            completion: completion_rx,
        };
        let status = entry.status(true);
        active.insert(key, entry);
        Ok(status)
    }

    pub fn record_output(&self, session_id: &str, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let Ok(active) = self.active.lock() else {
            return;
        };
        let matching = [SessionLogFormat::PlainText, SessionLogFormat::AsciinemaCast]
            .into_iter()
            .filter_map(|fmt| active.get(&(session_id.to_owned(), fmt)))
            .collect::<Vec<_>>();

        if matching.is_empty() {
            return;
        }
        let decoded = String::from_utf8_lossy(data).into_owned();
        for entry in matching {
            let elapsed_secs = entry.started_instant.elapsed().as_secs_f64();
            if entry
                .sender
                .try_send(LogWriteEvent::Output {
                    elapsed_secs,
                    text: decoded.clone(),
                })
                .is_err()
            {
                entry
                    .counters
                    .dropped_chunks
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    pub fn record_resize(&self, session_id: &str, columns: u16, rows: u16) {
        let Ok(active) = self.active.lock() else {
            return;
        };
        if let Some(entry) = active.get(&(session_id.to_owned(), SessionLogFormat::AsciinemaCast)) {
            let elapsed_secs = entry.started_instant.elapsed().as_secs_f64();
            let _ = entry.sender.try_send(LogWriteEvent::Resize {
                elapsed_secs,
                columns,
                rows,
            });
        }
    }

    pub async fn stop(
        &self,
        session_id: &str,
        format: SessionLogFormat,
    ) -> Result<SessionLogStatus, AppError> {
        let entry = {
            let mut active = self.active.lock().map_err(|_| {
                AppError::session_log(
                    "SESSION-LOG-IO-FAILED",
                    "会话日志服务暂时不可用",
                    "session log registry lock poisoned",
                    true,
                )
            })?;
            active
                .remove(&(session_id.to_owned(), format))
                .ok_or_else(|| {
                    AppError::session_log(
                        "SESSION-LOG-NOT-ACTIVE",
                        "当前会话未开启该类型的日志或录制",
                        format!("no active {:?} log for session {session_id}", format),
                        false,
                    )
                })?
        };
        let _ = entry.sender.send(LogWriteEvent::Stop).await;
        let _ = time::timeout(Duration::from_secs(2), entry.completion).await;
        Ok(SessionLogStatus {
            session_id: entry.session_id,
            format: entry.format,
            path: entry.path,
            active: false,
            strip_ansi: entry.strip_ansi,
            started_at: entry.started_at,
            bytes_written: entry.counters.bytes_written.load(Ordering::Relaxed),
            event_count: entry.counters.event_count.load(Ordering::Relaxed),
            dropped_chunks: entry.counters.dropped_chunks.load(Ordering::Relaxed),
        })
    }

    pub fn stop_session(&self, session_id: &str) {
        let Ok(mut active) = self.active.lock() else {
            return;
        };
        for fmt in [SessionLogFormat::PlainText, SessionLogFormat::AsciinemaCast] {
            if let Some(entry) = active.remove(&(session_id.to_owned(), fmt)) {
                let _ = entry.sender.try_send(LogWriteEvent::Stop);
            }
        }
    }

    pub async fn stop_all_bounded(&self, timeout: Duration) -> Result<bool, AppError> {
        let entries = {
            let mut active = self.active.lock().map_err(|_| {
                AppError::session_log(
                    "SESSION-LOG-IO-FAILED",
                    "会话日志服务暂时不可用",
                    "session log registry lock poisoned",
                    true,
                )
            })?;
            active.drain().map(|(_, entry)| entry).collect::<Vec<_>>()
        };

        let mut completions = Vec::with_capacity(entries.len());
        for entry in entries {
            let _ = entry.sender.try_send(LogWriteEvent::Stop);
            completions.push(entry.completion);
        }

        Ok(time::timeout(timeout, async move {
            for completion in completions {
                let _ = completion.await;
            }
        })
        .await
        .is_ok())
    }

    pub fn list(&self, session_id: Option<&str>) -> Result<Vec<SessionLogStatus>, AppError> {
        let active = self.active.lock().map_err(|_| {
            AppError::session_log(
                "SESSION-LOG-IO-FAILED",
                "会话日志服务暂时不可用",
                "session log registry lock poisoned",
                true,
            )
        })?;
        let mut items = active
            .values()
            .filter(|entry| session_id.is_none() || session_id == Some(entry.session_id.as_str()))
            .map(|entry| entry.status(true))
            .collect::<Vec<_>>();
        items.sort_by(|a, b| a.started_at.cmp(&b.started_at));
        Ok(items)
    }

    pub fn export_scrollback(
        &self,
        path: &str,
        content: &str,
    ) -> Result<ScrollbackExportSummary, AppError> {
        if content.len() > MAX_SCROLLBACK_BYTES {
            return Err(AppError::session_log(
                "SESSION-LOG-IO-FAILED",
                "回滚缓冲内容超过 32 MiB 导出上限",
                format!("scrollback size {} exceeds limit", content.len()),
                false,
            ));
        }
        let target = self.validate_user_output_path(path)?;
        let bytes = content.as_bytes();
        atomic_write(&target, bytes).map_err(|error| {
            AppError::session_log(
                "SESSION-LOG-IO-FAILED",
                "无法导出终端回滚缓冲",
                error.message,
                false,
            )
        })?;
        let line_count = if content.is_empty() {
            0
        } else {
            content.lines().count()
        };
        Ok(ScrollbackExportSummary {
            path: target.display().to_string(),
            bytes_written: bytes.len() as u64,
            line_count,
        })
    }
}

fn run_log_writer_loop(
    mut writer: BufWriter<File>,
    mut receiver: mpsc::Receiver<LogWriteEvent>,
    format: SessionLogFormat,
    strip_ansi: bool,
    counters: LogCounters,
) {
    while let Some(event) = receiver.blocking_recv() {
        match event {
            LogWriteEvent::Output { elapsed_secs, text } => match format {
                SessionLogFormat::PlainText => {
                    let output = if strip_ansi {
                        strip_ansi_escape_sequences(&text)
                    } else {
                        text
                    };
                    if !output.is_empty() && writer.write_all(output.as_bytes()).is_ok() {
                        counters
                            .bytes_written
                            .fetch_add(output.len() as u64, Ordering::Relaxed);
                        counters.event_count.fetch_add(1, Ordering::Relaxed);
                    }
                }
                SessionLogFormat::AsciinemaCast => {
                    let rounded = (elapsed_secs * 1_000_000.0).round() / 1_000_000.0;
                    if let Ok(mut line) = serde_json::to_string(&(rounded, "o", text)) {
                        line.push('\n');
                        if writer.write_all(line.as_bytes()).is_ok() {
                            counters
                                .bytes_written
                                .fetch_add(line.len() as u64, Ordering::Relaxed);
                            counters.event_count.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            },
            LogWriteEvent::Resize {
                elapsed_secs,
                columns,
                rows,
            } => {
                if format == SessionLogFormat::AsciinemaCast {
                    let rounded = (elapsed_secs * 1_000_000.0).round() / 1_000_000.0;
                    let dims = format!("{columns}x{rows}");
                    if let Ok(mut line) = serde_json::to_string(&(rounded, "r", dims)) {
                        line.push('\n');
                        if writer.write_all(line.as_bytes()).is_ok() {
                            counters
                                .bytes_written
                                .fetch_add(line.len() as u64, Ordering::Relaxed);
                            counters.event_count.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            }
            LogWriteEvent::Stop => break,
        }
    }
    let _ = writer.flush();
}

pub fn read_cast_recording(raw_path: &str) -> Result<CastRecordingData, AppError> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.len() > 4096 || trimmed.contains(['\0', '\r', '\n']) {
        return Err(AppError::session_log(
            "SESSION-LOG-PATH-INVALID",
            "录制文件路径无效",
            "invalid cast path",
            false,
        ));
    }
    let path = Path::new(trimmed);
    let metadata = fs::metadata(path).map_err(|error| {
        AppError::session_log(
            "SESSION-LOG-IO-FAILED",
            "无法读取 .cast 录制文件",
            error.to_string(),
            false,
        )
    })?;
    if !metadata.is_file() {
        return Err(AppError::session_log(
            "SESSION-LOG-PATH-INVALID",
            "所选目标不是有效文件",
            "target is not a regular file",
            false,
        ));
    }
    if metadata.len() > MAX_CAST_FILE_BYTES {
        return Err(AppError::session_log(
            "SESSION-LOG-CAST-INVALID",
            ".cast 录制文件超过 32 MiB 上限",
            format!("file size {} exceeds limit", metadata.len()),
            false,
        ));
    }

    let file = File::open(path).map_err(|error| {
        AppError::session_log(
            "SESSION-LOG-IO-FAILED",
            "无法打开 .cast 录制文件",
            error.to_string(),
            false,
        )
    })?;
    let reader = BufReader::new(file);
    let mut lines = reader.lines();

    let header_raw = lines
        .next()
        .ok_or_else(|| {
            AppError::session_log(
                "SESSION-LOG-CAST-INVALID",
                ".cast 文件为空，缺少头信息",
                "empty cast file",
                false,
            )
        })?
        .map_err(|error| {
            AppError::session_log(
                "SESSION-LOG-IO-FAILED",
                "无法读取 .cast 文件内容",
                error.to_string(),
                false,
            )
        })?;

    let header_value: serde_json::Value = serde_json::from_str(&header_raw).map_err(|error| {
        AppError::session_log(
            "SESSION-LOG-CAST-INVALID",
            ".cast 录制头 JSON 格式无效",
            error.to_string(),
            false,
        )
    })?;
    let version = header_value
        .get("version")
        .and_then(|v| v.as_u64())
        .and_then(|v| u16::try_from(v).ok())
        .filter(|&v| v == 2)
        .ok_or_else(|| {
            AppError::session_log(
                "SESSION-LOG-CAST-INVALID",
                "仅支持 asciinema v2 格式录制文件",
                "missing or unsupported cast version",
                false,
            )
        })?;
    let width = header_value
        .get("width")
        .and_then(|v| v.as_u64())
        .and_then(|v| u16::try_from(v).ok())
        .filter(|&w| (1..=1000).contains(&w))
        .ok_or_else(|| {
            AppError::session_log(
                "SESSION-LOG-CAST-INVALID",
                ".cast 宽度元数据无效",
                "invalid cast width",
                false,
            )
        })?;
    let height = header_value
        .get("height")
        .and_then(|v| v.as_u64())
        .and_then(|v| u16::try_from(v).ok())
        .filter(|&h| (1..=1000).contains(&h))
        .ok_or_else(|| {
            AppError::session_log(
                "SESSION-LOG-CAST-INVALID",
                ".cast 高度元数据无效",
                "invalid cast height",
                false,
            )
        })?;
    let timestamp = header_value.get("timestamp").and_then(|v| v.as_i64());
    let title = header_value
        .get("title")
        .and_then(|v| v.as_str())
        .map(|v| v.to_owned());

    let mut events = Vec::new();
    let mut duration_seconds = 0.0_f64;

    for line_res in lines {
        let line = line_res.map_err(|error| {
            AppError::session_log(
                "SESSION-LOG-IO-FAILED",
                "读取 .cast 事件行失败",
                error.to_string(),
                false,
            )
        })?;
        let trimmed_line = line.trim();
        if trimmed_line.is_empty() {
            continue;
        }
        if events.len() >= MAX_CAST_EVENTS {
            break;
        }
        let tuple: (f64, String, String) = serde_json::from_str(trimmed_line).map_err(|error| {
            AppError::session_log(
                "SESSION-LOG-CAST-INVALID",
                ".cast 事件行格式无效",
                error.to_string(),
                false,
            )
        })?;
        if !tuple.0.is_finite() || tuple.0 < 0.0 {
            return Err(AppError::session_log(
                "SESSION-LOG-CAST-INVALID",
                ".cast 事件时间戳无效",
                "negative or non-finite event timestamp",
                false,
            ));
        }
        if tuple.1 != "o" && tuple.1 != "r" {
            continue;
        }
        if tuple.0 > duration_seconds {
            duration_seconds = tuple.0;
        }
        events.push(CastRecordingEvent {
            time: tuple.0,
            kind: tuple.1,
            data: tuple.2,
        });
    }

    Ok(CastRecordingData {
        path: path.display().to_string(),
        header: CastRecordingHeader {
            version,
            width,
            height,
            timestamp,
            title,
        },
        duration_seconds,
        events,
    })
}

pub fn strip_ansi_escape_sequences(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1B {
            if i + 1 >= bytes.len() {
                break;
            }
            match bytes[i + 1] {
                b'[' => {
                    // CSI: ESC [ ... final byte 0x40..=0x7E
                    i += 2;
                    while i < bytes.len() && !(0x40..=0x7E).contains(&bytes[i]) {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                }
                b']' => {
                    // OSC: ESC ] ... BEL (0x07) or ST (ESC \)
                    i += 2;
                    while i < bytes.len() {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1B && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                _ => {
                    i += 2;
                }
            }
            continue;
        }
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_paths_inside_diagnostics_or_app_data() {
        let root = tempfile::tempdir().unwrap();
        let app_dir = root.path().join("app-data");
        let diag_dir = app_dir.join("logs");
        fs::create_dir_all(&diag_dir).unwrap();
        let registry = SessionLogRegistry::new(app_dir.clone(), diag_dir.clone());

        let diag_target = diag_dir.join("session.log");
        let err1 = registry
            .validate_user_output_path(&diag_target.display().to_string())
            .unwrap_err();
        assert_eq!(err1.code, "SESSION-LOG-ISOLATION-VIOLATION");

        let app_target = app_dir.join("session.cast");
        let err2 = registry
            .validate_user_output_path(&app_target.display().to_string())
            .unwrap_err();
        assert_eq!(err2.code, "SESSION-LOG-ISOLATION-VIOLATION");
    }

    #[tokio::test]
    async fn plain_text_and_cast_recording_round_trip() {
        let app_dir = tempfile::tempdir().unwrap();
        let diag_dir = app_dir.path().join("logs");
        let out_dir = tempfile::tempdir().unwrap();
        let registry = SessionLogRegistry::new(app_dir.path().to_path_buf(), diag_dir);

        let log_path = out_dir.path().join("session.log");
        let cast_path = out_dir.path().join("session.cast");

        registry
            .start(StartSessionLogRequest {
                session_id: "s1".to_owned(),
                format: SessionLogFormat::PlainText,
                path: log_path.display().to_string(),
                strip_ansi: Some(true),
                columns: None,
                rows: None,
                title: None,
            })
            .unwrap();

        registry
            .start(StartSessionLogRequest {
                session_id: "s1".to_owned(),
                format: SessionLogFormat::AsciinemaCast,
                path: cast_path.display().to_string(),
                strip_ansi: None,
                columns: Some(120),
                rows: Some(40),
                title: Some("prod-web".to_owned()),
            })
            .unwrap();

        assert_eq!(registry.list(Some("s1")).unwrap().len(), 2);

        registry.record_output("s1", b"\x1b[32mhello\x1b[0m \x1b]0;title\x07world\r\n");
        registry.record_resize("s1", 100, 30);

        // Give writer task a moment to process queued items before stop
        time::sleep(Duration::from_millis(30)).await;

        let log_status = registry
            .stop("s1", SessionLogFormat::PlainText)
            .await
            .unwrap();
        assert!(!log_status.active);
        assert_eq!(fs::read_to_string(&log_path).unwrap(), "hello world\r\n");

        let cast_status = registry
            .stop("s1", SessionLogFormat::AsciinemaCast)
            .await
            .unwrap();
        assert!(!cast_status.active);

        let parsed = read_cast_recording(&cast_path.display().to_string()).unwrap();
        assert_eq!(parsed.header.version, 2);
        assert_eq!(parsed.header.width, 120);
        assert_eq!(parsed.header.height, 40);
        assert_eq!(parsed.header.title.as_deref(), Some("prod-web"));
        assert_eq!(parsed.events.len(), 2);
        assert_eq!(parsed.events[0].kind, "o");
        assert!(parsed.events[0].data.contains("hello"));
        assert_eq!(parsed.events[1].kind, "r");
        assert_eq!(parsed.events[1].data, "100x30");
    }

    #[test]
    fn rejects_malformed_cast_files() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.cast");
        fs::write(&bad, "{\"version\":1,\"width\":80,\"height\":24}\n").unwrap();
        let err = read_cast_recording(&bad.display().to_string()).unwrap_err();
        assert_eq!(err.code, "SESSION-LOG-CAST-INVALID");

        let bad_event = dir.path().join("bad-event.cast");
        fs::write(
            &bad_event,
            "{\"version\":2,\"width\":80,\"height\":24}\n[-1.0, \"o\", \"hi\"]\n",
        )
        .unwrap();
        let err2 = read_cast_recording(&bad_event.display().to_string()).unwrap_err();
        assert_eq!(err2.code, "SESSION-LOG-CAST-INVALID");
    }

    #[tokio::test]
    async fn scrollback_export_and_bounded_shutdown_work() {
        let app_dir = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let registry =
            SessionLogRegistry::new(app_dir.path().to_path_buf(), app_dir.path().join("logs"));

        let scroll_path = out_dir.path().join("scroll.txt");
        let summary = registry
            .export_scrollback(&scroll_path.display().to_string(), "line1\nline2\n")
            .unwrap();
        assert_eq!(summary.line_count, 2);
        assert_eq!(fs::read_to_string(&scroll_path).unwrap(), "line1\nline2\n");

        let log_path = out_dir.path().join("active.log");
        registry
            .start(StartSessionLogRequest {
                session_id: "s-close".to_owned(),
                format: SessionLogFormat::PlainText,
                path: log_path.display().to_string(),
                strip_ansi: Some(false),
                columns: None,
                rows: None,
                title: None,
            })
            .unwrap();
        assert!(registry
            .stop_all_bounded(Duration::from_secs(1))
            .await
            .unwrap());
        assert!(registry.list(None).unwrap().is_empty());
    }
}
