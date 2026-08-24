# 阶段 10 架构：安全更新链路

## 信任边界

TerminalT 只从 `https://github.com/leif-sh/TerminalT/releases/latest/download/latest.json` 检查稳定更新。清单中的包 URL 还必须使用 HTTPS、主机为 `github.com`，且路径位于项目自己的 Release 命名空间。前端不能传入端点、公钥、代理、请求头或安装参数。

发布公钥在受控发布构建时通过 `TAURI_UPDATER_PUBLIC_KEY` 注入应用；签名私钥只允许来自 GitHub Actions protected secret 或离线签名环境。仓库、普通构建缓存、日志和 provenance 均不得包含私钥。

## 状态与职责

- React 只负责 `idle/checking/available/downloading/ready/installing/failed` 展示和用户确认。
- Rust `UpdateStore` 是候选版本、取消标记和已验证包的单一所有者。
- Tauri updater 先执行 minisign 签名验证；TerminalT 随后独立计算 SHA-256，并与清单值比较。
- 只有签名与 SHA-256 都通过后，包才进入 `ready`；失败包只存在于当前进程内存并立即丢弃。
- 不允许降级、同版本安装、非 `MAJOR.MINOR.PATCH-N` 版本或低于 `minimumDirectVersion` 的直接升级。

## 威胁模型

| 威胁 | 防护 |
| --- | --- |
| 清单或包被篡改 | TLS、固定源、minisign、公钥固定、独立 SHA-256 |
| 包 URL 注入 | Rust 重新校验协议、主机和项目 Release 路径 |
| 降级或重复安装 | 数值版本比较；不开放 `allowDowngrades` |
| 私钥泄露 | 私钥不入仓；发布脚本缺少 secret 时立即失败 |
| 安装中断破坏当前版本 | 包在安装目录外验证；安装交接前不覆盖可执行文件 |
| 活动任务丢失 | 界面明确提示；Rust 统一有界关闭后才交给安装器 |
| 数据迁移损坏设置 | schema 1 先备份为 `settings.json.v1.bak`，再原子写入 schema 2 |
| URL 令牌进入日志 | 不接受前端 header/自定义 URL；诊断只记状态、错误码、耗时和 stable 通道 |

## 取消、恢复与轮换

官方签名验证下载接口不提供流式中止句柄。用户取消后立即设置取消标记；底层已发出的受限请求可能完成，但结果必定被丢弃且不能安装。任何失败都不持久化“安装成功”，下次启动以真实应用版本为准。

常规密钥轮换必须先用旧私钥发布一个同时信任新公钥的桥接版本。若旧私钥已不可用，只能发布新的完整安装包并明确要求人工覆盖安装。
