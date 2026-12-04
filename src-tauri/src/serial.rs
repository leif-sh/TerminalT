use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use chrono::Utc;
use tauri::{AppHandle, Emitter, Manager};
use tokio::{
    sync::{mpsc, oneshot},
    time,
};
use uuid::Uuid;

use crate::{
    assets::atomic_write,
    diagnostics::DiagnosticLog,
    error::AppError,
    models::{
        SaveSerialProfileRequest, SerialDataBits, SerialFlowControl, SerialParity, SerialPortInfo,
        SerialProfile, SerialProfileSnapshot, SerialStopBits, SessionBackendKind,
        SessionOutputPayload, SessionState, SessionStatus, SessionStatusPayload,
        StartSerialSessionRequest,
    },
    session::SessionRegistry,
    session_log::SessionLogRegistry,
};

const SCHEMA_VERSION: u16 = 1;
const MAX_PROFILES: usize = 64;
const SESSION_OUTPUT_EVENT: &str = "session-output";
const SESSION_STATUS_EVENT: &str = "session-status";
const OUTPUT_FLUSH_INTERVAL: Duration = Duration::from_millis(16);
const OUTPUT_BATCH_LIMIT: usize = 64 * 1024;
const MIN_BAUD_RATE: u32 = 300;
const MAX_BAUD_RATE: u32 = 4_000_000;

#[derive(Debug)]
pub enum SerialCommand {
    Data(Vec<u8>),
    Close,
}

#[derive(Clone, Debug)]
pub struct SerialOpenConfig {
    pub title: String,
    pub port_name: String,
    pub baud_rate: u32,
    pub data_bits: SerialDataBits,
    pub stop_bits: SerialStopBits,
    pub parity: SerialParity,
    pub flow_control: SerialFlowControl,
}

pub struct SerialProfileStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl SerialProfileStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    pub fn load(&self) -> Result<SerialProfileSnapshot, AppError> {
        let _guard = self.lock.lock().map_err(|_| {
            AppError::serial(
                "SERIAL-STORAGE-FAILED",
                "串口配置服务暂时不可用",
                "serial profile store lock poisoned",
                true,
            )
        })?;
        self.load_unlocked()
    }

    pub fn save_profile(
        &self,
        request: SaveSerialProfileRequest,
    ) -> Result<SerialProfile, AppError> {
        let name = validate_profile_name(&request.name)?;
        let port_name = validate_serial_port_name(&request.port_name)?;
        let baud_rate = validate_serial_baud_rate(request.baud_rate)?;

        let _guard = self.lock.lock().map_err(|_| {
            AppError::serial(
                "SERIAL-STORAGE-FAILED",
                "串口配置服务暂时不可用",
                "serial profile store lock poisoned",
                true,
            )
        })?;
        let mut snapshot = self.load_unlocked()?;
        let now = Utc::now().to_rfc3339();
        let existing_index = request
            .id
            .as_ref()
            .and_then(|id| snapshot.profiles.iter().position(|item| &item.id == id));
        if existing_index.is_none() && snapshot.profiles.len() >= MAX_PROFILES {
            return Err(AppError::serial(
                "SERIAL-INVALID-CONFIG",
                "串口配置数量已达上限",
                format!("maximum of {MAX_PROFILES} serial profiles exceeded"),
                false,
            ));
        }

        let profile = if let Some(index) = existing_index {
            let existing = &snapshot.profiles[index];
            let updated = SerialProfile {
                id: existing.id.clone(),
                name,
                port_name,
                baud_rate,
                data_bits: request.data_bits,
                stop_bits: request.stop_bits,
                parity: request.parity,
                flow_control: request.flow_control,
                created_at: existing.created_at.clone(),
                updated_at: now,
            };
            snapshot.profiles[index] = updated.clone();
            updated
        } else {
            let id = match request.id {
                Some(id) if !id.trim().is_empty() => id.trim().to_owned(),
                _ => Uuid::new_v4().to_string(),
            };
            let created = SerialProfile {
                id,
                name,
                port_name,
                baud_rate,
                data_bits: request.data_bits,
                stop_bits: request.stop_bits,
                parity: request.parity,
                flow_control: request.flow_control,
                created_at: now.clone(),
                updated_at: now,
            };
            snapshot.profiles.push(created.clone());
            created
        };

        self.save_unlocked(&snapshot)?;
        Ok(profile)
    }

    pub fn delete_profile(&self, profile_id: &str) -> Result<(), AppError> {
        let _guard = self.lock.lock().map_err(|_| {
            AppError::serial(
                "SERIAL-STORAGE-FAILED",
                "串口配置服务暂时不可用",
                "serial profile store lock poisoned",
                true,
            )
        })?;
        let mut snapshot = self.load_unlocked()?;
        let before = snapshot.profiles.len();
        snapshot.profiles.retain(|item| item.id != profile_id);
        if snapshot.profiles.len() == before {
            return Err(AppError::serial(
                "SERIAL-PROFILE-NOT-FOUND",
                "指定的串口配置不存在",
                format!("serial profile {profile_id} not found"),
                false,
            ));
        }
        self.save_unlocked(&snapshot)
    }

    fn load_unlocked(&self) -> Result<SerialProfileSnapshot, AppError> {
        if !self.path.exists() {
            return Ok(SerialProfileSnapshot {
                schema_version: SCHEMA_VERSION,
                profiles: Vec::new(),
            });
        }
        let bytes = fs::read(&self.path).map_err(|error| {
            AppError::serial(
                "SERIAL-STORAGE-FAILED",
                "无法读取串口配置",
                error.to_string(),
                true,
            )
        })?;
        let snapshot: SerialProfileSnapshot = serde_json::from_slice(&bytes).map_err(|error| {
            AppError::serial(
                "SERIAL-STORAGE-FAILED",
                "串口配置文件已损坏",
                error.to_string(),
                false,
            )
        })?;
        if snapshot.schema_version != SCHEMA_VERSION {
            return Err(AppError::serial(
                "SERIAL-STORAGE-FAILED",
                "串口配置文件版本不受支持",
                format!("unsupported schemaVersion {}", snapshot.schema_version),
                false,
            ));
        }
        Ok(snapshot)
    }

    fn save_unlocked(&self, snapshot: &SerialProfileSnapshot) -> Result<(), AppError> {
        let bytes = serde_json::to_vec_pretty(snapshot).map_err(|error| {
            AppError::serial(
                "SERIAL-STORAGE-FAILED",
                "无法序列化串口配置",
                error.to_string(),
                false,
            )
        })?;
        atomic_write(&self.path, &bytes)
    }
}

fn validate_profile_name(name: &str) -> Result<String, AppError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 64 || trimmed.contains('\0') {
        return Err(AppError::serial(
            "SERIAL-INVALID-CONFIG",
            "串口配置名称长度必须为 1～64 个字符",
            "invalid serial profile name",
            false,
        ));
    }
    Ok(trimmed.to_owned())
}

pub fn validate_serial_port_name(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > 64
        || trimmed.contains(['\0', '\r', '\n'])
        || trimmed.contains("..")
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(AppError::serial(
            "SERIAL-INVALID-CONFIG",
            "串口名称格式无效",
            "invalid serial port name syntax",
            false,
        ));
    }
    if let Some(rest) = trimmed
        .strip_prefix("COM")
        .or_else(|| trimmed.strip_prefix("com"))
    {
        if let Ok(number) = rest.parse::<u16>() {
            if (1..=256).contains(&number) {
                return Ok(format!("COM{number}"));
            }
        }
        return Err(AppError::serial(
            "SERIAL-INVALID-CONFIG",
            "Windows 串口仅支持 COM1～COM256",
            format!("invalid COM port number: {trimmed}"),
            false,
        ));
    }
    #[cfg(not(windows))]
    if trimmed.starts_with("/dev/tty") || trimmed.starts_with("/dev/cu.") {
        return Ok(trimmed.to_owned());
    }
    Err(AppError::serial(
        "SERIAL-INVALID-CONFIG",
        "串口名称格式无效，Windows 请使用 COM1～COM256",
        format!("unsupported serial port name: {trimmed}"),
        false,
    ))
}

pub fn validate_serial_baud_rate(baud_rate: u32) -> Result<u32, AppError> {
    if !(MIN_BAUD_RATE..=MAX_BAUD_RATE).contains(&baud_rate) {
        return Err(AppError::serial(
            "SERIAL-INVALID-CONFIG",
            "波特率必须为 300～4,000,000 bps",
            format!("invalid baud rate: {baud_rate}"),
            false,
        ));
    }
    Ok(baud_rate)
}

pub fn list_serial_ports() -> Result<Vec<SerialPortInfo>, AppError> {
    list_serial_ports_impl()
}

#[cfg(windows)]
fn list_serial_ports_impl() -> Result<Vec<SerialPortInfo>, AppError> {
    use std::iter::once;
    use windows_sys::Win32::{
        Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS},
        System::Registry::{
            RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ,
        },
    };

    let subkey: Vec<u16> = r"HARDWARE\DEVICEMAP\SERIALCOMM"
        .encode_utf16()
        .chain(once(0))
        .collect();
    let mut hkey: HKEY = std::ptr::null_mut();
    let open_status =
        unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), 0, KEY_READ, &mut hkey) };
    if open_status != ERROR_SUCCESS {
        return Ok(Vec::new());
    }

    struct RegKeyGuard(HKEY);
    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
    let _guard = RegKeyGuard(hkey);

    let mut ports = Vec::new();
    let mut index = 0u32;
    loop {
        let mut name_buf = vec![0u16; 256];
        let mut name_len = name_buf.len() as u32;
        let mut data_buf = vec![0u8; 512];
        let mut data_len = data_buf.len() as u32;
        let mut value_type = 0u32;
        let status = unsafe {
            RegEnumValueW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                &mut value_type,
                data_buf.as_mut_ptr(),
                &mut data_len,
            )
        };
        index += 1;
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status == ERROR_MORE_DATA {
            continue;
        }
        if status != ERROR_SUCCESS || value_type != REG_SZ {
            continue;
        }
        let device_path = decode_utf16_slice(&name_buf[..name_len as usize]);
        let wide_len = (data_len as usize) / 2;
        let words: Vec<u16> = data_buf[..wide_len * 2]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let port_raw = decode_utf16_slice(&words);
        if let Ok(port_name) = validate_serial_port_name(&port_raw) {
            ports.push(SerialPortInfo {
                port_name,
                description: if device_path.is_empty() {
                    None
                } else {
                    Some(device_path.clone())
                },
                device_path: if device_path.is_empty() {
                    None
                } else {
                    Some(device_path)
                },
            });
        }
    }
    ports.sort_by_key(|item| com_port_sort_key(&item.port_name));
    Ok(ports)
}

#[cfg(not(windows))]
fn list_serial_ports_impl() -> Result<Vec<SerialPortInfo>, AppError> {
    let mut ports = Vec::new();
    if let Ok(entries) = fs::read_dir("/dev") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("ttyUSB")
                || name.starts_with("ttyACM")
                || name.starts_with("ttyS")
                || name.starts_with("cu.")
            {
                let path = format!("/dev/{name}");
                ports.push(SerialPortInfo {
                    port_name: path.clone(),
                    description: Some(name),
                    device_path: Some(path),
                });
            }
        }
    }
    ports.sort_by(|a, b| a.port_name.cmp(&b.port_name));
    Ok(ports)
}

#[cfg(windows)]
fn decode_utf16_slice(words: &[u16]) -> String {
    let trimmed = words
        .iter()
        .position(|&w| w == 0)
        .map_or(words, |end| &words[..end]);
    String::from_utf16_lossy(trimmed).trim().to_owned()
}

#[cfg(windows)]
fn com_port_sort_key(port_name: &str) -> (u16, String) {
    let num = port_name
        .strip_prefix("COM")
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(u16::MAX);
    (num, port_name.to_owned())
}

pub fn build_serial_open_config(
    request: StartSerialSessionRequest,
    store: &SerialProfileStore,
) -> Result<SerialOpenConfig, AppError> {
    let mut port_raw = request.port_name;
    let mut baud_rate = request.baud_rate;
    let mut data_bits = request.data_bits;
    let mut stop_bits = request.stop_bits;
    let mut parity = request.parity;
    let mut flow_control = request.flow_control;
    let mut profile_title = None;

    if let Some(profile_id) = request
        .profile_id
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        let snapshot = store.load()?;
        if let Some(profile) = snapshot.profiles.into_iter().find(|p| p.id == profile_id) {
            profile_title = Some(profile.name);
            if port_raw.trim().is_empty() {
                port_raw = profile.port_name;
            }
            if baud_rate == 0 {
                baud_rate = profile.baud_rate;
            }
            data_bits = profile.data_bits;
            stop_bits = profile.stop_bits;
            parity = profile.parity;
            flow_control = profile.flow_control;
        }
    }

    let port_name = validate_serial_port_name(&port_raw)?;
    let baud_rate = validate_serial_baud_rate(baud_rate)?;
    let title = request
        .title
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| v.chars().take(64).collect::<String>())
        .or(profile_title)
        .unwrap_or_else(|| format!("{port_name} ({baud_rate})"));

    Ok(SerialOpenConfig {
        title,
        port_name,
        baud_rate,
        data_bits,
        stop_bits,
        parity,
        flow_control,
    })
}

pub async fn spawn_serial_session(
    app: AppHandle,
    sessions: &SessionRegistry,
    diagnostics: &DiagnosticLog,
    config: SerialOpenConfig,
) -> Result<SessionState, AppError> {
    let session_id = Uuid::new_v4().to_string();
    let started_at = Utc::now().to_rfc3339();
    let (port_reader, port_writer) = open_serial_transport(&config)?;
    let (cmd_tx, cmd_rx) = mpsc::channel::<SerialCommand>(64);
    let (completion_tx, completion_rx) = oneshot::channel();
    sessions.insert_serial(session_id.clone(), cmd_tx, completion_rx)?;

    diagnostics.record(
        "serial-session-start",
        None,
        &format!(
            "session_id={} port={} baud={}",
            session_id, config.port_name, config.baud_rate
        ),
    );

    let (output_tx, mut output_rx) = mpsc::channel::<Vec<u8>>(64);
    let stop_flag = Arc::new(AtomicBool::new(false));
    let reader_stop = Arc::clone(&stop_flag);
    let reader_handle = std::thread::Builder::new()
        .name(format!("serial-read-{}", &session_id[..8]))
        .spawn(move || read_serial_loop(port_reader, output_tx, reader_stop))
        .map_err(|error| {
            let _ = sessions.remove_finished(&session_id);
            AppError::serial(
                "SERIAL-OPEN-FAILED",
                "无法创建串口读取线程",
                error.to_string(),
                true,
            )
        })?;

    let writer_stop = Arc::clone(&stop_flag);
    let writer_handle = std::thread::Builder::new()
        .name(format!("serial-write-{}", &session_id[..8]))
        .spawn(move || write_serial_loop(port_writer, cmd_rx, writer_stop))
        .map_err(|error| {
            stop_flag.store(true, Ordering::SeqCst);
            let _ = sessions.remove_finished(&session_id);
            AppError::serial(
                "SERIAL-OPEN-FAILED",
                "无法创建串口写入线程",
                error.to_string(),
                true,
            )
        })?;

    let state = SessionState {
        id: session_id.clone(),
        title: config.title,
        status: SessionStatus::Connected,
        started_at,
        backend: SessionBackendKind::Serial,
    };

    let task_app = app.clone();
    let task_session_id = session_id.clone();
    let task_port = config.port_name.clone();
    tauri::async_runtime::spawn(async move {
        let outcome =
            pump_serial_output(&task_app, &task_session_id, &mut output_rx, &stop_flag).await;

        stop_flag.store(true, Ordering::SeqCst);
        let _ = tokio::task::spawn_blocking(move || {
            let _ = writer_handle.join();
            let _ = reader_handle.join();
        })
        .await;

        let sessions = task_app.state::<SessionRegistry>();
        let _ = sessions.remove_finished(&task_session_id);
        let logs = task_app.state::<SessionLogRegistry>();
        logs.stop_session(&task_session_id);

        let (message, reason_code, intentional) = match outcome {
            SerialPumpExit::ClosedByUser => ("串口会话已关闭".to_owned(), "SERIAL-CLOSED", true),
            SerialPumpExit::PortError(details) => {
                task_app.state::<DiagnosticLog>().record(
                    "serial-session-disconnected",
                    Some("SERIAL-DISCONNECTED"),
                    &format!("session_id={task_session_id} port={task_port} reason={details}"),
                );
                (
                    "串口连接已断开（设备可能已拔出或端口关闭）".to_owned(),
                    "SERIAL-DISCONNECTED",
                    false,
                )
            }
        };

        let _ = task_app.emit(
            SESSION_STATUS_EVENT,
            SessionStatusPayload {
                session_id: task_session_id,
                status: SessionStatus::Disconnected,
                message: Some(message),
                reason_code: Some(reason_code),
                retryable: !intentional,
                intentional,
            },
        );
        let _ = completion_tx.send(());
    });

    Ok(state)
}

#[derive(Debug, PartialEq, Eq)]
enum SerialPumpExit {
    ClosedByUser,
    PortError(String),
}

async fn pump_serial_output(
    app: &AppHandle,
    session_id: &str,
    output_rx: &mut mpsc::Receiver<Vec<u8>>,
    stop_flag: &AtomicBool,
) -> SerialPumpExit {
    let mut batch = Vec::with_capacity(4096);
    let mut tick = time::interval(OUTPUT_FLUSH_INTERVAL);
    tick.set_missed_tick_behavior(time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            chunk = output_rx.recv() => {
                match chunk {
                    Some(bytes) if !bytes.is_empty() => {
                        batch.extend_from_slice(&bytes);
                        if batch.len() >= OUTPUT_BATCH_LIMIT {
                            flush_serial_batch(app, session_id, &mut batch);
                        }
                    }
                    Some(_) => {}
                    None => {
                        flush_serial_batch(app, session_id, &mut batch);
                        return if stop_flag.load(Ordering::SeqCst) {
                            SerialPumpExit::ClosedByUser
                        } else {
                            SerialPumpExit::PortError("serial stream ended".to_owned())
                        };
                    }
                }
            }
            _ = tick.tick() => {
                if !batch.is_empty() {
                    flush_serial_batch(app, session_id, &mut batch);
                }
            }
        }
    }
}

fn flush_serial_batch(app: &AppHandle, session_id: &str, batch: &mut Vec<u8>) {
    if batch.is_empty() {
        return;
    }
    let payload = std::mem::take(batch);
    let logs = app.state::<SessionLogRegistry>();
    logs.record_output(session_id, &payload);
    let _ = app.emit(
        SESSION_OUTPUT_EVENT,
        SessionOutputPayload {
            session_id: session_id.to_owned(),
            data: payload,
        },
    );
}

fn read_serial_loop<R: Read>(
    mut reader: R,
    output_tx: mpsc::Sender<Vec<u8>>,
    stop_flag: Arc<AtomicBool>,
) {
    let mut buffer = [0u8; 4096];
    while !stop_flag.load(Ordering::SeqCst) {
        match reader.read(&mut buffer) {
            Ok(0) => {
                if stop_flag.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(read_len) => {
                if output_tx
                    .blocking_send(buffer[..read_len].to_vec())
                    .is_err()
                {
                    break;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::TimedOut => continue,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

fn write_serial_loop<W: Write>(
    mut writer: W,
    mut cmd_rx: mpsc::Receiver<SerialCommand>,
    stop_flag: Arc<AtomicBool>,
) {
    while let Some(command) = cmd_rx.blocking_recv() {
        match command {
            SerialCommand::Data(bytes) => {
                if !bytes.is_empty() && writer.write_all(&bytes).is_err() {
                    break;
                }
                let _ = writer.flush();
            }
            SerialCommand::Close => {
                stop_flag.store(true, Ordering::SeqCst);
                break;
            }
        }
    }
    stop_flag.store(true, Ordering::SeqCst);
}

#[cfg(windows)]
mod win32_serial {
    use std::{
        io::{self, Read, Write},
        iter::once,
        sync::Arc,
    };

    use windows_sys::Win32::{
        Devices::Communication::{
            GetCommState, PurgeComm, SetCommState, SetCommTimeouts, COMMTIMEOUTS, DCB, EVENPARITY,
            NOPARITY, ODDPARITY, ONESTOPBIT, PURGE_RXABORT, PURGE_RXCLEAR, PURGE_TXABORT,
            PURGE_TXCLEAR, TWOSTOPBITS,
        },
        Foundation::{
            CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND,
            ERROR_SHARING_VIOLATION, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
        },
        Storage::FileSystem::{
            CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING,
        },
    };

    use crate::{
        error::AppError,
        models::{SerialDataBits, SerialFlowControl, SerialParity, SerialStopBits},
    };

    use super::SerialOpenConfig;

    struct HandleBox(HANDLE);
    unsafe impl Send for HandleBox {}
    unsafe impl Sync for HandleBox {}

    impl Drop for HandleBox {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    PurgeComm(
                        self.0,
                        PURGE_RXABORT | PURGE_TXABORT | PURGE_RXCLEAR | PURGE_TXCLEAR,
                    );
                    CloseHandle(self.0);
                }
            }
        }
    }

    #[derive(Clone)]
    pub(super) struct WinSerialPort(Arc<HandleBox>);

    impl Read for WinSerialPort {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let mut bytes_read = 0u32;
            let to_read = buf.len().min(u32::MAX as usize) as u32;
            let ok = unsafe {
                ReadFile(
                    self.0 .0,
                    buf.as_mut_ptr(),
                    to_read,
                    &mut bytes_read,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::from_raw_os_error(unsafe {
                    GetLastError() as i32
                }));
            }
            if bytes_read == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "serial read timeout",
                ));
            }
            Ok(bytes_read as usize)
        }
    }

    impl Write for WinSerialPort {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut written = 0u32;
            let to_write = buf.len().min(u32::MAX as usize) as u32;
            let ok = unsafe {
                WriteFile(
                    self.0 .0,
                    buf.as_ptr(),
                    to_write,
                    &mut written,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::from_raw_os_error(unsafe {
                    GetLastError() as i32
                }));
            }
            Ok(written as usize)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    pub(super) fn open(
        config: &SerialOpenConfig,
    ) -> Result<(WinSerialPort, WinSerialPort), AppError> {
        let device_path = format!(r"\\.\{}", config.port_name);
        let wide: Vec<u16> = device_path.encode_utf16().chain(once(0)).collect();
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            let err = unsafe { GetLastError() };
            return Err(match err {
                ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION => AppError::serial(
                    "SERIAL-BUSY",
                    format!("串口 {} 正被其他程序占用", config.port_name),
                    format!("CreateFileW failed with win32 error {err}"),
                    true,
                ),
                ERROR_FILE_NOT_FOUND => AppError::serial(
                    "SERIAL-OPEN-FAILED",
                    format!("未找到串口设备 {}", config.port_name),
                    format!("CreateFileW failed with win32 error {err}"),
                    false,
                ),
                _ => AppError::serial(
                    "SERIAL-OPEN-FAILED",
                    format!("无法打开串口 {}", config.port_name),
                    format!("CreateFileW failed with win32 error {err}"),
                    true,
                ),
            });
        }

        let boxed = Arc::new(HandleBox(handle));
        let mut dcb = DCB {
            DCBlength: std::mem::size_of::<DCB>() as u32,
            ..Default::default()
        };
        if unsafe { GetCommState(boxed.0, &mut dcb) } == 0 {
            let err = unsafe { GetLastError() };
            return Err(AppError::serial(
                "SERIAL-OPEN-FAILED",
                "无法读取串口设备参数",
                format!("GetCommState failed with win32 error {err}"),
                true,
            ));
        }

        dcb.BaudRate = config.baud_rate;
        dcb.ByteSize = match config.data_bits {
            SerialDataBits::Five => 5,
            SerialDataBits::Six => 6,
            SerialDataBits::Seven => 7,
            SerialDataBits::Eight => 8,
        };
        dcb.StopBits = match config.stop_bits {
            SerialStopBits::One => ONESTOPBIT,
            SerialStopBits::Two => TWOSTOPBITS,
        };
        dcb.Parity = match config.parity {
            SerialParity::None => NOPARITY,
            SerialParity::Odd => ODDPARITY,
            SerialParity::Even => EVENPARITY,
        };

        // Win32 DCB _bitfield layout:
        // bit 0: fBinary, bit 1: fParity, bit 2: fOutxCtsFlow, bit 3: fOutxDsrFlow,
        // bits 4..=5: fDtrControl, bits 8: fOutX, bit 9: fInX, bits 12..=13: fRtsControl
        let mut bits = 1u32; // fBinary = 1
        if config.parity != SerialParity::None {
            bits |= 1 << 1; // fParity = 1
        }
        bits |= 1 << 4; // fDtrControl = DTR_CONTROL_ENABLE (1)
        match config.flow_control {
            SerialFlowControl::None => {
                bits |= 1 << 12; // RTS_CONTROL_ENABLE (1)
            }
            SerialFlowControl::Software => {
                bits |= (1 << 8) | (1 << 9) | (1 << 12); // fOutX | fInX | RTS_CONTROL_ENABLE
            }
            SerialFlowControl::Hardware => {
                bits |= (1 << 2) | (2 << 12); // fOutxCtsFlow | RTS_CONTROL_HANDSHAKE (2)
            }
        }
        dcb._bitfield = bits;

        if unsafe { SetCommState(boxed.0, &dcb) } == 0 {
            let err = unsafe { GetLastError() };
            return Err(AppError::serial(
                "SERIAL-OPEN-FAILED",
                "串口设备不支持当前波特率或帧格式参数",
                format!("SetCommState failed with win32 error {err}"),
                false,
            ));
        }

        let timeouts = COMMTIMEOUTS {
            ReadIntervalTimeout: 10,
            ReadTotalTimeoutMultiplier: 0,
            ReadTotalTimeoutConstant: 30,
            WriteTotalTimeoutMultiplier: 0,
            WriteTotalTimeoutConstant: 1000,
        };
        if unsafe { SetCommTimeouts(boxed.0, &timeouts) } == 0 {
            let err = unsafe { GetLastError() };
            return Err(AppError::serial(
                "SERIAL-OPEN-FAILED",
                "无法设置串口读写超时",
                format!("SetCommTimeouts failed with win32 error {err}"),
                true,
            ));
        }

        let port = WinSerialPort(boxed);
        Ok((port.clone(), port))
    }
}

#[cfg(windows)]
fn open_serial_transport(
    config: &SerialOpenConfig,
) -> Result<(impl Read + Send + 'static, impl Write + Send + 'static), AppError> {
    win32_serial::open(config)
}

#[cfg(not(windows))]
fn open_serial_transport(
    config: &SerialOpenConfig,
) -> Result<(impl Read + Send + 'static, impl Write + Send + 'static), AppError> {
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&config.port_name)
        .map_err(|error| {
            AppError::serial(
                "SERIAL-OPEN-FAILED",
                format!("无法打开串口 {}", config.port_name),
                error.to_string(),
                true,
            )
        })?;
    let writer = file.try_clone().map_err(|error| {
        AppError::serial(
            "SERIAL-OPEN-FAILED",
            "无法复制串口句柄",
            error.to_string(),
            true,
        )
    })?;
    Ok((file, writer))
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Cursor, Read, Write},
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        },
    };

    use tokio::sync::mpsc;

    use crate::models::{
        SaveSerialProfileRequest, SerialDataBits, SerialFlowControl, SerialParity, SerialStopBits,
    };

    use super::{
        read_serial_loop, validate_serial_baud_rate, validate_serial_port_name, write_serial_loop,
        SerialCommand, SerialProfileStore,
    };

    #[test]
    fn validates_serial_port_names_and_baud_rates() {
        assert_eq!(validate_serial_port_name("com3").unwrap(), "COM3");
        assert_eq!(validate_serial_port_name(" COM12 ").unwrap(), "COM12");
        assert_eq!(
            validate_serial_port_name("COM0").unwrap_err().code,
            "SERIAL-INVALID-CONFIG"
        );
        assert_eq!(
            validate_serial_port_name("COM257").unwrap_err().code,
            "SERIAL-INVALID-CONFIG"
        );
        assert_eq!(
            validate_serial_port_name("../COM1").unwrap_err().code,
            "SERIAL-INVALID-CONFIG"
        );
        assert_eq!(
            validate_serial_port_name("COM1\0").unwrap_err().code,
            "SERIAL-INVALID-CONFIG"
        );

        assert_eq!(validate_serial_baud_rate(300).unwrap(), 300);
        assert_eq!(validate_serial_baud_rate(115_200).unwrap(), 115_200);
        assert_eq!(validate_serial_baud_rate(4_000_000).unwrap(), 4_000_000);
        assert_eq!(
            validate_serial_baud_rate(299).unwrap_err().code,
            "SERIAL-INVALID-CONFIG"
        );
        assert_eq!(
            validate_serial_baud_rate(4_000_001).unwrap_err().code,
            "SERIAL-INVALID-CONFIG"
        );
    }

    #[test]
    fn serial_profile_store_crud_and_persistence_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("serial-profiles.json");
        let store = SerialProfileStore::new(path.clone());
        assert!(store.load().unwrap().profiles.is_empty());

        let saved = store
            .save_profile(SaveSerialProfileRequest {
                id: None,
                name: "Router Console".to_owned(),
                port_name: "com4".to_owned(),
                baud_rate: 115_200,
                data_bits: SerialDataBits::Eight,
                stop_bits: SerialStopBits::One,
                parity: SerialParity::None,
                flow_control: SerialFlowControl::None,
            })
            .unwrap();
        assert_eq!(saved.port_name, "COM4");

        let reloaded = store.load().unwrap();
        assert_eq!(reloaded.profiles.len(), 1);
        assert_eq!(reloaded.profiles[0].name, "Router Console");

        store.delete_profile(&saved.id).unwrap();
        assert!(store.load().unwrap().profiles.is_empty());
        assert_eq!(
            store.delete_profile(&saved.id).unwrap_err().code,
            "SERIAL-PROFILE-NOT-FOUND"
        );
    }

    #[test]
    fn serial_reader_and_writer_loops_handle_data_and_close_cleanly() {
        struct ErrorAtEndReader(Cursor<Vec<u8>>);
        impl Read for ErrorAtEndReader {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.read(buf)?;
                if n == 0 {
                    return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "eof"));
                }
                Ok(n)
            }
        }

        #[derive(Clone, Default)]
        struct SharedSink(Arc<Mutex<Vec<u8>>>);
        impl Write for SharedSink {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let (out_tx, mut out_rx) = mpsc::channel(8);
        let stop = Arc::new(AtomicBool::new(false));
        read_serial_loop(
            ErrorAtEndReader(Cursor::new(b"AT\r\nOK\r\n".to_vec())),
            out_tx,
            Arc::clone(&stop),
        );
        assert_eq!(out_rx.blocking_recv().unwrap(), b"AT\r\nOK\r\n");

        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        let sink = SharedSink::default();
        cmd_tx
            .blocking_send(SerialCommand::Data(b"ATZ\r".to_vec()))
            .unwrap();
        cmd_tx.blocking_send(SerialCommand::Close).unwrap();
        write_serial_loop(sink.clone(), cmd_rx, Arc::clone(&stop));
        assert!(stop.load(Ordering::SeqCst));
        assert_eq!(*sink.0.lock().unwrap(), b"ATZ\r");
    }
}
