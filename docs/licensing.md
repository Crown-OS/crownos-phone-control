# 许可证

## 结论

- 本项目自己的代码使用 **MIT**。
- 可以做到：依赖中没有 GPL 代码被链接进本项目的二进制。
- CrownOS 分支：只支持 iOS 27 及以上，已删除 Apple ID 登录、签名、anisette 和 WebDriverAgent，原来 vendor 的 Impactor 组件（`plume_core`、`plume_store`、`omnisette`、`apple-codesign`）和 `crates/ictl-sign` 都已移除，不再分发，也不再编译进二进制。本仓库不再 vendor 任何第三方源码。

## 依赖许可证（按源码和 crates.io 核实，2026-12）

| 依赖 | 用途 | 许可证 | 使用方式 | 义务 |
|---|---|---|---|---|
| idevice（fork Derrors/idevice `v0.1.68-9`） | 设备通讯 | MIT | git 依赖（`[patch.crates-io]`，我们维护的 fork）；`ictl-device/src/media.rs` 与 HID 键码表改写自它的 tools，日志改用其 `os_trace_relay` 与 `stream_flags::LIVE`（MIT） | 保留版权声明 |
| jktcp（fork Derrors/jktcp `v0.1.8-3`） | 用户态 TCP（idevice 间接依赖） | MIT | git 依赖（`[patch.crates-io]`，我们维护的 fork） | 同上 |
| rmcp 3.13.0 | MCP SDK | Apache-2.0（部分历史代码 MIT） | crates.io 依赖 | 保留 NOTICE/版权声明 |
| tokio、reqwest、quick-xml、image、clap、serde 等 | 通用 | MIT / Apache-2.0 | crates.io 依赖 | 保留声明：`THIRD_PARTY_LICENSES.html` 由 cargo-about 按 Cargo.lock 生成，含许可证全文，放在每个发布的压缩包里（.deb 里在 `/usr/share/doc/iphone-control/`），和 `LICENSE`、`THIRD_PARTY.md` 一起 |
| usbmuxd | USB 守护进程 | **GPL-3.0**（以其 README 为准；GitHub 显示 GPL-2.0 有误） | 系统包（Linux 上用发行版的包，.deb 只声明依赖；macOS 自带），独立进程，不链接 | 不随项目分发，没有额外义务（以前的 Docker 镜像里带着它，要提供对应源码） |

## 依赖许可证检查

`packaging/licenses/about.toml` 列出允许的许可证（MIT、Apache-2.0、BSD、ISC、MPL-2.0 等）。依赖里出现列表以外的许可证（例如 AGPL、没有许可证声明的 crate）时 cargo-about 报错，CI 和发布都会失败，要人看过再决定。

## 不能分发的东西

| 东西 | 原因 | 处理 |
|---|---|---|
| 开发者镜像（DDI、Cryptex 组件、BuildManifest） | 苹果的文件 | 从不下载，发布包和仓库都不包含。每个用户用 `scripts/extract-ddi-from-xcode.py` 从自己的 Xcode 提取到 `ddi/`（见 `docs/xcode-ddi.md`），也可以用 `ICTL_DDI_DIR` 指向别的目录 |
| 配对记录 | 用户秘密 | 只在用户的数据目录里，`.gitignore` 排除 |

## 其它合规提示

- 本项目不包含、也不帮助绕过任何 iOS 安全机制：重启后首次解锁需要用户本人在手机上完成。
