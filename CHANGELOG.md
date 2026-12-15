# Changelog

本项目的所有重要变更都将记录在此文件中。

发布新版本时，请按 `## [x.y.z] - YYYY-MM-DD` 格式在此文件顶部添加对应版本的更新日志，推送 `vX.Y.Z` Tag 后，GitHub Actions 会自动构建 Windows 与 macOS 安装包并读取对应版本的日志发布 Release。

## [Unreleased]

## [0.1.2] - 2026-12-15

### 修复
- 修复 Windows 端点击「一键更新」后程序静默退出却未拉起安装程序的问题：移除隐藏 PowerShell 中转，改为通过 Win32 `ShellExecuteW` 直接启动 NSIS 安装包并传入 Tauri 原生 `/P /UPDATE /R` 参数（显示简洁自动安装进度条、覆盖升级并自动重启新版）。
- 启动时自动清理上次更新遗留在系统临时目录中的过期安装包文件（`MoMount-Update-*.exe` / `.dmg`）。

## [0.1.1] - 2026-12-15

### 新增
- 正式支持 **macOS（Apple Silicon）**，可与 Windows 局域网双向发现、共享与挂载。
- macOS 采用内置固定版本 `rclone v1.76.1` + 零驱动 `nfsmount` 挂载至本地目录（默认 `~/MoMount/`），支持安全卸载、启动残留清理与「在 Finder 中打开」。
- macOS 适配原生标题栏与红黄绿窗口控制、关闭至托盘自动隐藏 Dock 图标、模板菜单栏图标与纯白圆角应用图标。
- macOS 凭证采用本地 `0600` 随机主密钥 + AES-256-GCM 加密，升级新版本不再反复弹出钥匙串密码框。
- 支持 macOS 应用内检查更新并下载校验 `.dmg` 安装包；GitHub Actions 自动并行构建 Windows NSIS 与 macOS Apple Silicon DMG 并汇总生成 `SHA256SUMS.txt`。

### 优化与修复
- 统一双端 `rclone` 挂载为 `--vfs-cache-mode full` + `--buffer-size 0` + 按需递增分块（`1M` → `32M`），解决 macOS Finder 预览与随机读场景下的读放大卡顿问题。
- 修复 VFS 稀疏缓存统计虚报问题，macOS 与 Windows 均改为统计真实物理磁盘占用。
- 增强局域网反向互认发现、控制面强制直连无代理并过滤代理 TUN 虚拟网段（`198.18.0.0/15`），提升多网卡与代理环境下的发现稳定性。

## [0.1.0] - 2026-12-04

### 新增功能
- 局域网自动发现（UDP 广播）与手动添加远程 IP（支持跨网段、Tailscale、ZeroTier）。
- 一键共享本机硬盘或文件夹（内置 `rclone` 加密 SFTP 服务），支持只读 / 读写权限与拖拽创建共享。
- 一键将远程共享挂载为 Windows 本地虚拟盘符（内置离线 `WinFsp` 驱动安装包），支持自动重连与 Windows DPAPI 密码加密保存。
- 系统托盘后台驻留、开机自启与中英文 / 浅色深色主题切换。
- LocalSend 风格极简侧边栏与无原生标题栏的沉浸式 Windows 11 圆角窗口。
- 连接 GitHub Releases 自动检查更新，支持更新日志预览、SHA-256 完整性校验、静默安装与自动重启。

[Unreleased]: https://github.com/mohen-ink/MoMount/compare/v0.1.2...HEAD
[0.1.2]: https://github.com/mohen-ink/MoMount/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/mohen-ink/MoMount/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/mohen-ink/MoMount/releases/tag/v0.1.0
