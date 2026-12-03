# 阶段 17 验收记录

## 自动化覆盖

- **全维度服务器监控与进程管理**（`src-tauri/src/metrics.rs`、`src-tauri/src/ssh_client.rs`）：
  - 单元测试验证 Linux 两轮增量差值采样（总 CPU / 逐核 CPU%、整盘读写速率、网卡 Rx/Tx 吞吐、伪文件系统过滤与主机信息）、macOS 降级探测、FreeBSD 降级探测与 `MONITOR-UNSUPPORTED` 边界；
  - 单元测试验证远端进程列表解析、按 CPU/内存排序及受保护 PID（0/1）返回 `MONITOR-PROCESS-PROTECTED`；
  - 本地 `russh` 回环 SSH 集成测试验证通过独立 `exec` 通道执行两轮指标采集、进程列表获取与 `SIGTERM` 信号下发。
- **物理隔离的会话日志、`.cast` 录制与回滚缓冲导出**（`src-tauri/src/session_log.rs`）：
  - 验证路径指向应用数据目录或诊断日志目录时立即拒绝并返回 `SESSION-LOG-ISOLATION-VIOLATION`；
  - 验证纯文本输出日志（ANSI 序列剥离）与 asciinema v2（`.cast`）输出/Resize 录制、有界刷盘停止及 `read_cast_recording` 往返解析；
  - 验证畸形 `.cast` 版本与负时间戳拒绝（`SESSION-LOG-CAST-INVALID`）、回滚缓冲导出与有界关闭清理（`stop_all_bounded`）。
- **并发批量 `exec` 与快速命令资产升级**（`src-tauri/src/ssh_client.rs`、`src-tauri/src/quick_commands.rs`）：
  - 20 路并发 `russh` 回环会话同时执行 `execute_remote_command`，验证退出码 0 与非零退出码独立统计且无输出混淆；
  - 验证 `QuickCommandStore` Schema v1 → v2 无损加载迁移、分组及作用域校验、JSON 导出导入合并往返、高版本拒绝以及秘密参数持久化默认值拦截。
- **前端高亮规则、`.cast` 播放时间轴、工作区广播与设置**（`src/domain/terminal/highlights.test.ts`、`src/features/terminal/castPlayer.test.ts`、`src/features/workspace/WorkspaceView.test.ts`、`src/domain/operations/types.test.ts`、`src/domain/terminal/settings.test.ts`）：
  - 验证 6 位 `#RRGGBB` 颜色规范化、正则表达式非法语法拦截、零宽匹配防死循环、`asciinema` 时间轴空闲压缩与 Seek 定位、分屏同步广播切换标签/断线自动退出不变量、快速命令按主机/分组过滤与监控格式化助手。

## 本地 CI 与安全检查

- 同步递增应用版本至 `0.1.0-24` 并通过 `npm run release:version`；
- 完整通过 `npm run release:test`（`oxlint`、`vitest`、`tsc -b && vite build`、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`）；
- 通过 `npm run release:audit` 安全扫描与 `git diff --check`，确认无硬编码凭据、无路径/命令注入风险及无格式异常。
