use std::{
    collections::{HashMap, HashSet},
    fs,
    net::IpAddr,
    path::{Path, PathBuf},
};

use crate::{
    assets::{AssetStore, SshConfigImportProfilePlan, SshConfigImportTunnelPlan},
    error::AppError,
    models::{
        is_valid_env_name, AuthType, CommitSshConfigImportRequest, SendEnvEntry,
        SshConfigImportEntry, SshConfigImportPreview, SshConfigImportResult, SshConfigImportTunnel,
        SshConfigImportWarning, TunnelKind,
    },
};

const MAX_SSH_CONFIG_BYTES: u64 = 2 * 1024 * 1024;

pub fn preview_import(
    store: &AssetStore,
    source_path: Option<&Path>,
) -> Result<SshConfigImportPreview, AppError> {
    let resolved = resolve_config_path(source_path)?;
    let content = read_config_file(&resolved)?;
    let home_dir = user_home_dir();
    let parsed = parse_ssh_config(&content, home_dir.as_deref())?;
    let snapshot = store.snapshot()?;

    let existing_by_name: HashMap<String, (String, String)> = snapshot
        .connections
        .into_iter()
        .map(|connection| {
            (
                connection.name.to_lowercase(),
                (connection.id, connection.name),
            )
        })
        .collect();

    let entries = parsed
        .entries
        .into_iter()
        .map(|mut entry| {
            if let Some((id, name)) = existing_by_name.get(&entry.alias.to_lowercase()) {
                entry.conflicts_with_connection_id = Some(id.clone());
                entry.conflicts_with_name = Some(name.clone());
            }
            entry
        })
        .collect();

    Ok(SshConfigImportPreview {
        source_path: resolved.display().to_string(),
        entries,
        warnings: parsed.warnings,
    })
}

pub fn commit_import(
    store: &AssetStore,
    request: CommitSshConfigImportRequest,
) -> Result<SshConfigImportResult, AppError> {
    if request.selected_aliases.is_empty() {
        return Err(AppError::ssh_config_import(
            "SSH-CONFIG-IMPORT-SYNTAX",
            "请至少选择一个要导入的主机配置",
            "selected_aliases was empty",
            false,
        ));
    }
    let resolved = resolve_config_path(request.source_path.as_deref().map(Path::new))?;
    let content = read_config_file(&resolved)?;
    let home_dir = user_home_dir();
    let parsed = parse_ssh_config(&content, home_dir.as_deref())?;

    let selected_set: HashSet<String> = request
        .selected_aliases
        .iter()
        .map(|alias| alias.trim().to_lowercase())
        .filter(|alias| !alias.is_empty())
        .collect();
    let selected_entries: Vec<SshConfigImportEntry> = parsed
        .entries
        .into_iter()
        .filter(|entry| selected_set.contains(&entry.alias.to_lowercase()))
        .collect();
    if selected_entries.is_empty() {
        return Err(AppError::ssh_config_import(
            "SSH-CONFIG-IMPORT-SYNTAX",
            "未在配置文件中找到所选主机",
            "none of selected_aliases matched parsed entries",
            false,
        ));
    }

    if selected_entries.iter().any(|entry| entry.forward_agent)
        && !request.allow_risky_forward_agent
    {
        return Err(AppError::ssh_config_import(
            "SSH-CONFIG-IMPORT-RISK",
            "所选主机启用了 ForwardAgent (-A)，请先确认安全风险后再导入",
            "forward_agent entry selected without allow_risky_forward_agent",
            false,
        ));
    }
    if selected_entries
        .iter()
        .any(|entry| entry.tunnels.iter().any(|tunnel| tunnel.non_loopback))
        && !request.allow_non_loopback_tunnels
    {
        return Err(AppError::ssh_config_import(
            "SSH-CONFIG-IMPORT-RISK",
            "所选主机包含远程转发或非本机监听隧道，请先确认安全风险后再导入",
            "non-loopback or remote tunnel selected without allow_non_loopback_tunnels",
            false,
        ));
    }

    let plans: Vec<SshConfigImportProfilePlan> = selected_entries
        .iter()
        .map(|entry| SshConfigImportProfilePlan {
            alias: entry.alias.clone(),
            host: entry.host.clone(),
            port: entry.port,
            username: entry.username.clone(),
            auth_type: entry.auth_type,
            private_key_path: entry.private_key_path.clone(),
            jump_host_aliases: entry.jump_host_aliases.clone(),
            forward_agent: entry.forward_agent,
            compression: entry.compression,
            timeout_seconds: entry.timeout_seconds,
            startup_command: entry.startup_command.clone(),
            send_env: entry.send_env.clone(),
            tunnels: entry
                .tunnels
                .iter()
                .map(|tunnel| SshConfigImportTunnelPlan {
                    name: tunnel.name.clone(),
                    kind: tunnel.kind,
                    bind_host: tunnel.bind_host.clone(),
                    bind_port: tunnel.bind_port,
                    target_host: tunnel.target_host.clone(),
                    target_port: tunnel.target_port,
                })
                .collect(),
        })
        .collect();

    let summary =
        store.apply_ssh_config_import(&request.target_group_id, request.conflict_policy, &plans)?;

    let selected_aliases_lower: HashSet<String> = selected_entries
        .iter()
        .map(|entry| entry.alias.to_lowercase())
        .collect();
    let warnings = parsed
        .warnings
        .into_iter()
        .filter(|warning| {
            warning.host_alias.as_ref().map_or(true, |alias| {
                selected_aliases_lower.contains(&alias.to_lowercase())
            })
        })
        .collect();

    Ok(SshConfigImportResult {
        imported_connections: summary.imported_connections,
        overwritten_connections: summary.overwritten_connections,
        skipped_connections: summary.skipped_connections,
        imported_tunnels: summary.imported_tunnels,
        warnings,
    })
}

fn resolve_config_path(source_path: Option<&Path>) -> Result<PathBuf, AppError> {
    if let Some(path) = source_path {
        let raw = path.to_string_lossy();
        if raw.trim().is_empty() || raw.contains('\0') {
            return Err(AppError::ssh_config_import(
                "SSH-CONFIG-IMPORT-NOT-FOUND",
                "SSH 配置文件路径无效",
                "empty or NUL path",
                false,
            ));
        }
        return Ok(path.to_path_buf());
    }
    let home = user_home_dir().ok_or_else(|| {
        AppError::ssh_config_import(
            "SSH-CONFIG-IMPORT-NOT-FOUND",
            "无法确定当前用户主目录",
            "user home directory could not be resolved",
            false,
        )
    })?;
    Ok(home.join(".ssh").join("config"))
}

fn read_config_file(path: &Path) -> Result<String, AppError> {
    let metadata = fs::metadata(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            AppError::ssh_config_import(
                "SSH-CONFIG-IMPORT-NOT-FOUND",
                format!("未找到 SSH 配置文件：{}", path.display()),
                error.to_string(),
                false,
            )
        } else {
            AppError::ssh_config_import(
                "SSH-CONFIG-IMPORT-READ-FAILED",
                "无法读取 SSH 配置文件",
                error.to_string(),
                true,
            )
        }
    })?;
    if !metadata.is_file() {
        return Err(AppError::ssh_config_import(
            "SSH-CONFIG-IMPORT-READ-FAILED",
            "指定的 SSH 配置路径不是文件",
            path.display().to_string(),
            false,
        ));
    }
    if metadata.len() > MAX_SSH_CONFIG_BYTES {
        return Err(AppError::ssh_config_import(
            "SSH-CONFIG-IMPORT-READ-FAILED",
            "SSH 配置文件超过 2 MiB 上限",
            format!("size={}", metadata.len()),
            false,
        ));
    }
    fs::read_to_string(path).map_err(|error| {
        AppError::ssh_config_import(
            "SSH-CONFIG-IMPORT-READ-FAILED",
            "无法以 UTF-8 文本读取 SSH 配置文件",
            error.to_string(),
            false,
        )
    })
}

fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

#[derive(Debug)]
pub(crate) struct ParsedSshConfig {
    pub entries: Vec<SshConfigImportEntry>,
    pub warnings: Vec<SshConfigImportWarning>,
}

#[derive(Clone, Debug)]
struct Directive {
    line: usize,
    key: String,
    value: String,
}

#[derive(Clone, Debug)]
struct HostSection {
    patterns: Vec<String>,
    directives: Vec<Directive>,
}

pub(crate) fn parse_ssh_config(
    content: &str,
    home_dir: Option<&Path>,
) -> Result<ParsedSshConfig, AppError> {
    let mut warnings = Vec::new();
    let mut sections: Vec<HostSection> = vec![HostSection {
        patterns: vec!["*".to_owned()],
        directives: Vec::new(),
    }];
    let mut in_unsupported_match = false;

    for (index, raw_line) in content.lines().enumerate() {
        let line_no = index + 1;
        let stripped = strip_comment(raw_line).trim();
        if stripped.is_empty() {
            continue;
        }
        let Some((keyword, value)) = split_directive(stripped) else {
            warnings.push(SshConfigImportWarning {
                code: "SSH-CONFIG-IMPORT-SYNTAX".to_owned(),
                line: line_no,
                host_alias: None,
                message: format!("第 {line_no} 行缺少参数，已跳过"),
            });
            continue;
        };
        let key_lower = keyword.to_ascii_lowercase();
        if key_lower == "host" {
            in_unsupported_match = false;
            let patterns = split_tokens(&value);
            if patterns.is_empty() {
                warnings.push(SshConfigImportWarning {
                    code: "SSH-CONFIG-IMPORT-SYNTAX".to_owned(),
                    line: line_no,
                    host_alias: None,
                    message: format!("第 {line_no} 行 Host 缺少模式"),
                });
                continue;
            }
            sections.push(HostSection {
                patterns,
                directives: Vec::new(),
            });
            continue;
        }
        if key_lower == "match" {
            in_unsupported_match = true;
            warnings.push(SshConfigImportWarning {
                code: "SSH-CONFIG-IMPORT-SYNTAX".to_owned(),
                line: line_no,
                host_alias: None,
                message: format!("第 {line_no} 行包含 Match 条件块，暂不自动导入其中规则"),
            });
            continue;
        }
        if in_unsupported_match {
            continue;
        }
        if let Some(current) = sections.last_mut() {
            current.directives.push(Directive {
                line: line_no,
                key: key_lower,
                value,
            });
        }
    }

    let mut concrete_aliases = Vec::new();
    let mut seen_aliases = HashSet::new();
    for section in &sections {
        for pattern in &section.patterns {
            if is_concrete_alias(pattern) && seen_aliases.insert(pattern.to_lowercase()) {
                concrete_aliases.push(pattern.clone());
            }
        }
    }

    let fallback_user = default_username();
    let mut entries = Vec::new();

    for alias in concrete_aliases {
        if alias.chars().count() > 64 || alias.contains(['\r', '\n', '\0']) {
            continue;
        }
        let mut hostname: Option<String> = None;
        let mut user: Option<String> = None;
        let mut port: Option<u16> = None;
        let mut identity_file: Option<String> = None;
        let mut proxy_jump: Option<Vec<String>> = None;
        let mut forward_agent: Option<bool> = None;
        let mut compression: Option<bool> = None;
        let mut connect_timeout: Option<u64> = None;
        let mut remote_command: Option<String> = None;
        let mut send_env = Vec::<SendEnvEntry>::new();
        let mut seen_env = HashSet::<String>::new();
        let mut tunnels = Vec::<SshConfigImportTunnel>::new();

        for section in &sections {
            if !matches_host_patterns(&section.patterns, &alias) {
                continue;
            }
            for directive in &section.directives {
                match directive.key.as_str() {
                    "hostname" => {
                        if hostname.is_none() {
                            let val = unquote_token(&directive.value);
                            if !val.is_empty() && !val.contains('%') {
                                hostname = Some(val);
                            } else if val.contains('%') {
                                warnings.push(SshConfigImportWarning {
                                    code: "SSH-CONFIG-IMPORT-SYNTAX".to_owned(),
                                    line: directive.line,
                                    host_alias: Some(alias.clone()),
                                    message: format!(
                                        "第 {} 行 HostName 使用了 OpenSSH 占位符，将回退为别名",
                                        directive.line
                                    ),
                                });
                            }
                        }
                    }
                    "user" => {
                        if user.is_none() {
                            let val = unquote_token(&directive.value);
                            if !val.is_empty() {
                                user = Some(val);
                            }
                        }
                    }
                    "port" => {
                        if port.is_none() {
                            match unquote_token(&directive.value).parse::<u16>() {
                                Ok(parsed) if parsed > 0 => port = Some(parsed),
                                _ => warnings.push(SshConfigImportWarning {
                                    code: "SSH-CONFIG-IMPORT-SYNTAX".to_owned(),
                                    line: directive.line,
                                    host_alias: Some(alias.clone()),
                                    message: format!("第 {} 行 Port 无效，已忽略", directive.line),
                                }),
                            }
                        }
                    }
                    "identityfile" => {
                        if identity_file.is_none() {
                            let expanded = expand_tilde(&unquote_token(&directive.value), home_dir);
                            if !expanded.is_empty() {
                                identity_file = Some(expanded);
                            }
                        }
                    }
                    "proxyjump" => {
                        if proxy_jump.is_none() {
                            let val = unquote_token(&directive.value);
                            if !val.eq_ignore_ascii_case("none") {
                                let jumps: Vec<String> = val
                                    .split(',')
                                    .map(extract_jump_alias)
                                    .filter(|item| !item.is_empty())
                                    .collect();
                                proxy_jump = Some(jumps);
                            } else {
                                proxy_jump = Some(Vec::new());
                            }
                        }
                    }
                    "forwardagent" => {
                        if forward_agent.is_none() {
                            if let Some(flag) = parse_yes_no(&directive.value) {
                                forward_agent = Some(flag);
                                if flag {
                                    warnings.push(SshConfigImportWarning {
                                        code: "SSH-CONFIG-IMPORT-RISK".to_owned(),
                                        line: directive.line,
                                        host_alias: Some(alias.clone()),
                                        message: format!(
                                            "{alias} 启用了 ForwardAgent (-A)，远端主机可借用本地 Agent 签名"
                                        ),
                                    });
                                }
                            }
                        }
                    }
                    "compression" => {
                        if compression.is_none() {
                            compression = parse_yes_no(&directive.value);
                        }
                    }
                    "connecttimeout" => {
                        if connect_timeout.is_none() {
                            if let Ok(seconds) = unquote_token(&directive.value).parse::<u64>() {
                                connect_timeout = Some(seconds.clamp(5, 60));
                            }
                        }
                    }
                    "remotecommand" => {
                        if remote_command.is_none() {
                            let cmd = directive.value.trim();
                            if !cmd.is_empty() && !cmd.eq_ignore_ascii_case("none") {
                                remote_command = Some(cmd.to_owned());
                            }
                        }
                    }
                    "setenv" => {
                        for token in split_tokens(&directive.value) {
                            if let Some((name, val)) = token.split_once('=') {
                                let trimmed_name = name.trim();
                                if is_valid_env_name(trimmed_name)
                                    && seen_env.insert(trimmed_name.to_owned())
                                    && send_env.len() < 32
                                    && !val.contains(['\r', '\n', '\0'])
                                {
                                    send_env.push(SendEnvEntry {
                                        name: trimmed_name.to_owned(),
                                        value: val.to_owned(),
                                    });
                                }
                            }
                        }
                    }
                    "localforward" => {
                        if let Some(tunnel) =
                            parse_port_forward(&alias, TunnelKind::Local, &directive.value)
                        {
                            if tunnel.non_loopback {
                                warnings.push(SshConfigImportWarning {
                                    code: "SSH-CONFIG-IMPORT-RISK".to_owned(),
                                    line: directive.line,
                                    host_alias: Some(alias.clone()),
                                    message: format!(
                                        "{alias} 的 LocalForward 监听在非本机地址 {}:{}",
                                        tunnel.bind_host, tunnel.bind_port
                                    ),
                                });
                            }
                            tunnels.push(tunnel);
                        } else {
                            warnings.push(SshConfigImportWarning {
                                code: "SSH-CONFIG-IMPORT-SYNTAX".to_owned(),
                                line: directive.line,
                                host_alias: Some(alias.clone()),
                                message: format!(
                                    "第 {} 行 LocalForward 格式无法解析",
                                    directive.line
                                ),
                            });
                        }
                    }
                    "remoteforward" => {
                        if let Some(tunnel) =
                            parse_port_forward(&alias, TunnelKind::Remote, &directive.value)
                        {
                            warnings.push(SshConfigImportWarning {
                                code: "SSH-CONFIG-IMPORT-RISK".to_owned(),
                                line: directive.line,
                                host_alias: Some(alias.clone()),
                                message: format!(
                                    "{alias} 包含 RemoteForward (-R) 远端监听端口 {}",
                                    tunnel.bind_port
                                ),
                            });
                            tunnels.push(tunnel);
                        } else {
                            warnings.push(SshConfigImportWarning {
                                code: "SSH-CONFIG-IMPORT-SYNTAX".to_owned(),
                                line: directive.line,
                                host_alias: Some(alias.clone()),
                                message: format!(
                                    "第 {} 行 RemoteForward 格式无法解析",
                                    directive.line
                                ),
                            });
                        }
                    }
                    "dynamicforward" => {
                        if let Some(tunnel) = parse_dynamic_forward(&alias, &directive.value) {
                            if tunnel.non_loopback {
                                warnings.push(SshConfigImportWarning {
                                    code: "SSH-CONFIG-IMPORT-RISK".to_owned(),
                                    line: directive.line,
                                    host_alias: Some(alias.clone()),
                                    message: format!(
                                        "{alias} 的 DynamicForward 监听在非本机地址 {}:{}",
                                        tunnel.bind_host, tunnel.bind_port
                                    ),
                                });
                            }
                            tunnels.push(tunnel);
                        } else {
                            warnings.push(SshConfigImportWarning {
                                code: "SSH-CONFIG-IMPORT-SYNTAX".to_owned(),
                                line: directive.line,
                                host_alias: Some(alias.clone()),
                                message: format!(
                                    "第 {} 行 DynamicForward 格式无法解析",
                                    directive.line
                                ),
                            });
                        }
                    }
                    _ => {}
                }
            }
        }

        let host = hostname.unwrap_or_else(|| alias.clone());
        if host.is_empty() || host.len() > 255 || host.contains(['\r', '\n', '\0']) {
            continue;
        }
        let identity_file_missing = identity_file
            .as_deref()
            .is_some_and(|path| !Path::new(path).is_file());
        if identity_file_missing {
            if let Some(path) = identity_file.as_deref() {
                warnings.push(SshConfigImportWarning {
                    code: "SSH-CONFIG-IMPORT-SYNTAX".to_owned(),
                    line: 0,
                    host_alias: Some(alias.clone()),
                    message: format!("{alias} 引用的私钥文件不存在：{path}"),
                });
            }
        }
        let auth_type = if identity_file.is_some() {
            AuthType::PrivateKey
        } else {
            AuthType::Agent
        };

        entries.push(SshConfigImportEntry {
            alias,
            host,
            port: port.unwrap_or(22),
            username: user.unwrap_or_else(|| fallback_user.clone()),
            auth_type,
            private_key_path: identity_file,
            identity_file_missing,
            jump_host_aliases: proxy_jump.unwrap_or_default(),
            forward_agent: forward_agent.unwrap_or(false),
            compression: compression.unwrap_or(false),
            timeout_seconds: connect_timeout.unwrap_or(15),
            startup_command: remote_command,
            send_env,
            tunnels,
            conflicts_with_connection_id: None,
            conflicts_with_name: None,
        });
    }

    Ok(ParsedSshConfig { entries, warnings })
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut quote_char = '"';
    for (index, ch) in line.char_indices() {
        if in_quotes {
            if ch == quote_char {
                in_quotes = false;
            }
        } else if ch == '"' || ch == '\'' {
            in_quotes = true;
            quote_char = ch;
        } else if ch == '#' {
            return &line[..index];
        }
    }
    line
}

fn split_directive(line: &str) -> Option<(String, String)> {
    let mut split_idx = None;
    let mut found_sep = false;
    for (index, ch) in line.char_indices() {
        if ch.is_whitespace() || ch == '=' {
            split_idx = Some((index, ch));
            found_sep = true;
            break;
        }
    }
    if !found_sep {
        return None;
    }
    let (index, sep) = split_idx?;
    let key = line[..index].trim();
    let mut rest = line[index + sep.len_utf8()..].trim();
    if sep != '=' {
        if let Some(after_eq) = rest.strip_prefix('=') {
            rest = after_eq.trim();
        }
    }
    if key.is_empty() || rest.is_empty() {
        return None;
    }
    Some((key.to_owned(), rest.to_owned()))
}

fn split_tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut quote_char = '"';

    for ch in input.chars() {
        if in_quotes {
            if ch == quote_char {
                in_quotes = false;
            } else {
                current.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            in_quotes = true;
            quote_char = ch;
        } else if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn unquote_token(value: &str) -> String {
    let tokens = split_tokens(value);
    tokens.into_iter().next().unwrap_or_default()
}

fn is_concrete_alias(pattern: &str) -> bool {
    !pattern.is_empty()
        && !pattern.starts_with('!')
        && !pattern.contains('*')
        && !pattern.contains('?')
}

fn matches_host_patterns(patterns: &[String], alias: &str) -> bool {
    let mut positive = false;
    for pattern in patterns {
        if let Some(negated) = pattern.strip_prefix('!') {
            if wildcard_match(negated, alias) {
                return false;
            }
        } else if wildcard_match(pattern, alias) {
            positive = true;
        }
    }
    positive
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_p, mut star_t) = (None, 0usize);

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_p = Some(pi);
            pi += 1;
            star_t = ti;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn expand_tilde(path: &str, home_dir: Option<&Path>) -> String {
    if let Some(home) = home_dir {
        if path == "~" {
            return home.display().to_string();
        }
        if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
            return home.join(rest).display().to_string();
        }
    }
    path.to_owned()
}

fn extract_jump_alias(raw: &str) -> String {
    let trimmed = raw.trim();
    let after_at = trimmed.rsplit_once('@').map_or(trimmed, |(_, host)| host);
    if after_at.starts_with('[') {
        if let Some(end) = after_at.find(']') {
            return after_at[1..end].to_owned();
        }
    }
    after_at
        .split_once(':')
        .map_or(after_at, |(host, _)| host)
        .trim()
        .to_owned()
}

fn parse_yes_no(value: &str) -> Option<bool> {
    match unquote_token(value).to_ascii_lowercase().as_str() {
        "yes" | "true" | "1" => Some(true),
        "no" | "false" | "0" => Some(false),
        _ => None,
    }
}

fn parse_host_port(spec: &str) -> Option<(Option<String>, u16)> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let (host, port_part) = rest.split_once("]:")?;
        let port = port_part.parse::<u16>().ok()?;
        let normalized_host = if host == "*" { "0.0.0.0" } else { host };
        return (port > 0).then(|| (Some(normalized_host.to_owned()), port));
    }
    if let Some((host, port_part)) = trimmed.rsplit_once(':') {
        let port = port_part.parse::<u16>().ok()?;
        let normalized_host = if host == "*" || host.is_empty() {
            "0.0.0.0"
        } else {
            host
        };
        return (port > 0).then(|| (Some(normalized_host.to_owned()), port));
    }
    let port = trimmed.parse::<u16>().ok()?;
    (port > 0).then_some((None, port))
}

fn parse_port_forward(alias: &str, kind: TunnelKind, value: &str) -> Option<SshConfigImportTunnel> {
    let tokens = split_tokens(value);
    if tokens.len() != 2 {
        return None;
    }
    let (bind_opt, bind_port) = parse_host_port(&tokens[0])?;
    let bind_host = bind_opt.unwrap_or_else(|| "127.0.0.1".to_owned());
    let (target_opt, target_port) = parse_host_port(&tokens[1])?;
    let target_host = target_opt?;
    let non_loopback = kind == TunnelKind::Remote || !is_loopback_host(&bind_host);
    let prefix = if kind == TunnelKind::Local { "L" } else { "R" };
    Some(SshConfigImportTunnel {
        name: format!("{alias} {prefix}:{bind_port}"),
        kind,
        bind_host,
        bind_port,
        target_host: Some(target_host),
        target_port: Some(target_port),
        non_loopback,
    })
}

fn parse_dynamic_forward(alias: &str, value: &str) -> Option<SshConfigImportTunnel> {
    let token = unquote_token(value);
    let (bind_opt, bind_port) = parse_host_port(&token)?;
    let bind_host = bind_opt.unwrap_or_else(|| "127.0.0.1".to_owned());
    let non_loopback = !is_loopback_host(&bind_host);
    Some(SshConfigImportTunnel {
        name: format!("{alias} D:{bind_port}"),
        kind: TunnelKind::Dynamic,
        bind_host,
        bind_port,
        target_host: None,
        target_port: None,
        non_loopback,
    })
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

fn default_username() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .ok()
        .map(|val| val.trim().to_owned())
        .filter(|val| !val.is_empty())
        .unwrap_or_else(|| "root".to_owned())
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, sync::Mutex};

    use zeroize::Zeroizing;

    use super::{commit_import, parse_ssh_config, preview_import};
    use crate::{
        assets::{AssetStore, DEFAULT_GROUP_ID},
        credentials::CredentialVault,
        error::AppError,
        models::{
            AuthType, CommitSshConfigImportRequest, SshConfigImportConflictPolicy, TunnelKind,
        },
    };

    #[derive(Default)]
    struct MemoryVault(Mutex<HashMap<String, String>>);

    impl CredentialVault for MemoryVault {
        fn set(&self, reference: &str, secret: &str) -> Result<(), AppError> {
            self.0
                .lock()
                .unwrap()
                .insert(reference.to_owned(), secret.to_owned());
            Ok(())
        }
        fn get(&self, reference: &str) -> Result<Option<Zeroizing<String>>, AppError> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .get(reference)
                .cloned()
                .map(Zeroizing::new))
        }
        fn delete(&self, reference: &str) -> Result<(), AppError> {
            self.0.lock().unwrap().remove(reference);
            Ok(())
        }
    }

    #[test]
    fn parses_wildcards_comments_proxyjump_forwards_and_first_match_precedence() {
        let dir = tempfile::tempdir().unwrap();
        let key_file = dir.path().join("id_ops");
        std::fs::write(&key_file, "placeholder").unwrap();

        let sample = format!(
            r#"
# Global defaults
Host bastion
  HostName 10.0.0.1
  User jump-admin
  Port 2222
  IdentityFile ~/.ssh/missing_key

Host app-* !app-legacy
  User deploy
  Port 2200
  Compression yes
  ForwardAgent yes

Host app-prod
  HostName 10.0.1.50
  ProxyJump bastion
  IdentityFile {}
  LocalForward 15432 db.internal:5432
  DynamicForward 0.0.0.0:1080
  SetEnv LANG=zh_CN.UTF-8
  RemoteCommand cd /srv/app && exec $SHELL -l

Host *
  User fallback
  Port 22
  ForwardAgent no
"#,
            key_file.display()
        );

        let parsed = parse_ssh_config(&sample, Some(dir.path())).unwrap();
        assert_eq!(parsed.entries.len(), 2);

        let bastion = &parsed.entries[0];
        assert_eq!(bastion.alias, "bastion");
        assert_eq!(bastion.host, "10.0.0.1");
        assert_eq!(bastion.port, 2222);
        assert_eq!(bastion.username, "jump-admin");
        assert!(bastion.identity_file_missing);

        let prod = &parsed.entries[1];
        assert_eq!(prod.alias, "app-prod");
        assert_eq!(prod.host, "10.0.1.50");
        assert_eq!(prod.username, "deploy");
        assert_eq!(prod.port, 2200);
        assert_eq!(prod.auth_type, AuthType::PrivateKey);
        assert!(!prod.identity_file_missing);
        assert!(prod.compression);
        assert!(prod.forward_agent);
        assert_eq!(prod.jump_host_aliases, vec!["bastion"]);
        assert_eq!(prod.tunnels.len(), 2);
        assert_eq!(prod.tunnels[0].kind, TunnelKind::Local);
        assert!(!prod.tunnels[0].non_loopback);
        assert_eq!(prod.tunnels[1].kind, TunnelKind::Dynamic);
        assert!(prod.tunnels[1].non_loopback);
        assert_eq!(prod.send_env[0].name, "LANG");
        assert_eq!(
            prod.startup_command.as_deref(),
            Some("cd /srv/app && exec $SHELL -l")
        );
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.code == "SSH-CONFIG-IMPORT-RISK"));
    }

    #[test]
    fn commit_import_enforces_risk_confirmations_links_jumps_and_handles_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("ssh_config");
        std::fs::write(
            &config_path,
            r#"
Host jump
  HostName 192.168.10.1
  User ops

Host target
  HostName 192.168.10.2
  User ops
  ProxyJump jump
  ForwardAgent yes
  RemoteForward 9000 127.0.0.1:8080
"#,
        )
        .unwrap();

        let store = AssetStore::new(
            dir.path().join("connections.json"),
            std::sync::Arc::new(MemoryVault::default()),
        );
        let preview = preview_import(&store, Some(&config_path)).unwrap();
        assert_eq!(preview.entries.len(), 2);

        let blocked = commit_import(
            &store,
            CommitSshConfigImportRequest {
                source_path: Some(config_path.display().to_string()),
                selected_aliases: vec!["jump".to_owned(), "target".to_owned()],
                target_group_id: DEFAULT_GROUP_ID.to_owned(),
                conflict_policy: SshConfigImportConflictPolicy::Skip,
                allow_risky_forward_agent: false,
                allow_non_loopback_tunnels: false,
            },
        )
        .unwrap_err();
        assert_eq!(blocked.code, "SSH-CONFIG-IMPORT-RISK");

        let applied = commit_import(
            &store,
            CommitSshConfigImportRequest {
                source_path: Some(config_path.display().to_string()),
                selected_aliases: vec!["jump".to_owned(), "target".to_owned()],
                target_group_id: DEFAULT_GROUP_ID.to_owned(),
                conflict_policy: SshConfigImportConflictPolicy::Skip,
                allow_risky_forward_agent: true,
                allow_non_loopback_tunnels: true,
            },
        )
        .unwrap();
        assert_eq!(applied.imported_connections, 2);
        assert_eq!(applied.imported_tunnels, 1);

        let snapshot = store.snapshot().unwrap();
        let jump_conn = snapshot
            .connections
            .iter()
            .find(|c| c.name == "jump")
            .unwrap();
        let target_conn = snapshot
            .connections
            .iter()
            .find(|c| c.name == "target")
            .unwrap();
        assert_eq!(target_conn.jump_host_ids, vec![jump_conn.id.clone()]);
        assert_eq!(snapshot.tunnels.len(), 1);

        // Second import with Skip keeps 2 connections, Rename creates duplicates
        let skipped = commit_import(
            &store,
            CommitSshConfigImportRequest {
                source_path: Some(config_path.display().to_string()),
                selected_aliases: vec!["jump".to_owned()],
                target_group_id: DEFAULT_GROUP_ID.to_owned(),
                conflict_policy: SshConfigImportConflictPolicy::Skip,
                allow_risky_forward_agent: false,
                allow_non_loopback_tunnels: false,
            },
        )
        .unwrap();
        assert_eq!(skipped.skipped_connections, 1);

        let renamed = commit_import(
            &store,
            CommitSshConfigImportRequest {
                source_path: Some(config_path.display().to_string()),
                selected_aliases: vec!["jump".to_owned()],
                target_group_id: DEFAULT_GROUP_ID.to_owned(),
                conflict_policy: SshConfigImportConflictPolicy::Rename,
                allow_risky_forward_agent: false,
                allow_non_loopback_tunnels: false,
            },
        )
        .unwrap();
        assert_eq!(renamed.imported_connections, 1);
        assert_eq!(store.snapshot().unwrap().connections.len(), 3);
    }
}
