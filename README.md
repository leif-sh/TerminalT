# TerminalT

TerminalT 是一个本地优先的 Windows 桌面 SSH 客户端，基于 Tauri 2、React 19、TypeScript 和 Rust 开发。

当前已完成阶段 0～18。应用支持安全 SSH 连接与本地 ConPTY 终端（PowerShell / CMD / Git Bash / WSL 探测、混排分屏与自定义配置）、串口/COM 控制台（Win32 COM 探测、保存串口配置）、Docker/Kubernetes 容器快捷交互、SSH 进阶协议扩展（OpenSSH 用户证书 `-cert.pub` 与 FIDO2/U2F `sk-*` Agent 认证、Agent 转发、启动命令、`TERM` 与环境变量、GBK/GB18030 编码、密钥生成与 SFTP 公钥部署、算法与压缩策略）、Schema v4 连接资产升级（嵌套树形分组与拖拽移动、标签收藏与批量操作、共享凭据模板与 `~/.ssh/config` 显式导入）、多标签/分屏与桌面级多窗口工作区（Zoom Pane、拖拽互换窗格、标签独立窗口分离/合并、系统托盘、`Ctrl+Alt+T` 全局热键与 Quake 下拉模式、全屏专注模式）、完整中英双语国际化（`zh-CN` / `en-US`）、WebGL/Unicode11 终端、可配置快捷键与全局命令面板（`Ctrl+K`）、SFTP 深度工作流、现代远程编辑器、全维度服务器监控与进程管理、物理隔离的会话日志与 `.cast` 录制回放、分屏实时广播与并行批量 `exec`、代理/多跳/SSH 隧道、快速命令分组、版本化导入导出、脱敏诊断日志及签名自动更新。

## 本地开发

```powershell
npm install
npm run dev
```

启动 Tauri 桌面应用：

```powershell
npm run tauri dev
```

## 验证命令

```powershell
npm run lint
npm test
npm run build
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo test --manifest-path src-tauri/Cargo.toml
npm run release:audit
```

## 目录说明

- `src/components`：通用界面组件和错误边界；
- `src/domain`：前端领域模型；
- `src/features`：会话、终端等功能模块；
- `src/lib`：国际化资源和 Tauri IPC 封装；
- `src-tauri/src`：Rust 命令、错误模型和运行期会话注册表；
- `docs/development-stages`：各阶段详细开发文档；
- `docs/architecture`：已落地的架构决策和接口说明。

## 产品与开发文档

- [总体开发文档](./docs/TERMINALT_OVERALL_DEVELOPMENT_PLAN.md)
- [基础版功能开发文档](./docs/SSH_CLIENT_BASIC_VERSION.md)
- [阶段开发文档总览](./docs/development-stages/README.md)
- [阶段 0 架构说明](./docs/architecture/STAGE_0_FOUNDATION.md)
- [阶段 1 架构说明](./docs/architecture/STAGE_1_SSH_MVP.md)
- [阶段 2 架构说明](./docs/architecture/STAGE_2_CONNECTIONS_AND_CREDENTIALS.md)
- [阶段 3 架构说明](./docs/architecture/STAGE_3_TERMINAL_EXPERIENCE.md)
- [阶段 3 自动化验收记录](./docs/testing/STAGE_3_ACCEPTANCE.md)
- [基础版发布说明](./docs/release/RELEASE_NOTES_1.0.md)
- [阶段 6 发布验收记录](./docs/testing/STAGE_6_RELEASE_ACCEPTANCE.md)
- [控制台工具演进规划（阶段 13～18）](./docs/CONSOLE_TOOL_EVOLUTION_PLAN.md)
- [阶段 13 开发文档](./docs/development-stages/STAGE_13_TERMINAL_EXPERIENCE_AND_SHORTCUTS.md)
- [阶段 13 架构说明](./docs/architecture/STAGE_13_TERMINAL_EXPERIENCE_AND_SHORTCUTS.md)
- [阶段 14 开发文档](./docs/development-stages/STAGE_14_LOCAL_TERMINAL_CONPTY.md)
- [阶段 14 架构说明](./docs/architecture/STAGE_14_LOCAL_TERMINAL_CONPTY.md)
- [阶段 15 开发文档](./docs/development-stages/STAGE_15_SSH_ADVANCED_AND_ASSETS.md)
- [阶段 15 架构说明](./docs/architecture/STAGE_15_SSH_ADVANCED_AND_ASSETS.md)
- [阶段 15 验收记录](./docs/testing/STAGE_15_ACCEPTANCE.md)
- [阶段 16 开发文档](./docs/development-stages/STAGE_16_SFTP_WORKFLOW_AND_EDITOR.md)
- [阶段 16 架构说明](./docs/architecture/STAGE_16_SFTP_WORKFLOW_AND_EDITOR.md)
- [阶段 16 验收记录](./docs/testing/STAGE_16_ACCEPTANCE.md)
- [阶段 17 开发文档](./docs/development-stages/STAGE_17_MONITORING_RECORDING_AND_BATCH_OPS.md)
- [阶段 17 架构说明](./docs/architecture/STAGE_17_MONITORING_RECORDING_AND_BATCH_OPS.md)
- [阶段 17 验收记录](./docs/testing/STAGE_17_ACCEPTANCE.md)
- [阶段 18 开发文档](./docs/development-stages/STAGE_18_DESKTOP_INTEGRATION_I18N_AND_EXTENSIONS.md)
- [阶段 18 架构说明](./docs/architecture/STAGE_18_DESKTOP_INTEGRATION_I18N_AND_EXTENSIONS.md)
- [阶段 18 验收记录](./docs/testing/STAGE_18_ACCEPTANCE.md)
