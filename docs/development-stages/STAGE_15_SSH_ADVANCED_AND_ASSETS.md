# 阶段 15 开发文档：SSH 进阶协议与连接资产升级

## 阶段目标

在阶段 14（本地 ConPTY 与多后端会话抽象）与阶段 0～13 能力基础上，完善 SSH 高级协议特性与大规模连接资产管理能力，覆盖运维常用的 Agent 转发、登录后初始化、非 UTF-8 字符编码、图形化密钥生成与公钥部署、`~/.ssh/config` 显式导入、嵌套树形分组、标签/收藏、共享凭据模板与批量操作。

## 主要功能范围

### 1. SSH 高级协议扩展

- **SSH Agent 转发（`-A`）**：按连接配置 `forwardAgent`（默认关闭）；仅在显式启用且当前会话处于活动状态时，于 `VerifiedHandler::server_channel_open_agent_forward` 将远端 `auth-agent@openssh.com` 请求桥接至本机 Windows OpenSSH Agent 命名管道（`\\.\pipe\openssh-ssh-agent`）或 Unix `SSH_AUTH_SOCK`；并发转发通道上限 16，连接关闭或取消时由 `AgentForwardState::shutdown` 立即断开，表单内置高风险提示横幅。
- **启动命令、终端类型与环境变量传递**：
  - `startupCommand`：在交互 Shell 通道就绪并完成环境与 PTY 请求后按单行命令自动写入初始流；
  - `termType`：可按连接覆盖终端 `$TERM` 类型（默认 `xterm-256color`，空白及非法字符受校验拦截）；
  - `sendEnv`：通过 SSH `env` 渠道请求向远端发送显式声明的键值变量。
- **流式多编码解码与编码**：支持 `utf-8`（默认）、`gbk` 与 `gb18030`，通过 `encoding_rs` 状态化 `TerminalCodec` 分别在服务端字节流输出与客户端输入之间执行增量转码，避免跨缓冲边界的多字节汉字乱码。
- **密钥生成与纯 SFTP 公钥部署**：
  - `ssh_keys.rs`：支持本机生成 `ed25519`、`rsa2048`、`rsa4096` 密钥对（可选加密口令），原子写保护已有文件不被误覆盖；
  - `deploy_public_key_sftp`：复用到期可控的 SFTP 通道原子创建 `~/.ssh`（权限 `0700`）与 `~/.ssh/authorized_keys`（权限 `0600`），规范化公钥比对并自动跳过重复公钥，不通过远端 Shell 字符串拼接注入文件。
- **压缩与兼容算法策略**：支持按连接启用 SSH zlib 压缩（`compression`）与切换 `algorithmPolicy`（`strict` 默认强密码套件 / `compatible` 传统兼容性回退模式，并附带显式降级安全提示）。

### 2. 连接资产模型升级（Schema v3 → v4）

- **自动备份迁移**：`assets.json` 读取 v0～v3 快照时先保留同目录 `.v{version}.bak.json` 备份，再自动升级到 `schemaVersion: 4`；遇到高于当前客户端的未来 schema 版本直接拒绝写入，保护高版本数据完整。
- **多级树形分组与拖拽整理**：`ConnectionGroup` 支持 `parentGroupId`、环路检测（`GROUP-CYCLE`）、最大层级深度 8；删除父分组时将子分组提升到被删分组的父级并把直属连接移回默认分组；侧边栏支持折叠展开、新建子分组以及直接拖拽连接行切换所属分组。
- **标签、收藏与批量操作**：支持多标签检索、星标收藏与分组内收藏优先排序；提供多选模式支持一键批量连接（复用已信任指纹并把需交互认证或首次指纹核对的连接无缝切入引导弹窗）、批量移动分组与批量删除。
- **共享凭据模板（`IdentityProfile`）**：凭据模板将敏感口令或私钥口令安全存入 Windows 凭据库（`TerminalT/identity/...`），连接配置仅记录 `identityId` 外键并在发起连接时动态解析；若模板仍被现有连接引用则禁止删除；JSON 导入导出剥离所有敏感内容与凭据指针。
- **显式 `~/.ssh/config` 导入器**：独立预览模态框支持解析并展开 `Host` / `HostName` / `User` / `Port` / `IdentityFile` / `ProxyJump` / `ForwardAgent` / `LocalForward` / `RemoteForward` / `DynamicForward` / `Compression` / `ConnectTimeout` / `SetEnv` / `RemoteCommand`（含通配符规则继承），对 `ForwardAgent` 与非回环监听隧道弹出显式风险确认项，支持按跳过、覆盖或自动重命名解决别名冲突。

## 退出条件

- `npm run lint`、`npm test`、`npm run build`、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`、`npm run release:version`、`npm run release:audit` 与 `git diff --check` 全部通过。
