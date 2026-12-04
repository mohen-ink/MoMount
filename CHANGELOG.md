# Changelog

本项目的所有重要变更都将记录在此文件中。

发布新版本时，请按 `## [x.y.z] - YYYY-MM-DD` 格式在此文件顶部添加对应版本的更新日志，推送 `vX.Y.Z` Tag 后，GitHub Actions 会自动构建 Windows 安装包并读取对应版本的日志发布 Release。

## [Unreleased]

## [0.1.0] - 2026-12-04

### 新增功能
- 局域网自动发现（UDP 广播）与手动添加远程 IP（支持跨网段、Tailscale、ZeroTier）。
- 一键共享本机硬盘或文件夹（内置 `rclone` 加密 SFTP 服务），支持只读 / 读写权限与拖拽创建共享。
- 一键将远程共享挂载为 Windows 本地虚拟盘符（内置离线 `WinFsp` 驱动安装包），支持自动重连与 Windows DPAPI 密码加密保存。
- 系统托盘后台驻留、开机自启与中英文 / 浅色深色主题切换。
- LocalSend 风格极简侧边栏与无原生标题栏的沉浸式 Windows 11 圆角窗口。
- 连接 GitHub Releases 自动检查更新，支持更新日志预览、SHA-256 完整性校验、静默安装与自动重启。

[Unreleased]: https://github.com/mohen-ink/MoMount/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/mohen-ink/MoMount/releases/tag/v0.1.0
