# 阶段 15 架构：SSH 进阶协议与连接资产架构（Schema v4）

## SSH 协议层扩展（`ssh_client.rs` / `session.rs` / `connection_pool.rs`）

- **Agent Forwarding 状态与生命周期边界**：
  - `AgentForwardState` 在每次会话启动时创建并随 `PooledConnection` 托管；仅当连接配置显式开启 `forwardAgent` 时，在 `ssh_session.channel_open_session()` 之前请求 `agent_forward(true)`，并在 `VerifiedHandler::server_channel_open_agent_forward` 中校验开关与连接存活态。
  - 每个转发通道由异步流双向拷贝任务桥接（Windows 使用命名管道 `\\.\pipe\openssh-ssh-agent`，Unix 使用 `SSH_AUTH_SOCK`，自动化集成测试支持注入 `LoopbackTcp` 后端）；单个会话活动转发通道数量限制为 `MAX_ACTIVE_AGENT_CHANNELS = 16`。会话关闭或跳板/池化连接拆除时立刻调用 `AgentForwardState::shutdown()` 唤醒通知器并中止转发。
- **流式编码桥接（`TerminalCodec`）**：
  - `TerminalEncoding` 枚举覆盖 `Utf8`、`Gbk` 与 `Gb18030`。在 PTY 数据读写闭环内通过 `encoding_rs::Decoder` / `encoding_rs::Encoder` 进行逐块增量转码，并随输入与回显边界保留不完整多字节状态，保证中文或老旧主机 GB18030 输出流不会因网络分包出现半字乱码。
- **会话启动定制与公钥 SFTP 原子部署**：
  - `run_session` 在 `request_pty`（传入 `term_type`）及 `request_shell` 之间遍历执行合法的 `send_env` 指令，并在远端 Shell Ready 后按行投递可选 `startup_command`。
  - 公钥部署以 `SessionCommand::DeployPublicKey` 挂载在活动 SSH 会话内（若对象为 `LocalPty` 则在 `SessionRegistry` 阶段直接以 `LOCAL-PTY-UNSUPPORTED` 拦截），先用 `ssh_keys::load_and_validate_public_key` 核验 OpenSSH 公钥格式与指纹，随后通过独立 SFTP 子系统原子检测与补齐 `~/.ssh`（`0o700`）及 `~/.ssh/authorized_keys`（`0o600`），消除命令注入风险。

## 连接资产 Schema v4（`assets.rs` / `models.rs`）

- **模型演进与安全迁移**：
  - `ConnectionAssetSnapshot` 将 `SCHEMA_VERSION` 从 `3` 升级至 `4`，新增 `identities: Vec<IdentityProfile>`；`ConnectionGroup` 新增 `parentGroupId?: string`；`ConnectionProfile` 与 `ConnectionRequest` 对齐增加 `identityId`、`tags`、`favorite`、`forwardAgent`、`startupCommand`、`termType`、`sendEnv`、`encoding`、`compression` 与 `algorithmPolicy`。
  - 读取低于 `4` 版本的持久化 JSON 时，先使用原子写入创建 `assets.v{version}.bak.json` 快照备份，再迁移落盘；遇到 `schema_version > SCHEMA_VERSION` 时保持只读并报错拒写。
- **树形拓扑约束与共享凭据解析**：
  - `save_connection_group` 执行父节点存在性验证、自环/环路祖先回溯校验（`GROUP-CYCLE`）与最大深度 8 限高；`delete_connection_group` 在单次事务内重挂载直接子分组到上层父节点并迁移所属连接至默认分组。
  - `IdentityProfile` 与连接一样走 Windows 凭据库存储目标前缀 `TerminalT/identity/{identity_id}/...`；`request_from_profile` 在发起 SSH 建连或主机测试时先解析关联模板的用户名、认证类型、私钥路径/Agent 指纹及凭据库密钥，写入失败时支持凭据回滚，被引用的模板删除前会被依赖检查阻断。

## OpenSSH Config 显式导入（`ssh_config_import.rs`）

- 两阶段显式流水线：
  1. `preview_ssh_config_import`：基于有限状态配置解析器扫描通配规则与具名 `Host` 节（含多别名、引号、注释、默认主机名与通配符叠加继承），检测 `Host *` 下高危 `ForwardAgent` 及非回环绑定端口转发警告，关联现有连接冲突并生成无副作用的 `SshConfigImportPreview`。
  2. `commit_ssh_config_import`：强制校验证实勾选的安全风险确认开关（`allowRiskyForwardAgent` / `allowNonLoopbackTunnels`），按 `skip` / `overwrite` / `rename` 冲突策略构建连接条目与隧道条目，由 `AssetStore::apply_ssh_config_import` 原子落盘并仅在目标连接确实开启持久化修改时落地配置。
