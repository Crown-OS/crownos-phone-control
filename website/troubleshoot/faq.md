---
description: "iphone-control 常见问题与排查方法：使用 status 与 doctor 逐层定位 USB/Wi-Fi、开发者模式、iOS 27 原生控制、重新配对与锁屏问题。"
---

# 常见问题

先运行这两个命令，大多数问题都能看出来：

```bash
iphone-control status    # 守护进程和设备的状态、最近日志
iphone-control doctor    # 逐层检查，每项失败都给出修复办法
```

## 状态说明

提示文字默认跟随系统语言（`zh*` 为简体中文，其余为英文），设了 `IPHONE_CONTROL_LANG=zh|en` 时按设置显示。守护进程每 10 秒自动重试一次，原因排除后会自行恢复。

| `status` 显示 | 含义 | 怎么办 |
|---|---|---|
| 手机未连接 | usbmuxd 看不到手机 | 检查数据线、解锁手机；Linux 上确认装了系统的 usbmuxd（`sudo apt install usbmuxd`）。接着多台时，选定的那台没接也显示这个：看 `status` 的「选设备」行，或运行 `select auto`，见[多台设备](../guide/multi-device) |
| 未配对 | 没有配对记录 | 运行 `setup --reconfigure` 选「手机」，手机上点「信任」 |
| 开发者模式未打开 | — | 在手机的 设置 → 隐私与安全性 → 开发者模式 打开。手机被开发者工具连接过才会出现这个开关，运行 `setup --reconfigure` 选「手机」会处理 |
| 手机锁屏，隧道建不起来 | 重启后还没解锁过 | 手动解锁一次；解锁前状态一直是这个，守护进程会定期重试 |
| 正在准备手机（挂载开发者镜像、连接无障碍服务） | 原生控制（iOS 27 及以上）正在准备 | 等一下，通常几秒到半分钟；保持手机解锁 |
| 准备手机失败，稍后重试：… | 原生控制没准备好 | 看冒号后的错误，运行 `doctor`，见[原生控制准备不好](#native-control) |
| …手机不应答开发者服务（开发者镜像查询一直超时）… | 手机不应答开发者服务，多半要重新配对 | 解锁手机。还不行就运行 `iphone-control setup`（会提议重新配对）或 `idevicepair pair`，然后在手机上点「信任」。`doctor` 也会报出来，见[手机不应答](#repair) |
| 就绪 | 一切正常。请确认 Xcode 许可协议（EULA）是否允许你的具体用途 | — |
| 这台设备由实例 X 控制 | 另一个实例（[多实例](../guide/instances)）拿着这台设备的租约 | 让那个实例放开它（`--instance X select` 另一台，或 `instance remove X`），本实例会自动接手；或者给本实例选另一台 |
| 有命名实例时默认实例只控制选定的那台，还没选 | 有命名实例时默认实例不自动选设备 | `iphone-control select <UDID>` 给它选一台（别的实例的设备除外） |

## 手机连不上

- **Linux 上没有 usbmuxd：** 守护进程用系统的 usbmuxd，不会自己启动。`sudo apt install usbmuxd`（deb 包会自动装）。以前为 Docker 部署做过 `sudo systemctl mask usbmuxd` 的，先 `sudo systemctl unmask usbmuxd`。
- **守护进程没在运行：** `iphone-control service status` 看看，`iphone-control service start` 启动。直接运行 `iphone-control` 也会在服务没运行时启动它。
- **别的工具占着手机：** 同时运行 go-ios、pymobiledevice3 等会冲突。
- **数据线：** 有的线只能充电。`lsusb` 里看不到 Apple 设备（`05ac`）时换根线或换个口。
- **拔插后：** USB 热插拔由 `usbmuxd Listen` 立即唤醒巡检，原生控制通常几秒恢复。
- **充电时大约每分钟断开一次：** 手机开着「设置 → 电池 → 充电 → 80% 上限」时，在 80% 附近反复开始、停止充电，每次 USB-C 重新协商供电都会让 USB 断开 3～5 秒。用来做自动化的手机把上限改成 100%。
- **Mac 上：** usbmuxd 是系统自带的，`doctor` 报连不上时运行 `sudo launchctl kickstart -k system/com.apple.usbmuxd`。见 [macOS](../deploy/macos)。

## Wi-Fi 无线控制排障 {#wifi}

- **拔线后设备消失或搜不到：** 手机与主机必须在同一局域网子网内，且路由器未开启客户端 / AP 隔离；Linux 上在容器里运行时需用 `--network host`。Linux 默认由守护进程自行发现无线设备，macOS 默认经系统 usbmuxd 发现（由 `ICTL_WIFI_DISCOVERY` 控制，见[配置](../guide/configuration)）。macOS 上拔线后消失时，请先用 USB 接回，在 Finder 打开该 iPhone 的「通用」，勾选「接入 Wi-Fi 时显示此 iPhone」并点击「应用」。
- **收到「Wi-Fi 离线」通知（`offline`）：** iPhone/iPad 锁屏休眠后可能关闭或暂停 Wi-Fi 监听（Wi-Fi 离线与 USB 离线共用 `offline` 通知，仅文案不同）。点亮/唤醒手机屏幕或插回数据线即可自动恢复。
- **收到「Wi-Fi 连接已停用」安全告警（`wifi-identity`）：** 无线 TLS 握手时对端证书公钥与 `wifi on` 时记录的设备公钥不匹配（可能遇到中间人攻击、IP 被别台设备复用或手机重配）。守护进程会立刻阻断该设备的无线连接；请先用 USB 接回核对，确认无误后重新配对并运行 `iphone-control wifi on`。
- **进一步诊断：** 运行 `iphone-control wifi` 查看已授权的无线设备，运行 `iphone-control doctor` 逐层检查网络发现、配对记录与连接状态。

## 原生控制准备不好 {#native-control}

手机经原生控制操作，只要配对、开发者模式、开发者镜像和无障碍服务。`status` 一直是「准备手机失败」时：

- **缺开发者镜像：** 它从不下载。用 `scripts/extract-ddi-from-xcode.py` 从你自己的 Xcode 取出（[docs/xcode-ddi.md](https://github.com/Crown-OS/crownos-phone-control/blob/main/docs/xcode-ddi.md)），报错会写明缺哪个文件。连续三次挂载失败时，日志会提示换新一点的 Xcode 来取。
- <a id="repair"></a>**手机不应答：** 开发者镜像查询一次又一次超时（在一台原本能用的 iPhone 上遇到过，重新配对后才好）。连续三次超时后，`status` 和 `doctor` 会提示。解锁手机；还不行就运行 `iphone-control setup`（会提议重新配对）或 `idevicepair pair`，在手机上点「信任」。
- **苹果签名服务拒绝：** 挂载时要向 `gs.apple.com` 申请这台手机的票据。失败时检查网络或代理（`HTTPS_PROXY`）。
- **手机锁着：** 准备时手机要保持解锁。
- **还是不行：** 运行 `doctor` 看卡在哪一层，[提 issue](https://github.com/Crown-OS/crownos-phone-control/issues)。

## AI 客户端

- **MCP 工具不见了：** 运行 `iphone-control setup --reconfigure` 选「注册 MCP」，或运行 `iphone-control mcp-config` 打印注册命令，然后开一个新会话。
- **「守护进程正忙…已放弃执行」：** 一个操作排队超过 30 秒，为免点到已经变了的屏幕而放弃。截图看看再重试。
- **操作报错说连接中途断开：** 请求已经发出，动作可能已经做了，为免点两次、输两遍不会重做。先截图确认。
- **点了没反应：** 可能有系统弹窗挡着，工具结果里会提示「屏幕上有系统弹窗…」，先点掉它。
- **输入的字不全：** `iphone_type_text` 会读回核对并补上；仍提示对不上时，说明 App 在输入过程中改写了输入框，分几段输入。
- **控制台里用 Codex / Claude Code 跑任务报错或不读 `~/.codex/config.toml`：** 控制台启动的内置 Agent 均运行在隔离模式下（仅允许手机 MCP 工具，不开放本机文件/shell）。Codex 需升级到 `>= 0.160.0`，且控制台会忽略 `~/.codex/config.toml`、仅通过 `IPHONE_CONTROL_CODEX_*` 环境变量配置模型/提供商（见[配置](../guide/configuration)）；Claude Code 屏蔽内置工具、hooks、自动记忆和 Chrome 扩展，但沿用本机登录态与提供商配置。

## 打开控制台要登录、提示「令牌不对」

所有经 HTTP 的访问都要登录，本机也一样。在接着手机的机器上运行 `iphone-control viewer token`，点开它打印的链接（或者在登录页粘贴令牌）。之前登录过、现在又回到登录页，可能是令牌被换掉或删掉了（`viewer token show <名字> --new`、`remove`），或是升级后旧版 `v1`/`v2` cookie 已停用（重新登录一次获取 30 天 `v3` cookie 即可）。一分钟里输错 20 次后，这一分钟内错的令牌一律被拒（提示稍后再试），正确的令牌照样能登录，别人乱试挡不住你。只读令牌能看不能操作，页面上会显示「只读」。见[控制台与远程使用](../guide/remote)。

## 局域网打开控制台时提示证书不受信任

`--lan` 时用的是本机生成的自签证书，第一次打开浏览器会警告。在警告页的证书详情里核对 SHA-256 指纹，和 `iphone-control service status`（或控制台启动时）显示的一致就继续访问。机器换了 IP 会重新生成证书，要再核对一次。不想看到警告，用 `--tls-cert`/`--tls-key` 换成自己的证书（mkcert、`tailscale cert`）。

## 从别的机器连不上控制台、`/mcp` 或 `task --url`

- 401：没带登录令牌或令牌不对。命令行和 `mcp --url` 读 `IPHONE_CONTROL_VIEWER_TOKEN`；MCP 客户端要带请求头 `Authorization: Bearer <令牌>`；Agent 只带任务口令时，任务结束后也会是 401。
- 证书错误：自签证书要信任它。iphone-control 的命令加 `--ca cert.pem`（`IPHONE_CONTROL_CA`），Node 写的客户端用 `NODE_EXTRA_CA_CERTS=cert.pem`；证书在接着手机的那台机器的 `~/.local/share/iphone-control/viewer-tls/cert.pem`。
- 连接被拒绝或超时：控制台要开 `--lan`；只接受局域网地址（含 Tailscale 的 100.64/10）来的连接。这台电脑配了代理时，把那台机器的 IP 加进 `NO_PROXY`。
- 403：只读令牌不能操作，或者 `Host` 不是那台机器的名字或地址（用 `--lan-host` 加名字）。

## 控制台切换设备后没有画面

画面区域会写明原因：没连上、还要配对或打开开发者模式（运行 `iphone-control setup --reconfigure` 选「手机」）、正在准备手机（通常几秒）、要先解锁。AI 任务执行中，或设了 `IPHONE_UDID` 时，不能切换设备。见[多台设备](../guide/multi-device)。

## 控制台画面卡、流量大

看画面下方写的编码方式。iOS 27 及以上、浏览器能解 HEVC 时是「HEVC iPhone」，约每秒 60 帧；浏览器解不了时换 Mac 上的 Chrome 或 Safari。浏览器解不了 HEVC 时，装上 ffmpeg 再重启 `iphone-control viewer`，画面转成 H.264；启动时终端里会写用的是哪个编码器，`doctor` 会检查 ffmpeg 和显卡能不能用。链路很慢时，画面帧率会下降，但不会越来越滞后；可以在控制台「设置」里打开「弱网模式」，流量约减一半（HEVC 和 H.264 都有效），H.264 还可以把 `IPHONE_CONTROL_VIEWER_QP` 调大一些（比如 `24`）。见[控制台的画面](../guide/cli#viewer-picture)。

## 灵动岛一直显示「配对的电脑」、手机不自动锁屏

HID 后备路线使用时，iOS 27 及以上原生控制下的点击、滑动和按键（它们也经 HID），以及控制台在显示手机自己的视频（iOS 27 及以上）时，会开一个屏幕镜像会话；不再使用（关掉控制台页面）后默认 120 秒自动关闭（可通过 `IPHONE_CONTROL_HID_IDLE_SECS` 调整）。图标一直不消失时，重启一下守护进程（`iphone-control service restart`）。

## 收到「守护进程异常重启」告警（`daemon`）

守护进程在 `run-state.json` 中记录运行标记，正常退出、`service restart` 或升级时会自动清除。若进程崩溃、被 `SIGKILL` 杀死或因设备调用卡死 10 分钟触发看门狗退出，被 launchd / systemd 重新拉起后新进程会记录事件并发送 `daemon` 告警（崩溃循环时 30 分钟冷却防刷屏）。请查看 `iphone-control status`、`~/.local/share/iphone-control/logs/daemon.log` 以及系统服务日志（Linux 用 `journalctl --user -u iphone-control`，macOS 看 `~/Library/Logs/iphone-control/daemon.log`）。

## `doctor` 提示「已移除的配置项」

若 `~/.config/iphone-control/env` 或环境中仍留有旧版已移除配置项的非空值（如早期版本的实验开关或已废弃变量），守护进程启动日志和 `iphone-control doctor` 会输出温和的 `⚠️` 提示，但不会报错或影响正常使用。从 `~/.config/iphone-control/env` 中删掉对应行后运行 `iphone-control service restart` 即可消除提示。

## 报告问题

[提 issue](https://github.com/Crown-OS/crownos-phone-control/issues) 时请附上机型、iOS 版本、安装方式（一行命令、Homebrew、deb 或源码）和 `doctor` 的输出，先去掉 UDID、通知密钥等隐私信息。
