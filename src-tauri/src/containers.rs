use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use tauri::AppHandle;
use tokio::time;

use crate::{
    error::AppError,
    local_pty::{self, LocalSpawnConfig},
    models::{
        ContainerDiscoveryResult, ContainerRuntimeKind, ContainerTarget, LocalShellKind,
        SessionState, StartContainerSessionRequest,
    },
};

const MAX_DISCOVERED_TARGETS: usize = 100;
const PROBE_TIMEOUT: Duration = Duration::from_secs(4);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn validate_container_identifier(value: &str, field: &str) -> Result<String, AppError> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > 128
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || !trimmed.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b':' | b'-' | b'/')
        })
    {
        return Err(AppError::container(
            "CONTAINER-INVALID-TARGET",
            format!("容器参数 {field} 格式无效或包含不安全字符"),
            format!("invalid container identifier for {field}"),
            false,
        ));
    }
    Ok(trimmed.to_owned())
}

pub fn validate_container_shell(shell: &str) -> Result<String, AppError> {
    let trimmed = shell.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > 128
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || !trimmed
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-'))
    {
        return Err(AppError::container(
            "CONTAINER-INVALID-TARGET",
            "容器 Shell 路径无效或包含不安全字符",
            "invalid container shell command",
            false,
        ));
    }
    Ok(trimmed.to_owned())
}

pub fn parse_docker_ps_output(stdout: &str) -> Vec<ContainerTarget> {
    let mut targets = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(4, '\t');
        let id = parts.next().unwrap_or_default().trim();
        let name = parts.next().unwrap_or_default().trim();
        let image = parts.next().unwrap_or_default().trim();
        let status = parts.next().unwrap_or_default().trim();
        if validate_container_identifier(id, "id").is_err() {
            continue;
        }
        let display_name = if name.is_empty() { id } else { name };
        targets.push(ContainerTarget {
            id: id.to_owned(),
            runtime: ContainerRuntimeKind::Docker,
            name: display_name.chars().take(64).collect(),
            subtitle: if image.is_empty() {
                id.to_owned()
            } else {
                format!("{image} · {id}")
            },
            status: status.chars().take(64).collect(),
            namespace: None,
            pod_name: None,
            container_name: None,
        });
        if targets.len() >= MAX_DISCOVERED_TARGETS {
            break;
        }
    }
    targets
}

pub fn parse_kubectl_pods_output(stdout: &str) -> Vec<ContainerTarget> {
    let mut targets = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(4, '\t');
        let namespace = parts.next().unwrap_or_default().trim();
        let pod_name = parts.next().unwrap_or_default().trim();
        let containers_csv = parts.next().unwrap_or_default().trim();
        let phase = parts.next().unwrap_or_default().trim();
        if validate_container_identifier(namespace, "namespace").is_err()
            || validate_container_identifier(pod_name, "podName").is_err()
        {
            continue;
        }
        let containers: Vec<&str> = containers_csv
            .split(',')
            .map(str::trim)
            .filter(|name| {
                !name.is_empty() && validate_container_identifier(name, "container").is_ok()
            })
            .collect();
        if containers.is_empty() {
            targets.push(ContainerTarget {
                id: format!("{namespace}/{pod_name}"),
                runtime: ContainerRuntimeKind::Kubernetes,
                name: pod_name.chars().take(64).collect(),
                subtitle: format!("ns/{namespace}"),
                status: phase.chars().take(64).collect(),
                namespace: Some(namespace.to_owned()),
                pod_name: Some(pod_name.to_owned()),
                container_name: None,
            });
        } else {
            for container in containers {
                targets.push(ContainerTarget {
                    id: format!("{namespace}/{pod_name}/{container}"),
                    runtime: ContainerRuntimeKind::Kubernetes,
                    name: format!("{pod_name} ({container})")
                        .chars()
                        .take(64)
                        .collect(),
                    subtitle: format!("ns/{namespace}"),
                    status: phase.chars().take(64).collect(),
                    namespace: Some(namespace.to_owned()),
                    pod_name: Some(pod_name.to_owned()),
                    container_name: Some(container.to_owned()),
                });
                if targets.len() >= MAX_DISCOVERED_TARGETS {
                    break;
                }
            }
        }
        if targets.len() >= MAX_DISCOVERED_TARGETS {
            break;
        }
    }
    targets
}

pub fn build_container_spawn_config(
    request: &StartContainerSessionRequest,
    executable: PathBuf,
) -> Result<LocalSpawnConfig, AppError> {
    if request.columns == 0 || request.rows == 0 || request.columns > 1000 || request.rows > 1000 {
        return Err(AppError::container(
            "CONTAINER-INVALID-TARGET",
            "终端尺寸必须在 1～1000 之间",
            "invalid container terminal dimensions",
            false,
        ));
    }
    let shell = validate_container_shell(&request.shell)?;
    let (args, default_title) = match request.runtime {
        ContainerRuntimeKind::Docker => {
            let target_id = validate_container_identifier(&request.target_id, "targetId")?;
            (
                vec![
                    "exec".to_owned(),
                    "-it".to_owned(),
                    target_id.clone(),
                    shell,
                ],
                format!("docker: {target_id}"),
            )
        }
        ContainerRuntimeKind::Kubernetes => {
            let namespace = validate_container_identifier(
                request.namespace.as_deref().unwrap_or("default"),
                "namespace",
            )?;
            let pod_name = validate_container_identifier(
                request
                    .pod_name
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or(&request.target_id),
                "podName",
            )?;
            let mut args = vec![
                "exec".to_owned(),
                "-it".to_owned(),
                "-n".to_owned(),
                namespace.clone(),
                pod_name.clone(),
            ];
            let title = if let Some(container) = request
                .container_name
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
            {
                let valid_container = validate_container_identifier(container, "containerName")?;
                args.push("-c".to_owned());
                args.push(valid_container.clone());
                format!("k8s: {namespace}/{pod_name}/{valid_container}")
            } else {
                format!("k8s: {namespace}/{pod_name}")
            };
            args.push("--".to_owned());
            args.push(shell);
            (args, title)
        }
    };

    let title = request
        .title
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| v.chars().take(64).collect::<String>())
        .unwrap_or(default_title);

    Ok(LocalSpawnConfig {
        title,
        profile_id: None,
        shell_kind: LocalShellKind::Custom,
        executable,
        args,
        working_directory: None,
        env: Vec::new(),
        columns: request.columns,
        rows: request.rows,
    })
}

pub async fn detect_container_targets() -> ContainerDiscoveryResult {
    let (docker_res, k8s_res) = tokio::join!(probe_docker(), probe_kubectl());
    let mut targets = Vec::new();
    let (docker_available, docker_error) = match docker_res {
        Ok(items) => {
            targets.extend(items);
            (true, None)
        }
        Err(err) => (false, Some(err)),
    };
    let (kubernetes_available, kubernetes_error) = match k8s_res {
        Ok(items) => {
            let remaining = MAX_DISCOVERED_TARGETS.saturating_sub(targets.len());
            targets.extend(items.into_iter().take(remaining));
            (true, None)
        }
        Err(err) => (false, Some(err)),
    };
    ContainerDiscoveryResult {
        docker_available,
        docker_error,
        kubernetes_available,
        kubernetes_error,
        targets,
    }
}

pub async fn start_container_session(
    app: AppHandle,
    request: StartContainerSessionRequest,
) -> Result<SessionState, AppError> {
    let cli_name = match request.runtime {
        ContainerRuntimeKind::Docker => "docker",
        ContainerRuntimeKind::Kubernetes => "kubectl",
    };
    let executable = find_cli_in_path(cli_name).ok_or_else(|| {
        AppError::container(
            "CONTAINER-CLI-UNAVAILABLE",
            format!("未在本机 PATH 中找到 {cli_name} 命令"),
            format!("{cli_name} executable not found in PATH"),
            false,
        )
    })?;
    let config = build_container_spawn_config(&request, executable)?;
    local_pty::spawn_local_pty_session(app, config, None).await
}

async fn probe_docker() -> Result<Vec<ContainerTarget>, String> {
    let Some(exe) = find_cli_in_path("docker") else {
        return Err("未检测到 docker CLI".to_owned());
    };
    let stdout = run_probe_command(
        &exe,
        &[
            "ps",
            "--format",
            "{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.Status}}",
        ],
    )
    .await?;
    Ok(parse_docker_ps_output(&stdout))
}

async fn probe_kubectl() -> Result<Vec<ContainerTarget>, String> {
    let Some(exe) = find_cli_in_path("kubectl") else {
        return Err("未检测到 kubectl CLI".to_owned());
    };
    let stdout = run_probe_command(
        &exe,
        &[
            "get",
            "pods",
            "-A",
            "--field-selector=status.phase=Running",
            "-o",
            "jsonpath={range .items[*]}{.metadata.namespace}{\"\\t\"}{.metadata.name}{\"\\t\"}{range .spec.containers[*]}{.name}{\",\"}{end}{\"\\t\"}{.status.phase}{\"\\n\"}{end}",
        ],
    )
    .await?;
    Ok(parse_kubectl_pods_output(&stdout))
}

async fn run_probe_command(exe: &Path, args: &[&str]) -> Result<String, String> {
    let exe_owned = exe.to_path_buf();
    let args_owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let output = time::timeout(
        PROBE_TIMEOUT,
        tokio::task::spawn_blocking(move || {
            let mut cmd = Command::new(&exe_owned);
            cmd.args(&args_owned);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            cmd.output()
        }),
    )
    .await
    .map_err(|_| "探测容器运行状态超时".to_owned())?
    .map_err(|err| format!("容器探测任务异常终止：{err}"))?
    .map_err(|err| format!("无法执行容器探测命令：{err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let first_line = stderr.lines().next().unwrap_or("命令返回非零退出码").trim();
        return Err(first_line.chars().take(160).collect());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn find_cli_in_path(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    let candidates: Vec<String> = if cfg!(windows) {
        vec![
            format!("{name}.exe"),
            format!("{name}.cmd"),
            name.to_owned(),
        ]
    } else {
        vec![name.to_owned()]
    };
    for dir in env::split_paths(&path_var) {
        for candidate in &candidates {
            let full = dir.join(candidate);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::models::{ContainerRuntimeKind, StartContainerSessionRequest};

    use super::{
        build_container_spawn_config, parse_docker_ps_output, parse_kubectl_pods_output,
        validate_container_identifier, validate_container_shell,
    };

    #[test]
    fn parses_docker_and_kubernetes_outputs() {
        let docker = parse_docker_ps_output(
            "a1b2c3d4e5f6\tweb-api\tnginx:1.27\tUp 2 hours\n;bad-id\tbad\timg\tUp\n",
        );
        assert_eq!(docker.len(), 1);
        assert_eq!(docker[0].id, "a1b2c3d4e5f6");
        assert_eq!(docker[0].name, "web-api");
        assert_eq!(docker[0].runtime, ContainerRuntimeKind::Docker);

        let k8s = parse_kubectl_pods_output("prod\tapi-789\tapp,sidecar,\tRunning\n");
        assert_eq!(k8s.len(), 2);
        assert_eq!(k8s[0].namespace.as_deref(), Some("prod"));
        assert_eq!(k8s[0].pod_name.as_deref(), Some("api-789"));
        assert_eq!(k8s[0].container_name.as_deref(), Some("app"));
        assert_eq!(k8s[1].container_name.as_deref(), Some("sidecar"));
    }

    #[test]
    fn rejects_unsafe_container_arguments_and_builds_safe_argv() {
        assert_eq!(
            validate_container_identifier("--privileged", "targetId")
                .unwrap_err()
                .code,
            "CONTAINER-INVALID-TARGET"
        );
        assert_eq!(
            validate_container_identifier("api;rm -rf /", "targetId")
                .unwrap_err()
                .code,
            "CONTAINER-INVALID-TARGET"
        );
        assert_eq!(
            validate_container_shell("/bin/sh && id").unwrap_err().code,
            "CONTAINER-INVALID-TARGET"
        );

        let docker_cfg = build_container_spawn_config(
            &StartContainerSessionRequest {
                runtime: ContainerRuntimeKind::Docker,
                target_id: "web-api".to_owned(),
                namespace: None,
                pod_name: None,
                container_name: None,
                shell: "/bin/sh".to_owned(),
                title: None,
                columns: 100,
                rows: 30,
            },
            PathBuf::from("docker"),
        )
        .unwrap();
        assert_eq!(docker_cfg.args, vec!["exec", "-it", "web-api", "/bin/sh"]);

        let k8s_cfg = build_container_spawn_config(
            &StartContainerSessionRequest {
                runtime: ContainerRuntimeKind::Kubernetes,
                target_id: "prod/api-789/app".to_owned(),
                namespace: Some("prod".to_owned()),
                pod_name: Some("api-789".to_owned()),
                container_name: Some("app".to_owned()),
                shell: "/bin/bash".to_owned(),
                title: None,
                columns: 100,
                rows: 30,
            },
            PathBuf::from("kubectl"),
        )
        .unwrap();
        assert_eq!(
            k8s_cfg.args,
            vec![
                "exec",
                "-it",
                "-n",
                "prod",
                "api-789",
                "-c",
                "app",
                "--",
                "/bin/bash"
            ]
        );
    }
}
