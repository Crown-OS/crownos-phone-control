# 第三方组件

本项目自己的代码以 MIT 发布。下列组件保留各自的许可证。详细分析见 [docs/licensing.md](docs/licensing.md)。

CrownOS 分支：只支持 iOS 27 及以上，不登录 Apple ID、不签名，手机上不装任何东西。

| 组件 | 版本 / 提交 | 许可证 | 引入方式 | 改动 |
|---|---|---|---|---|
| [DeviceKit](https://github.com/devicekit/DeviceKit/blob/fab82bd988405367c915143e293479f481e93ba0/Source/Device.generated.swift) | `fab82bd988405367c915143e293479f481e93ba0` | MIT | `crates/ictl-types/src/models.rs` | 提取 iPhone 和 iPad 的硬件标识与型号名称 |
| [idevice](https://github.com/jkcoxson/idevice) | CrownOS 的 fork [Crown-OS/crownos-idevice](https://github.com/Crown-OS/crownos-idevice)（tag `v0.1.68-9-crownos1`，提交 `66c3800`），基于 [Derrors/idevice](https://github.com/Derrors/idevice) 的 `v0.1.68-9`（提交 `fb9a4d7`） | MIT | git 依赖，`[patch.crates-io]` | CrownOS 的改动：向苹果 TSS 服务器（`gs.apple.com`）个性化开发者镜像时如实标明 `User-Agent: CrownOS-phone-control/1.0`（`idevice/src/tss.rs` 的 `TSS_USER_AGENT`）。Derrors fork 上的改动：lockdown TLS 配对身份校验与网络发现加固；HTTP/2 RFC 9113 流控/窗控/PING/PADDED 修复、接收窗合并、16 KiB 读缓冲移至堆、文件传输切片借用消拷贝与发送超时/取消防连接污染；`rsa 0.10.0` + `x509-cert 0.3.1` 升级（消除 RUSTSEC-2023-0071）及配对私钥 `Debug` 脱敏；usbmuxd（16 MiB 上限）/XPC/AFC/DVT/`os_trace_relay` 边界检查、64 MiB 限额与按需递增读入（`read_exact_growing`，避免伪造大长度预分配）、`send_plist`/`send_bplist` 合并 4 字节头与正文单次写出、跳过合法帧内的非日志 `os_signpost` 记录、HEVC 乱序回绕修复；TCP keepalive + `TCP_USER_TIMEOUT`、唯一安装暂存路径、每设备 TLS 配置缓存（缓存键改 SHA-256 摘要，不驻留私钥明文）、`LockdownClient::start_service_stream` 复用已认证 lockdown 会话启动服务、`os_trace_relay` 独立特性与 `stream_flags::LIVE`、`launch_application_with_payload_url`、`PasteboardServiceClient::set_items`、`utils::ns_error` 递归 `NSKeyedArchive` 解包、`IdeviceError::InternalError` 显示明细、`PayloadHeader::return_value`、DVT 放宽负载/aux 解码以保活读循环、`RemoteServerClient::spawn_reader` 按值分发消克隆并对未请求推送设 256 条上限（满时丢最旧，绝不背压 reader）且公开 `ProcessControlClient::launch_with_options` 与结构化 `DvtError::LaunchFailed`、`UniversalHidServiceClient::default_timestamp` 锚定首次 `SystemTime` + 单调 `Instant`（防重启回跳与 NTP 回拨）、`build_screen_video_offer` / `MediaNegotiationBlob::video_offer` 码率上限参数化、`CoreDeviceProxy::with_mtu` 单次写出 8192 字节上限（`MaxWriteChunk`，避免 iOS CoreDeviceProxy TLS 8192 字节读取停滞）、`remote_pairing` 双向 Ed25519 认证与原生 TLS-PSK/CDTunnel 加固（`RpPairingFile` 新增公开字段 `peer_public_key`/`peer_identifier` 并拒绝半截 pin，Pair-Setup M5/M6 验签与 `pair()` 克隆原子提交，Pair-Verify M2 验签与 X25519 `was_contributory()` 校验，`connect()` 对已 pin 文件禁止回退降级并新增 `handshake(attempt_pair_verify)` 兼容 iOS 27 `ver=26`，TLS 1.2 PSK 强制常量时间校验 `Server Finished`、修复 CBC 填充下溢与 `poll_write` `Pending` 重复加密、锁存 `close_notify` EOF 并统一 Alert 处理，`connect_tls_psk_tunnel_native_with_mtu` 前置校验 `MTU >= 1280` 与响应边界）、Linux 下无线 socket 每次读到数据后重设 `TCP_QUICKACK`（消除 iOS Nagle 与 Linux 40 ms 延迟 ACK 互等造成的每次请求约 40 ms 卡顿）及 doctest 修复 |
| [jktcp](https://github.com/jkcoxson/jktcp) | 我们维护的 fork [Derrors/jktcp](https://github.com/Derrors/jktcp)（tag `v0.1.8-3`，提交 `535c381`） | MIT | git 依赖，`[patch.crates-io]` | fork 上的改动：滑动发送/接收窗 + RFC 7323 Window Scale + 动态 RTT/RTO 重传 + RFC 6582 NewReno 部分 ACK 快速恢复 + 部分分片 ACK 推进 + 零窗探针 + 保活 + 取消安全 `StreamHandle` + `poll_shutdown` 真实 TCP 半关闭（`FinWait1`/`FinWait2`）、`AdapterHandle::is_closed` 供上层预检已关闭隧道、`Ipv4Packet`/`TcpPacket` 头与长度边界校验、`bind_udp(0)` 尝试上限（4096）与 `SendUdp` 写错立即 `fail_all`、公平轮询批量排空、有界 UDP 队列（满载丢最旧）与写超时 |
| [rmcp](https://github.com/modelcontextprotocol/rust-sdk) | 3.13.0 | Apache-2.0（部分历史代码 MIT） | crates.io | 无 |
| idevice tools | v0.1.68 | MIT | `crates/ictl-device/src/media.rs`、`hid.rs` 的按键/键码表改写自 `tools/src/coredevice_stream.rs`、`hid.rs` | 去掉日志、改错误类型 |
| [usbmuxd](https://github.com/libimobiledevice/usbmuxd) | 系统包（Linux；macOS 自带） | GPL-3.0 | 独立进程，不链接，不随项目分发（.deb 只声明依赖它） | 无 |

**不随项目分发**：开发者镜像（DDI/Cryptex）等苹果文件（用户从自己的 Xcode 提取，见 `docs/xcode-ddi.md`）；配对记录等用户数据。

完整的传递依赖许可证清单 `THIRD_PARTY_LICENSES.html` 由 cargo-about 0.9.3 按 `Cargo.lock` 生成（配置 `packaging/licenses/about.toml`），放在每个发布的压缩包里，.deb 里在 `/usr/share/doc/iphone-control/THIRD_PARTY_LICENSES.html`。

## DeviceKit

Copyright (c) 2015 Dennis Weissmann

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
