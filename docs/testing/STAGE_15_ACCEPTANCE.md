# 阶段 15 验收记录

## 自动化覆盖

- **SSH 协议扩展与 Agent 转发**（`src-tauri/src/ssh_client.rs`）：
  - 基于本地 `russh` Mock Loopback SSH Server 完成实网回路与单元验证，包括：`AgentForwardState` 默认禁止、`forward_agent` 启用后回环 Agent 双向转发及断连立即注销清理、单会话转发通道限额控制、GBK/GB18030 分块流式编解码往返、自定义 `termType` 与 `sendEnv` 传递、`startupCommand` 自动执行、纯 SFTP 原子创建 `.ssh`（`0700`）与 `authorized_keys`（`0600`）并拦截重复公钥，以及 `Strict` 与 `Compatible` 算法策略和压缩开关验证。
- **非对称密钥生成与格式核验**（`src-tauri/src/ssh_keys.rs`）：
  - 验证 `Ed25519`、`Rsa2048`、`Rsa4096` 生成（含加密保护与防误覆写校验）以及 OpenSSH 公钥格式校验与指纹提取，确保任何路径与返回值不泄漏私钥或保护口令原文。
- **资产 Schema v4 迁移、树形分组与共享凭据**（`src-tauri/src/assets.rs`、`src/domain/connection/types.test.ts`）：
  - 验证 v3 资产自动生成 `.bak.json` 并迁移至 v4、高版本只读拒绝保护、嵌套树形分组环路与超深校验、删除父分组自动重挂子分组、收藏状态与批量移动/批量删除，以及共享 `IdentityProfile` 解析（`#[ignore]` Windows 凭据库真实写入专项测试及内存/临时目录存储测试）与模板删除保护。
- **`~/.ssh/config` 解析与安全导入**（`src-tauri/src/ssh_config_import.rs`）：
  - 验证通配规则继承、多跳 `ProxyJump`、端口转发（`-L`/`-R`/`-D`）识别、显式高危配置门控（`ForwardAgent`、非回环监听隧道）未确认阻断与三种冲突策略（跳过/覆盖/重命名）预览提交。
- **多后端注册表隔离与前端领域验证**（`src-tauri/src/session.rs`、`src/domain/connection/types.test.ts`、`src/lib/ipc.test.ts`）：
  - 验证对本地 ConPTY 会话调用公钥部署返回 `LOCAL-PTY-UNSUPPORTED`；验证前端树形选项扁平化、共享模板引用免填散落认证表单验证、标签检索与重连草稿字段完整性。

## 本地 CI 与安全检查

- 同步递增应用版本至 `0.1.0-22` 并通过 `npm run release:version`；
- 完整通过 `npm run release:test`（`oxlint`、`vitest`、`tsc -b && vite build`、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`）；
- 通过 `npm run release:audit` 安全扫描与 `git diff --check`，确认无私钥/秘密泄漏或格式异常。
