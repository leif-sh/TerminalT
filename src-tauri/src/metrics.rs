use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use chrono::Utc;
use russh::{client, ChannelMsg};
use tokio::sync::oneshot;

use crate::{
    diagnostics::sanitize,
    error::AppError,
    models::{
        MetricCpu, MetricDisk, MetricDiskIo, MetricMemory, MetricNetworkInterface,
        MetricSystemInfo, ProcessSignal, RemoteExecHostResult, RemoteExecStatus,
        RemoteProcessEntry, RemoteProcessList, ServerMetricsSnapshot,
    },
    ssh_client::VerifiedHandler,
};

const METRICS_TIMEOUT: Duration = Duration::from_secs(5);
const METRICS_MAX_OUTPUT_BYTES: usize = 256 * 1024;
const PROCESS_LIST_TIMEOUT: Duration = Duration::from_secs(5);
const PROCESS_LIST_MAX_OUTPUT_BYTES: usize = 256 * 1024;
const PROCESS_SIGNAL_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug)]
struct CpuCounterSample {
    user: u64,
    nice: u64,
    system: u64,
    idle: u64,
    iowait: u64,
    irq: u64,
    softirq: u64,
    steal: u64,
}

impl CpuCounterSample {
    fn total(self) -> u64 {
        self.user
            .saturating_add(self.nice)
            .saturating_add(self.system)
            .saturating_add(self.idle)
            .saturating_add(self.iowait)
            .saturating_add(self.irq)
            .saturating_add(self.softirq)
            .saturating_add(self.steal)
    }

    fn idle_all(self) -> u64 {
        self.idle.saturating_add(self.iowait)
    }

    fn user_all(self) -> u64 {
        self.user.saturating_add(self.nice)
    }

    fn system_all(self) -> u64 {
        self.system
            .saturating_add(self.irq)
            .saturating_add(self.softirq)
    }
}

#[derive(Clone, Copy, Debug)]
struct DirectCpuUsage {
    total: f64,
    user: Option<f64>,
    sys: Option<f64>,
}

#[derive(Clone, Debug, Default)]
struct ParsedCpuRaw {
    total: Option<CpuCounterSample>,
    cores: Vec<CpuCounterSample>,
    direct_usage: Option<DirectCpuUsage>,
}

#[derive(Default)]
pub struct MetricsSessionState {
    last_captured_at: Option<Instant>,
    last_cpu_total: Option<CpuCounterSample>,
    last_cpu_cores: Vec<CpuCounterSample>,
    last_disk_sectors: Option<(u64, u64)>,
    last_net_bytes: HashMap<String, (u64, u64)>,
}

pub(crate) struct RawExecOutput {
    pub exit_code: Option<u32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub truncated: bool,
}

pub(crate) async fn run_ssh_exec_channel(
    handle: &client::Handle<VerifiedHandler>,
    command: &str,
    timeout: Duration,
    max_output_bytes: usize,
    mut cancel: Option<oneshot::Receiver<()>>,
) -> Result<RawExecOutput, AppError> {
    let mut channel = tokio::time::timeout(timeout, handle.channel_open_session())
        .await
        .map_err(|_| {
            AppError::monitor(
                "MONITOR-TIMEOUT",
                "打开远端执行通道超时",
                "channel open timed out",
                true,
            )
        })?
        .map_err(|error| {
            AppError::operations(
                "BATCH-EXEC-FAILED",
                "无法打开远端执行通道",
                sanitize(&error.to_string()),
                true,
            )
        })?;

    if let Err(error) = channel.exec(true, command.as_bytes()).await {
        let _ = channel.close().await;
        return Err(AppError::operations(
            "BATCH-EXEC-FAILED",
            "无法在远端启动命令执行",
            sanitize(&error.to_string()),
            true,
        ));
    }

    let deadline = tokio::time::Instant::now() + timeout;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut truncated = false;
    let mut exit_code = None;
    let mut got_eof = false;

    loop {
        let sleep = tokio::time::sleep_until(deadline);
        tokio::pin!(sleep);

        tokio::select! {
            _ = &mut sleep => {
                let _ = channel.close().await;
                return Err(AppError::monitor(
                    "MONITOR-TIMEOUT",
                    "远端命令执行超时",
                    format!("exec timed out after {}s", timeout.as_secs()),
                    true,
                ));
            }
            _ = async {
                if let Some(rx) = cancel.as_mut() {
                    let _ = rx.await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {
                let _ = channel.close().await;
                return Err(AppError::cancelled());
            }
            message = channel.wait() => match message {
                Some(ChannelMsg::Data { data }) => {
                    append_bounded(&mut stdout, &data, max_output_bytes, &mut truncated);
                }
                Some(ChannelMsg::ExtendedData { ext: 1, data }) => {
                    append_bounded(&mut stderr, &data, max_output_bytes, &mut truncated);
                }
                Some(ChannelMsg::ExtendedData { data, .. }) => {
                    append_bounded(&mut stdout, &data, max_output_bytes, &mut truncated);
                }
                Some(ChannelMsg::ExitStatus { exit_status }) => {
                    exit_code = Some(exit_status);
                    if got_eof {
                        break;
                    }
                }
                Some(ChannelMsg::Eof) => {
                    got_eof = true;
                    if exit_code.is_some() {
                        break;
                    }
                }
                Some(ChannelMsg::Close) | None => break,
                _ => {}
            }
        }
    }

    Ok(RawExecOutput {
        exit_code,
        stdout,
        stderr,
        truncated,
    })
}

fn append_bounded(target: &mut Vec<u8>, chunk: &[u8], cap: usize, truncated: &mut bool) {
    if target.len() >= cap {
        if !chunk.is_empty() {
            *truncated = true;
        }
        return;
    }
    let remaining = cap - target.len();
    if chunk.len() > remaining {
        target.extend_from_slice(&chunk[..remaining]);
        *truncated = true;
    } else {
        target.extend_from_slice(chunk);
    }
}

pub async fn execute_remote_command(
    handle: &client::Handle<VerifiedHandler>,
    session_id: String,
    command: String,
    timeout: Duration,
    max_output_bytes: usize,
    cancel: oneshot::Receiver<()>,
) -> RemoteExecHostResult {
    let started = Instant::now();
    match run_ssh_exec_channel(handle, &command, timeout, max_output_bytes, Some(cancel)).await {
        Ok(raw) => {
            let duration_ms = started.elapsed().as_millis() as u64;
            let stdout = String::from_utf8_lossy(&raw.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&raw.stderr).into_owned();
            let succeeded = raw.exit_code == Some(0);
            RemoteExecHostResult {
                session_id,
                status: if succeeded {
                    RemoteExecStatus::Succeeded
                } else {
                    RemoteExecStatus::Failed
                },
                exit_code: raw.exit_code,
                stdout,
                stderr,
                truncated: raw.truncated,
                duration_ms,
                error_code: (!succeeded).then(|| "BATCH-EXEC-FAILED".to_owned()),
                error_message: (!succeeded).then(|| {
                    raw.exit_code
                        .map(|code| format!("远端命令退出码 {code}"))
                        .unwrap_or_else(|| "远端命令未返回退出码".to_owned())
                }),
            }
        }
        Err(error) => {
            let duration_ms = started.elapsed().as_millis() as u64;
            let status = match error.code {
                "MONITOR-TIMEOUT" => RemoteExecStatus::TimedOut,
                "OPERATION-CANCELLED" => RemoteExecStatus::Cancelled,
                _ => RemoteExecStatus::Failed,
            };
            let error_code = if error.code == "MONITOR-TIMEOUT" {
                "BATCH-EXEC-TIMEOUT".to_owned()
            } else {
                error.code.to_owned()
            };
            RemoteExecHostResult {
                session_id,
                status,
                exit_code: None,
                stdout: String::new(),
                stderr: String::new(),
                truncated: false,
                duration_ms,
                error_code: Some(error_code),
                error_message: Some(error.message),
            }
        }
    }
}

const METRICS_PROBE_SCRIPT: &str = r#"LC_ALL=C sh -c '
OS=$(uname -s 2>/dev/null || echo unknown)
REL=$(uname -r 2>/dev/null || echo "")
ARCH=$(uname -m 2>/dev/null || echo "")
HOST=$(hostname 2>/dev/null || uname -n 2>/dev/null || echo "")
echo "sys_os=$OS"
echo "sys_kernel=$REL"
echo "sys_arch=$ARCH"
echo "sys_host=$HOST"
if [ -r /proc/stat ]; then
  echo "platform=linux"
  if [ -r /etc/os-release ]; then
    DISTRO=$(awk -F= "/^PRETTY_NAME=/{gsub(/\"/,\"\",\$2);print \$2;exit}" /etc/os-release 2>/dev/null)
    echo "sys_distro=$DISTRO"
  fi
  IPS=$( (ip -o -4 addr show scope global 2>/dev/null | awk "{print \$4}" | cut -d/ -f1; hostname -I 2>/dev/null) | tr "\n" " " )
  echo "sys_ips=$IPS"
  printf "uptime="; cut -d" " -f1 /proc/uptime 2>/dev/null
  printf "load="; cat /proc/loadavg 2>/dev/null
  awk "/MemTotal/{t=\$2}/MemAvailable/{a=\$2}/MemFree/{f=\$2}/Buffers/{b=\$2}/^Cached:/{c=\$2}END{if(a==0&&t>0)a=f+b+c;if(t>0)printf \"memory=%d,%d\\n\",t*1024,a*1024}" /proc/meminfo 2>/dev/null
  echo "__CPU_STAT__"
  grep "^cpu" /proc/stat 2>/dev/null
  echo "__DISK_DF__"
  df -P -k 2>/dev/null
  echo "__DISK_IO__"
  cat /proc/diskstats 2>/dev/null
  echo "__NET_DEV__"
  cat /proc/net/dev 2>/dev/null
elif [ "$OS" = "Darwin" ]; then
  echo "platform=macos"
  PROD=$(sw_vers -productName 2>/dev/null)
  VER=$(sw_vers -productVersion 2>/dev/null)
  echo "sys_distro=$PROD $VER"
  CORES=$(sysctl -n hw.ncpu 2>/dev/null)
  echo "sys_cores=$CORES"
  IPS=$(ifconfig 2>/dev/null | awk "/inet / && \$2 != \"127.0.0.1\" {print \$2}" | tr "\n" " ")
  echo "sys_ips=$IPS"
  BOOT=$(sysctl -n kern.boottime 2>/dev/null | awk -F"sec = |," "{print \$2}")
  NOW=$(date +%s 2>/dev/null)
  if [ -n "$BOOT" ] && [ -n "$NOW" ]; then echo "uptime=$((NOW - BOOT))"; fi
  LOAD=$(sysctl -n vm.loadavg 2>/dev/null | tr -d "{}")
  echo "load=$LOAD"
  MEM_TOTAL=$(sysctl -n hw.memsize 2>/dev/null)
  VM_AVAIL=$(vm_stat 2>/dev/null | awk -v ps=4096 "/page size of/{for(i=1;i<=NF;i++)if(\$i+0>0)ps=\$i+0}/Pages free:/{f=\$NF+0}/Pages inactive:/{inact=\$NF+0}END{printf \"%d\",(f+inact)*ps}")
  if [ -n "$MEM_TOTAL" ] && [ -n "$VM_AVAIL" ]; then echo "memory=$MEM_TOTAL,$VM_AVAIL"; fi
  TOP_CPU=$(top -l 1 -n 0 2>/dev/null | awk -F: "/CPU usage/{print \$2;exit}")
  if [ -n "$TOP_CPU" ]; then echo "cpu_usage=$TOP_CPU"; fi
  echo "__DISK_DF__"
  df -P -k 2>/dev/null
  echo "__NET_STAT__"
  netstat -ibn 2>/dev/null
else
  echo "platform=$OS"
  CORES=$(sysctl -n hw.ncpu 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null)
  echo "sys_cores=$CORES"
  BOOT=$(sysctl -n kern.boottime 2>/dev/null | awk -F"sec = |," "{print \$2}")
  NOW=$(date +%s 2>/dev/null)
  if [ -n "$BOOT" ] && [ -n "$NOW" ]; then echo "uptime=$((NOW - BOOT))"; fi
  LOAD=$(sysctl -n vm.loadavg 2>/dev/null | tr -d "{}" || uptime 2>/dev/null | awk -F"load average[s]*: " "{print \$2}" | tr "," " ")
  echo "load=$LOAD"
  MEM_TOTAL=$(sysctl -n hw.physmem 2>/dev/null)
  if [ -n "$MEM_TOTAL" ]; then echo "memory=$MEM_TOTAL,$((MEM_TOTAL / 2))"; fi
  echo "__DISK_DF__"
  df -P -k 2>/dev/null
  echo "__NET_STAT__"
  netstat -ibn 2>/dev/null
fi
'"#;

pub async fn collect_server_metrics(
    handle: &client::Handle<VerifiedHandler>,
    session_id: String,
    state: Arc<Mutex<MetricsSessionState>>,
) -> Result<ServerMetricsSnapshot, AppError> {
    let raw = run_ssh_exec_channel(
        handle,
        METRICS_PROBE_SCRIPT,
        METRICS_TIMEOUT,
        METRICS_MAX_OUTPUT_BYTES,
        None,
    )
    .await
    .map_err(|error| {
        if error.code == "MONITOR-TIMEOUT" {
            AppError::monitor(
                "MONITOR-TIMEOUT",
                "监控采集超时",
                error
                    .technical_details
                    .unwrap_or_else(|| "timeout".to_owned()),
                true,
            )
        } else {
            AppError::monitor(
                "MONITOR-COLLECTION-FAILED",
                "监控数据采集失败",
                error.technical_details.unwrap_or(error.message),
                true,
            )
        }
    })?;

    let output = String::from_utf8(raw.stdout).map_err(|_| {
        AppError::monitor(
            "MONITOR-COLLECTION-FAILED",
            "监控输出不是有效的 UTF-8",
            "invalid UTF-8 output",
            true,
        )
    })?;
    let mut guard = state.lock().map_err(|_| {
        AppError::monitor(
            "MONITOR-COLLECTION-FAILED",
            "监控状态服务不可用",
            "metrics session state poisoned",
            true,
        )
    })?;
    parse_metrics_with_state(session_id, &output, Instant::now(), &mut guard)
}

pub(crate) fn parse_metrics_with_state(
    session_id: String,
    output: &str,
    now: Instant,
    state: &mut MetricsSessionState,
) -> Result<ServerMetricsSnapshot, AppError> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Section {
        Header,
        CpuStat,
        DiskDf,
        DiskIo,
        NetDev,
        NetStat,
    }

    let mut section = Section::Header;
    let mut platform = "unknown".to_owned();
    let mut sys_os = None;
    let mut sys_distro = None;
    let mut sys_kernel = None;
    let mut sys_arch = None;
    let mut sys_host = None;
    let mut sys_cores = None;
    let mut sys_ips = Vec::new();

    let mut uptime = None;
    let mut load = None;
    let mut memory = None;
    let mut cpu_raw = ParsedCpuRaw::default();
    let mut disks = Vec::new();
    let mut disk_totals: Option<(u64, u64)> = None;
    let mut net_totals: HashMap<String, (u64, u64)> = HashMap::new();

    for line in output.lines() {
        let trimmed = line.trim();
        match trimmed {
            "__CPU_STAT__" => {
                section = Section::CpuStat;
                continue;
            }
            "__DISK_DF__" => {
                section = Section::DiskDf;
                continue;
            }
            "__DISK_IO__" => {
                section = Section::DiskIo;
                continue;
            }
            "__NET_DEV__" => {
                section = Section::NetDev;
                continue;
            }
            "__NET_STAT__" => {
                section = Section::NetStat;
                continue;
            }
            _ => {}
        }

        match section {
            Section::Header => {
                if let Some(value) = line.strip_prefix("platform=") {
                    let norm = normalize_platform(value.trim());
                    if norm != "unknown" {
                        platform = norm;
                    }
                } else if let Some(value) = line.strip_prefix("sys_os=") {
                    let v = value.trim();
                    if !v.is_empty() {
                        sys_os = Some(v.to_owned());
                        if platform == "unknown" {
                            platform = normalize_platform(v);
                        }
                    }
                } else if let Some(value) = line.strip_prefix("sys_distro=") {
                    let v = value.trim();
                    if !v.is_empty() {
                        sys_distro = Some(v.to_owned());
                    }
                } else if let Some(value) = line.strip_prefix("sys_kernel=") {
                    let v = value.trim();
                    if !v.is_empty() {
                        sys_kernel = Some(v.to_owned());
                    }
                } else if let Some(value) = line.strip_prefix("sys_arch=") {
                    let v = value.trim();
                    if !v.is_empty() {
                        sys_arch = Some(v.to_owned());
                    }
                } else if let Some(value) = line.strip_prefix("sys_host=") {
                    let v = value.trim();
                    if !v.is_empty() {
                        sys_host = Some(v.to_owned());
                    }
                } else if let Some(value) = line.strip_prefix("sys_cores=") {
                    sys_cores = value.trim().parse::<u32>().ok();
                } else if let Some(value) = line.strip_prefix("sys_ips=") {
                    let mut seen = HashSet::new();
                    for ip in value.split_whitespace() {
                        let ip = ip.trim();
                        if !ip.is_empty() && !ip.starts_with("127.") && seen.insert(ip.to_owned()) {
                            sys_ips.push(ip.to_owned());
                        }
                    }
                } else if let Some(value) = line.strip_prefix("uptime=") {
                    uptime = value.trim().parse::<f64>().ok().map(|v| v.max(0.0) as u64);
                } else if let Some(value) = line.strip_prefix("load=") {
                    let values = value
                        .split_whitespace()
                        .take(3)
                        .filter_map(|item| item.parse::<f64>().ok())
                        .collect::<Vec<_>>();
                    if values.len() == 3 {
                        load = Some([values[0], values[1], values[2]]);
                    }
                } else if let Some(value) = line.strip_prefix("memory=") {
                    let values = value
                        .split(',')
                        .filter_map(|item| item.trim().parse::<u64>().ok())
                        .collect::<Vec<_>>();
                    if values.len() == 2 && values[0] > 0 {
                        let avail = values[1].min(values[0]);
                        memory = Some(MetricMemory {
                            total: values[0],
                            used: values[0].saturating_sub(avail),
                            available: avail,
                        });
                    }
                } else if let Some(value) = line.strip_prefix("cpu_usage=") {
                    cpu_raw.direct_usage = parse_macos_top_cpu(value);
                }
            }
            Section::CpuStat => {
                if let Some((label, sample)) = parse_proc_stat_line(trimmed) {
                    if label == "cpu" {
                        cpu_raw.total = Some(sample);
                    } else if label.starts_with("cpu")
                        && label[3..].bytes().all(|b| b.is_ascii_digit())
                    {
                        cpu_raw.cores.push(sample);
                    }
                }
            }
            Section::DiskDf => {
                if let Some(disk) = parse_df_line(trimmed) {
                    disks.push(disk);
                }
            }
            Section::DiskIo => {
                if let Some((r_sec, w_sec)) = parse_diskstats_line(trimmed) {
                    let entry = disk_totals.get_or_insert((0, 0));
                    entry.0 = entry.0.saturating_add(r_sec);
                    entry.1 = entry.1.saturating_add(w_sec);
                }
            }
            Section::NetDev => {
                if let Some((name, rx, tx)) = parse_proc_net_dev_line(trimmed) {
                    if !is_loopback_iface(&name) {
                        net_totals.insert(name, (rx, tx));
                    }
                }
            }
            Section::NetStat => {
                if let Some((name, rx, tx)) = parse_netstat_ibn_line(trimmed) {
                    if !is_loopback_iface(&name) {
                        net_totals
                            .entry(name)
                            .and_modify(|existing| {
                                existing.0 = existing.0.max(rx);
                                existing.1 = existing.1.max(tx);
                            })
                            .or_insert((rx, tx));
                    }
                }
            }
        }
    }

    if uptime.is_none()
        && load.is_none()
        && memory.is_none()
        && cpu_raw.total.is_none()
        && cpu_raw.direct_usage.is_none()
        && disks.is_empty()
    {
        return Err(AppError::monitor(
            "MONITOR-UNSUPPORTED",
            "远端系统不支持指标监控",
            "no supported metrics returned by probe",
            false,
        ));
    }

    let elapsed_secs = state
        .last_captured_at
        .map(|prev| now.saturating_duration_since(prev).as_secs_f64())
        .filter(|secs| *secs > 0.01);

    let cpu = compute_cpu_metric(&cpu_raw, state);
    let disk_io = compute_disk_io(disk_totals, elapsed_secs, state);
    let networks = compute_network_interfaces(&net_totals, elapsed_secs, state);

    state.last_captured_at = Some(now);
    if !cpu_raw.cores.is_empty() && sys_cores.is_none() {
        sys_cores = Some(cpu_raw.cores.len() as u32);
    }

    let system = if sys_host.is_some()
        || sys_distro.is_some()
        || sys_os.is_some()
        || sys_kernel.is_some()
        || sys_arch.is_some()
        || !sys_ips.is_empty()
        || sys_cores.is_some()
    {
        Some(MetricSystemInfo {
            hostname: sys_host,
            os_name: sys_distro.or(sys_os),
            kernel: sys_kernel,
            arch: sys_arch,
            ip_addresses: sys_ips,
            cpu_cores: sys_cores,
        })
    } else {
        None
    };

    Ok(ServerMetricsSnapshot {
        session_id,
        captured_at: Utc::now().to_rfc3339(),
        platform,
        uptime_seconds: uptime,
        load,
        memory,
        system,
        cpu,
        disks,
        disk_io,
        networks,
    })
}

fn normalize_platform(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    if lower == "linux" {
        "linux".to_owned()
    } else if lower == "darwin" || lower == "macos" {
        "macos".to_owned()
    } else if lower == "freebsd" {
        "freebsd".to_owned()
    } else if lower.contains("bsd") {
        "bsd".to_owned()
    } else if lower.is_empty() {
        "unknown".to_owned()
    } else {
        lower
    }
}

fn compute_cpu_metric(raw: &ParsedCpuRaw, state: &mut MetricsSessionState) -> Option<MetricCpu> {
    if let Some(current_total) = raw.total {
        let result = if let Some(prev_total) = state.last_cpu_total {
            let total_delta = current_total.total().saturating_sub(prev_total.total());
            let idle_delta = current_total
                .idle_all()
                .saturating_sub(prev_total.idle_all());
            let (total_pct, user_pct, sys_pct, iowait_pct) = if total_delta > 0 {
                let busy = total_delta.saturating_sub(idle_delta) as f64;
                let total_f = total_delta as f64;
                let user = current_total
                    .user_all()
                    .saturating_sub(prev_total.user_all()) as f64;
                let sys = current_total
                    .system_all()
                    .saturating_sub(prev_total.system_all()) as f64;
                let iowait = current_total.iowait.saturating_sub(prev_total.iowait) as f64;
                (
                    round_one_decimal((busy / total_f * 100.0).clamp(0.0, 100.0)),
                    Some(round_one_decimal(
                        (user / total_f * 100.0).clamp(0.0, 100.0),
                    )),
                    Some(round_one_decimal((sys / total_f * 100.0).clamp(0.0, 100.0))),
                    Some(round_one_decimal(
                        (iowait / total_f * 100.0).clamp(0.0, 100.0),
                    )),
                )
            } else {
                (0.0, Some(0.0), Some(0.0), Some(0.0))
            };

            let core_percents = raw
                .cores
                .iter()
                .enumerate()
                .map(|(index, core)| {
                    if let Some(prev_core) = state.last_cpu_cores.get(index) {
                        let dt = core.total().saturating_sub(prev_core.total());
                        let di = core.idle_all().saturating_sub(prev_core.idle_all());
                        if dt > 0 {
                            round_one_decimal(
                                (dt.saturating_sub(di) as f64 / dt as f64 * 100.0)
                                    .clamp(0.0, 100.0),
                            )
                        } else {
                            0.0
                        }
                    } else {
                        0.0
                    }
                })
                .collect();

            MetricCpu {
                total_percent: total_pct,
                core_percents,
                user_percent: user_pct,
                system_percent: sys_pct,
                iowait_percent: iowait_pct,
                sample_mode: "delta".to_owned(),
            }
        } else {
            MetricCpu {
                total_percent: 0.0,
                core_percents: vec![0.0; raw.cores.len()],
                user_percent: None,
                system_percent: None,
                iowait_percent: None,
                sample_mode: "pending".to_owned(),
            }
        };

        state.last_cpu_total = Some(current_total);
        state.last_cpu_cores = raw.cores.clone();
        return Some(result);
    }

    if let Some(usage) = raw.direct_usage {
        return Some(MetricCpu {
            total_percent: usage.total,
            core_percents: Vec::new(),
            user_percent: usage.user,
            system_percent: usage.sys,
            iowait_percent: None,
            sample_mode: "snapshot".to_owned(),
        });
    }

    None
}

fn compute_disk_io(
    totals: Option<(u64, u64)>,
    elapsed_secs: Option<f64>,
    state: &mut MetricsSessionState,
) -> Option<MetricDiskIo> {
    let (read_sectors, write_sectors) = totals?;
    let total_read_bytes = read_sectors.saturating_mul(512);
    let total_write_bytes = write_sectors.saturating_mul(512);
    let (read_rate, write_rate) = match (state.last_disk_sectors, elapsed_secs) {
        (Some((prev_r, prev_w)), Some(secs)) => {
            let dr = read_sectors.saturating_sub(prev_r).saturating_mul(512) as f64 / secs;
            let dw = write_sectors.saturating_sub(prev_w).saturating_mul(512) as f64 / secs;
            (dr.max(0.0), dw.max(0.0))
        }
        _ => (0.0, 0.0),
    };
    state.last_disk_sectors = Some((read_sectors, write_sectors));
    Some(MetricDiskIo {
        read_bytes_per_sec: read_rate,
        write_bytes_per_sec: write_rate,
        total_read_bytes,
        total_write_bytes,
    })
}

fn compute_network_interfaces(
    totals: &HashMap<String, (u64, u64)>,
    elapsed_secs: Option<f64>,
    state: &mut MetricsSessionState,
) -> Vec<MetricNetworkInterface> {
    let mut interfaces = totals
        .iter()
        .map(|(name, &(rx, tx))| {
            let (rx_rate, tx_rate) = match (state.last_net_bytes.get(name), elapsed_secs) {
                (Some(&(prev_rx, prev_tx)), Some(secs)) => (
                    rx.saturating_sub(prev_rx) as f64 / secs,
                    tx.saturating_sub(prev_tx) as f64 / secs,
                ),
                _ => (0.0, 0.0),
            };
            MetricNetworkInterface {
                name: name.clone(),
                rx_bytes_per_sec: rx_rate.max(0.0),
                tx_bytes_per_sec: tx_rate.max(0.0),
                total_rx_bytes: rx,
                total_tx_bytes: tx,
            }
        })
        .collect::<Vec<_>>();
    interfaces.sort_by(|a, b| a.name.cmp(&b.name));
    state.last_net_bytes = totals.clone();
    interfaces
}

fn parse_proc_stat_line(line: &str) -> Option<(&str, CpuCounterSample)> {
    let mut parts = line.split_whitespace();
    let label = parts.next()?;
    if !label.starts_with("cpu") {
        return None;
    }
    let nums = parts
        .take(8)
        .filter_map(|item| item.parse::<u64>().ok())
        .collect::<Vec<_>>();
    if nums.len() < 4 {
        return None;
    }
    Some((
        label,
        CpuCounterSample {
            user: nums[0],
            nice: nums[1],
            system: nums[2],
            idle: nums[3],
            iowait: *nums.get(4).unwrap_or(&0),
            irq: *nums.get(5).unwrap_or(&0),
            softirq: *nums.get(6).unwrap_or(&0),
            steal: *nums.get(7).unwrap_or(&0),
        },
    ))
}

fn parse_macos_top_cpu(raw: &str) -> Option<DirectCpuUsage> {
    // Format: "12.50% user, 6.25% sys, 81.25% idle"
    let mut user = None;
    let mut sys = None;
    let mut idle = None;
    for part in raw.split(',') {
        let trimmed = part.trim();
        let num = trimmed
            .split('%')
            .next()
            .and_then(|v| v.trim().parse::<f64>().ok());
        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("user") {
            user = num;
        } else if lower.contains("sys") {
            sys = num;
        } else if lower.contains("idle") {
            idle = num;
        }
    }
    let total = match (user, sys, idle) {
        (_, _, Some(i)) => (100.0 - i).clamp(0.0, 100.0),
        (Some(u), Some(s), None) => (u + s).clamp(0.0, 100.0),
        _ => return None,
    };
    Some(DirectCpuUsage {
        total: round_one_decimal(total),
        user,
        sys,
    })
}

fn parse_df_line(line: &str) -> Option<MetricDisk> {
    if line.is_empty() || line.starts_with("Filesystem") {
        return None;
    }
    let parts = line.split_whitespace().collect::<Vec<_>>();
    if parts.len() < 6 {
        return None;
    }
    let fs = parts[0];
    if is_pseudo_filesystem(fs, parts[5..].join(" ").as_str()) {
        return None;
    }
    let total_kb = parts[1].parse::<u64>().ok()?;
    let used_kb = parts[2].parse::<u64>().ok()?;
    let avail_kb = parts[3].parse::<u64>().ok()?;
    if total_kb == 0 {
        return None;
    }
    let mount_point = parts[5..].join(" ");
    let pct = parts[4]
        .trim_end_matches('%')
        .parse::<f64>()
        .unwrap_or_else(|_| (used_kb as f64 / total_kb as f64 * 100.0).clamp(0.0, 100.0));
    Some(MetricDisk {
        mount_point,
        filesystem: fs.to_owned(),
        total_bytes: total_kb.saturating_mul(1024),
        used_bytes: used_kb.saturating_mul(1024),
        available_bytes: avail_kb.saturating_mul(1024),
        usage_percent: round_one_decimal(pct.clamp(0.0, 100.0)),
    })
}

fn is_pseudo_filesystem(fs: &str, mount: &str) -> bool {
    let lower_fs = fs.to_ascii_lowercase();
    if matches!(
        lower_fs.as_str(),
        "tmpfs"
            | "devtmpfs"
            | "udev"
            | "overlay"
            | "squashfs"
            | "proc"
            | "sysfs"
            | "devfs"
            | "efivarfs"
            | "none"
    ) || lower_fs.starts_with("cgroup")
        || lower_fs.starts_with("map ")
    {
        return true;
    }
    mount.starts_with("/snap/") || mount.starts_with("/System/Volumes/Preboot")
}

fn parse_diskstats_line(line: &str) -> Option<(u64, u64)> {
    let parts = line.split_whitespace().collect::<Vec<_>>();
    // /proc/diskstats has >= 14 columns: major minor name rd_ios rd_merges rd_sectors ... wr_ios wr_merges wr_sectors
    if parts.len() < 10 {
        return None;
    }
    let name = parts[2];
    if !is_whole_disk_name(name) {
        return None;
    }
    let read_sectors = parts[5].parse::<u64>().ok()?;
    let write_sectors = parts[9].parse::<u64>().ok()?;
    Some((read_sectors, write_sectors))
}

fn is_whole_disk_name(name: &str) -> bool {
    if name.starts_with("loop") || name.starts_with("ram") || name.starts_with("zram") {
        return false;
    }
    if name.starts_with("nvme") {
        // nvme0n1 is whole disk; nvme0n1p1 is partition
        if let Some(pos) = name.find('n') {
            let tail = &name[pos + 1..];
            return !tail.is_empty()
                && !tail.contains('p')
                && tail.bytes().all(|b| b.is_ascii_digit());
        }
        return false;
    }
    if name.starts_with("mmcblk") {
        return !name.contains('p');
    }
    if let Some(rest) = name.strip_prefix("dm-") {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    }
    for prefix in ["sd", "vd", "xvd", "hd"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphabetic());
        }
    }
    false
}

fn parse_proc_net_dev_line(line: &str) -> Option<(String, u64, u64)> {
    let (iface, stats) = line.split_once(':')?;
    let name = iface.trim();
    if name.is_empty() {
        return None;
    }
    let cols = stats
        .split_whitespace()
        .filter_map(|item| item.parse::<u64>().ok())
        .collect::<Vec<_>>();
    // /proc/net/dev: rx_bytes is col 0, tx_bytes is col 8
    if cols.len() < 9 {
        return None;
    }
    Some((name.to_owned(), cols[0], cols[8]))
}

fn parse_netstat_ibn_line(line: &str) -> Option<(String, u64, u64)> {
    if line.is_empty() || line.starts_with("Name") {
        return None;
    }
    let parts = line.split_whitespace().collect::<Vec<_>>();
    // BSD/macOS netstat -ibn: Name Mtu Network Address Ipkts Ierrs Ibytes Opkts Oerrs Obytes [Coll]
    if parts.len() < 10 {
        return None;
    }
    let name = parts[0].trim_end_matches('*');
    if name.is_empty() {
        return None;
    }
    // Only take Link rows or rows where Ibytes (idx 6) and Obytes (idx 9) parse cleanly as u64
    let ibytes = parts[6].parse::<u64>().ok()?;
    let obytes = parts[9].parse::<u64>().ok()?;
    Some((name.to_owned(), ibytes, obytes))
}

fn is_loopback_iface(name: &str) -> bool {
    name == "lo" || name.starts_with("lo0")
}

fn round_one_decimal(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

pub async fn list_remote_processes(
    handle: &client::Handle<VerifiedHandler>,
    session_id: String,
    limit: u16,
) -> Result<RemoteProcessList, AppError> {
    let clamped_limit = usize::from(limit.clamp(1, 500));
    const COMMAND: &str = "LC_ALL=C ps -eo pid=,ppid=,user=,%cpu=,%mem=,rss=,stat=,comm=,args= 2>/dev/null || LC_ALL=C ps -eo pid=,user=,%cpu=,%mem=,rss=,args= 2>/dev/null";
    let raw = run_ssh_exec_channel(
        handle,
        COMMAND,
        PROCESS_LIST_TIMEOUT,
        PROCESS_LIST_MAX_OUTPUT_BYTES,
        None,
    )
    .await
    .map_err(|error| {
        AppError::monitor(
            "MONITOR-PROCESS-LIST-FAILED",
            "获取远端进程列表失败",
            error.technical_details.unwrap_or(error.message),
            true,
        )
    })?;

    let output = String::from_utf8_lossy(&raw.stdout);
    Ok(parse_process_list(session_id, &output, clamped_limit))
}

pub(crate) fn parse_process_list(
    session_id: String,
    output: &str,
    limit: usize,
) -> RemoteProcessList {
    let mut processes = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let tokens = trimmed.split_whitespace().collect::<Vec<_>>();
        if tokens.len() >= 9 {
            if let (Ok(pid), Ok(ppid), Ok(cpu), Ok(mem), Ok(rss_kb)) = (
                tokens[0].parse::<u32>(),
                tokens[1].parse::<u32>(),
                tokens[3].parse::<f64>(),
                tokens[4].parse::<f64>(),
                tokens[5].parse::<u64>(),
            ) {
                processes.push(RemoteProcessEntry {
                    pid,
                    ppid: Some(ppid),
                    user: tokens[2].to_owned(),
                    cpu_percent: cpu,
                    memory_percent: mem,
                    rss_bytes: rss_kb.saturating_mul(1024),
                    state: tokens[6].to_owned(),
                    command: tokens[7].to_owned(),
                    args: tokens[8..].join(" "),
                });
                continue;
            }
        }
        if tokens.len() >= 6 {
            if let (Ok(pid), Ok(cpu), Ok(mem), Ok(rss_kb)) = (
                tokens[0].parse::<u32>(),
                tokens[2].parse::<f64>(),
                tokens[3].parse::<f64>(),
                tokens[4].parse::<u64>(),
            ) {
                let cmd = tokens[5].rsplit('/').next().unwrap_or(tokens[5]).to_owned();
                processes.push(RemoteProcessEntry {
                    pid,
                    ppid: None,
                    user: tokens[1].to_owned(),
                    cpu_percent: cpu,
                    memory_percent: mem,
                    rss_bytes: rss_kb.saturating_mul(1024),
                    state: "-".to_owned(),
                    command: cmd,
                    args: tokens[5..].join(" "),
                });
            }
        }
    }

    let total_count = processes.len();
    processes.sort_by(|a, b| {
        b.cpu_percent
            .total_cmp(&a.cpu_percent)
            .then_with(|| b.rss_bytes.cmp(&a.rss_bytes))
            .then_with(|| a.pid.cmp(&b.pid))
    });
    processes.truncate(limit);

    RemoteProcessList {
        session_id,
        captured_at: Utc::now().to_rfc3339(),
        total_count,
        processes,
    }
}

pub async fn signal_remote_process(
    handle: &client::Handle<VerifiedHandler>,
    pid: u32,
    signal: ProcessSignal,
) -> Result<(), AppError> {
    let command = build_signal_command(pid, signal)?;
    let raw = run_ssh_exec_channel(handle, &command, PROCESS_SIGNAL_TIMEOUT, 16 * 1024, None)
        .await
        .map_err(|error| {
            AppError::monitor(
                "MONITOR-PROCESS-SIGNAL-FAILED",
                "向远端进程发送信号失败",
                error.technical_details.unwrap_or(error.message),
                true,
            )
        })?;
    if raw.exit_code != Some(0) {
        let stderr = sanitize(&String::from_utf8_lossy(&raw.stderr));
        return Err(AppError::monitor(
            "MONITOR-PROCESS-SIGNAL-FAILED",
            "远端进程拒绝或未能执行信号操作",
            if stderr.is_empty() {
                format!("kill exited with {:?}", raw.exit_code)
            } else {
                stderr
            },
            false,
        ));
    }
    Ok(())
}

pub(crate) fn build_signal_command(pid: u32, signal: ProcessSignal) -> Result<String, AppError> {
    if pid < 2 {
        return Err(AppError::monitor(
            "MONITOR-PROCESS-PROTECTED",
            "禁止向系统关键进程 (PID 0/1) 发送终止信号",
            format!("refused signal to protected pid {pid}"),
            false,
        ));
    }
    let sig = match signal {
        ProcessSignal::Term => "TERM",
        ProcessSignal::Kill => "KILL",
        ProcessSignal::Hup => "HUP",
        ProcessSignal::Int => "INT",
    };
    Ok(format!("kill -s {sig} -- {pid}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_two_poll_delta_calculates_cpu_disk_and_network() {
        let poll1 = "\
sys_os=Linux
sys_kernel=6.8.0-generic
sys_arch=x86_64
sys_host=prod-node-1
platform=linux
sys_distro=Ubuntu 24.04 LTS
sys_ips=10.0.1.25 127.0.0.1
uptime=12345.67
load=0.52 0.44 0.31
memory=8589934592,5368709120
__CPU_STAT__
cpu  1000 0 200 8800 100 0 0 0
cpu0 500 0 100 4400 50 0 0 0
cpu1 500 0 100 4400 50 0 0 0
__DISK_DF__
udev 1000 0 1000 0% /dev
tmpfs 2000 100 1900 5% /run
/dev/sda1 104857600 41943040 62914560 40% /
__DISK_IO__
8 0 sda 100 0 2000 0 50 0 1000 0 0 0 0
8 1 sda1 100 0 2000 0 50 0 1000 0 0 0 0
__NET_DEV__
lo: 5000 10 0 0 0 0 0 0 5000 10 0 0 0 0 0 0
eth0: 100000 100 0 0 0 0 0 0 50000 50 0 0 0 0 0 0
";
        let poll2 = "\
sys_os=Linux
sys_kernel=6.8.0-generic
sys_arch=x86_64
sys_host=prod-node-1
platform=linux
sys_distro=Ubuntu 24.04 LTS
sys_ips=10.0.1.25
uptime=12350.67
load=0.60 0.46 0.32
memory=8589934592,5100000000
__CPU_STAT__
cpu  1300 0 300 9400 100 0 0 0
cpu0 700 0 150 4650 50 0 0 0
cpu1 600 0 150 4750 50 0 0 0
__DISK_DF__
/dev/sda1 104857600 41943040 62914560 40% /
__DISK_IO__
8 0 sda 110 0 2200 0 60 0 1100 0 0 0 0
8 1 sda1 110 0 2200 0 60 0 1100 0 0 0 0
__NET_DEV__
lo: 5500 12 0 0 0 0 0 0 5500 12 0 0 0 0 0 0
eth0: 150000 150 0 0 0 0 0 0 75000 75 0 0 0 0 0 0
";

        let mut state = MetricsSessionState::default();
        let t0 = Instant::now();
        let first = parse_metrics_with_state("s1".to_owned(), poll1, t0, &mut state).unwrap();
        assert_eq!(first.platform, "linux");
        assert_eq!(first.cpu.as_ref().unwrap().sample_mode, "pending");
        assert_eq!(first.disks.len(), 1);
        assert_eq!(first.disks[0].mount_point, "/");
        assert_eq!(
            first.system.as_ref().unwrap().ip_addresses,
            vec!["10.0.1.25"]
        );

        let t1 = t0 + Duration::from_secs(5);
        let second = parse_metrics_with_state("s1".to_owned(), poll2, t1, &mut state).unwrap();
        let cpu = second.cpu.as_ref().unwrap();
        assert_eq!(cpu.sample_mode, "delta");
        // total delta = (1300+300+9400+100)-(1000+200+8800+100) = 1000; idle delta = 600 => 40.0%
        assert!((cpu.total_percent - 40.0).abs() < 0.2);
        assert_eq!(cpu.core_percents.len(), 2);
        assert!((cpu.core_percents[0] - 50.0).abs() < 0.2);
        assert!((cpu.core_percents[1] - 30.0).abs() < 0.2);

        // Disk delta: read 200 sectors * 512 / 5s = 20480 B/s; write 100 sectors * 512 / 5s = 10240 B/s
        let disk_io = second.disk_io.as_ref().unwrap();
        assert!((disk_io.read_bytes_per_sec - 20480.0).abs() < 1.0);
        assert!((disk_io.write_bytes_per_sec - 10240.0).abs() < 1.0);

        // Network delta: rx 50000 / 5s = 10000 B/s; tx 25000 / 5s = 5000 B/s
        assert_eq!(second.networks.len(), 1);
        assert_eq!(second.networks[0].name, "eth0");
        assert!((second.networks[0].rx_bytes_per_sec - 10000.0).abs() < 1.0);
        assert!((second.networks[0].tx_bytes_per_sec - 5000.0).abs() < 1.0);
    }

    #[test]
    fn parses_macos_and_bsd_fallbacks() {
        let mac_output = "\
sys_os=Darwin
sys_kernel=23.5.0
sys_arch=arm64
sys_host=mac-mini
platform=macos
sys_distro=macOS 14.5
sys_cores=8
sys_ips=192.168.1.40
uptime=86400
load=1.20 1.05 0.90
memory=17179869184,6442450944
cpu_usage=14.2% user, 5.8% sys, 80.0% idle
__DISK_DF__
/dev/disk3s1s1 482797652 200000000 282797652 42% /
devfs 200 200 0 100% /dev
__NET_STAT__
Name  Mtu   Network       Address            Ipkts Ierrs     Ibytes    Opkts Oerrs     Obytes  Coll
lo0   16384 <Link#1>                        10000     0    1000000    10000     0    1000000     0
en0   1500  <Link#4>      aa:bb:cc:dd:ee:ff  5000     0   40000000     3000     0   12000000     0
";
        let mut state = MetricsSessionState::default();
        let snap =
            parse_metrics_with_state("s-mac".to_owned(), mac_output, Instant::now(), &mut state)
                .unwrap();
        assert_eq!(snap.platform, "macos");
        assert_eq!(snap.cpu.as_ref().unwrap().sample_mode, "snapshot");
        assert!((snap.cpu.as_ref().unwrap().total_percent - 20.0).abs() < 0.2);
        assert_eq!(snap.disks.len(), 1);
        assert_eq!(snap.networks.len(), 1);
        assert_eq!(snap.networks[0].name, "en0");

        let bsd_output = "\
sys_os=FreeBSD
sys_kernel=14.1-RELEASE
sys_arch=amd64
sys_host=bsd-box
platform=FreeBSD
sys_cores=4
uptime=3600
load=0.10 0.15 0.20
memory=4294967296,2147483648
__DISK_DF__
/dev/ada0p2 20971520 5242880 15728640 25% /
";
        let mut bsd_state = MetricsSessionState::default();
        let bsd_snap = parse_metrics_with_state(
            "s-bsd".to_owned(),
            bsd_output,
            Instant::now(),
            &mut bsd_state,
        )
        .unwrap();
        assert_eq!(bsd_snap.platform, "freebsd");
        assert_eq!(bsd_snap.disks.len(), 1);
    }

    #[test]
    fn unsupported_output_returns_monitor_unsupported() {
        let mut state = MetricsSessionState::default();
        let err = parse_metrics_with_state(
            "s1".to_owned(),
            "sys_os=Plan9\n",
            Instant::now(),
            &mut state,
        )
        .unwrap_err();
        assert_eq!(err.code, "MONITOR-UNSUPPORTED");
    }

    #[test]
    fn process_parsing_and_protected_pid_checks() {
        let ps_output = "\
  101     1 root      0.5  1.2  12288 Ss   sshd            sshd: /usr/sbin/sshd -D
  202   101 deploy   42.8  6.4 131072 R    node            node server.js --port 3000
  303     1 postgres 12.0 10.1 262144 S    postgres        postgres -D /var/lib/postgresql
";
        let list = parse_process_list("s1".to_owned(), ps_output, 2);
        assert_eq!(list.total_count, 3);
        assert_eq!(list.processes.len(), 2);
        assert_eq!(list.processes[0].pid, 202);
        assert_eq!(list.processes[1].pid, 303);

        assert_eq!(
            build_signal_command(0, ProcessSignal::Term)
                .unwrap_err()
                .code,
            "MONITOR-PROCESS-PROTECTED"
        );
        assert_eq!(
            build_signal_command(1, ProcessSignal::Kill)
                .unwrap_err()
                .code,
            "MONITOR-PROCESS-PROTECTED"
        );
        assert_eq!(
            build_signal_command(202, ProcessSignal::Term).unwrap(),
            "kill -s TERM -- 202"
        );
    }
}
