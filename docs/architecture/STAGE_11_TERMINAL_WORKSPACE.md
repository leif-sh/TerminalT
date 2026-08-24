# 阶段 11 架构：终端工作区

## 所有权边界

- `WorkspaceSnapshot` 只负责可恢复入口：标签、窗格树、连接配置 ID、标题覆盖、比例和重连策略。
- `WorkspaceRuntime.sessionsByPane` 只存在于前端内存，将窗格 ID 映射到运行期 Session ID；不会序列化。
- Rust `WorkspaceStore` 负责 schema 校验、防抖后的原子写入和损坏文件诊断备份。
- `SessionRegistry` 继续独占 SSH session、PTY、SFTP 与关闭流程；每个窗格挂载独立 xterm 实例。

## 恢复与降级

应用先加载并渲染安全占位，再由用户触发连接。快速连接不会产生 `RestorableSessionRef`。已保存连接删除后，原窗格保留并显示 `WORKSPACE-CONNECTION-MISSING` 修复入口。schema 无效时，后端把原文件备份为 `workspace.invalid-<timestamp>.json`，返回空布局和 `WORKSPACE-SCHEMA-INVALID` 警告，不阻止启动。

工作区文件禁止包含密码、验证码、私钥口令、临时代理秘密、终端缓冲、选择内容、输入或远端 PID。正常恢复不会自动执行输入，也不声称恢复远端进程。

## 自动重连边界

自动重连默认关闭，仅适用于已保存连接。SSH 运行期发出稳定的终止分类：

| 原因码 | 可自动重连 | 说明 |
| --- | --- | --- |
| `NETWORK-DISCONNECTED` | 是 | 连接意外丢失 |
| `NETWORK-WRITE-FAILED` | 是 | 网络写入失败 |
| `REMOTE-CLOSED` | 是 | 服务器意外关闭会话 |
| `USER-CLOSED` | 否 | 用户主动关闭 |
| `REMOTE-SHELL-EXITED` / `REMOTE-SHELL-EOF` | 否 | Shell 正常结束 |
| `TERMINAL-OUTPUT-FAILED` | 否 | 本地输出交付失败 |

前端采用有界指数退避并显示倒计时；达到上限返回 `RECONNECT-LIMIT-REACHED`。后端自动重连前重新检查主机密钥，只接受 `Trusted`，未知或变化均返回 `RECONNECT-NOT-ALLOWED`。keyboard-interactive（含跳板）不会自动运行，临时秘密缺失时也不会绕过认证重新询问规则。

## 资源约束

每个标签最多 10 个窗格，比例限制为 20%～80%。xterm 输出按实例过滤 Session ID；每个可见窗格独立使用 100 ms 节流的 `ResizeObserver`，拖动不会共享终端或 PTY 尺寸。
