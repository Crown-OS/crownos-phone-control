---
description: "在一台 Linux 或 macOS 主机上连接多台 USB 与 Wi-Fi iPhone/iPad，通过 devices / select 或 MCP 工具按需切换控制对象。"
---

# 多台设备

一台主机可以接多台 iPhone/iPad，但一个守护进程同一时间只控制一台：所有工具和命令都作用在它上面。只接一台时不用管这一页。要让两个 agent 各控制一台、同时进行，见[同时控制多台（多实例）](./instances)。

不要让两份 iphone-control 或其他基于 usbmuxd 的工具连同一台设备。

## 查看和切换

```bash
iphone-control devices                     # 列出接着的设备，标出正在控制哪台、有没有设自动解锁密码
iphone-control select <UDID 或设备名>       # 改为控制这一台
iphone-control select auto                 # 改回自动选
```

agent 用 `iphone_list_devices` 和 `iphone_select_device`，效果一样。

- 可选 USB 或 Wi-Fi 已连接的设备；先比 UDID，再比设备名（设备名包含这段文字且只有一台也行，对上多台就报错，要用 UDID 指定）。已配对或历史已知的离线设备也可按 UDID 预选，上线后自动接管。
- 切换后要等新设备就绪，通常几秒。先用 `status`（或 `iphone_status`）确认。没设置过的设备要先[设置](#给新设备安装)。
- 浏览器控制台 `iphone-control viewer` 也能切换，见[在控制台里切换](#control-page)。

## 在控制台里切换 {#control-page}

`iphone-control viewer` 页面上方的设备选择框用来切换控制哪台设备。

- **页面实时跟着守护进程走。** 控制台通过 `/api/events` SSE 推送实时同步状态：在别处换了设备（另一个标签页、`iphone-control select`、`iphone_select_device` 工具，或拔掉后自动换了一台），页面会立刻收到变更、提示一句，并把实时画面和面板（App、元素）换到新设备上。
- **操作只发给页面显示的那台。** 页面发出的每个操作都带着它显示的设备；守护进程已经不控制那台时，操作会被拒绝，不会发到另一部手机上。
- **新设备没就绪时**，画面区域会说明原因：
  - 没有连上设备：用数据线连上，确认数据线能传数据。
  - 还没配对或没开开发者模式：在终端运行 `iphone-control setup --reconfigure`，选「手机」。
  - 正在准备手机（原生控制）：挂载开发者镜像、连接无障碍服务，通常几秒到半分钟。
  - 设备重启后还没解锁过：在设备上手动解锁一次。
  - 手机一直不应答：重新配对（`iphone-control setup` 或 `idevicepair pair`），然后在手机上点「信任」。
- 同一时间只控制一台，不能并排看两部手机；启用[多实例](./instances)时，设备列表会标出归属其他实例的设备并禁用对应选项，且禁用「自动」选项。
- AI 任务执行中不能切换；设了 `IPHONE_UDID` 时也不能切换。

## 控制哪一台

| 优先级 | 来源 | 行为 |
|---|---|---|
| 1 | 环境变量 `IPHONE_UDID` | 固定这一台，`select` 切不走 |
| 2 | `select` 或 `iphone_select_device` 选定的 | 写进 `state.json`，重启后还记得 |
| 3 | 自动选（没选过，或 `select auto`） | 正在控制的那台一直用到它断开，断开后换接着的另一台 |

**选定的设备没接时**，状态是「手机未连接」，不会换到另一台，免得操作和自动解锁落到别的设备上。离线超过 `OFFLINE_ALERT_MIN` 分钟还会推送离线通知。`status` 的「选设备」行能看到选的是哪台，`select auto` 恢复自动选。

**自动选时**，如果 `iphone_batch` 执行到一半控制的设备变了（比如拔线后换到另一台），批处理会停下报错。

## 给新设备安装

```bash
iphone-control select <新设备>
iphone-control setup --reconfigure     # 选「手机」：配对、开发者模式
```

设置只作用于正在控制的那台，所以要先 `select`。只能控制 iOS 27 及以上。

## 自动解锁

密码按设备分开存：

```bash
iphone-control passcode set --device <UDID 或设备名>     # 设备要接着
```

停用也按设备：一台自动解锁失败，只停用这一台，直到对它运行 `unlock-reset`（别的设备加 `--device <UDID>`）。见[自动解锁](./auto-unlock)。

## 通知

通知标题带着设备名（手机上设置的名称），看标题就知道是哪台；`status`、`devices` 列出的也是这个名字。

## iPad 的差异

- **Touch ID 机型：** 锁屏上滑后是「触控 ID」提示，要先点「使用密码」才有键盘，自动解锁时守护进程会自己点。
- **横屏：** 坐标按当前方向算，自动解锁和 HID 后备路线会换算回设备的原始方向。
- **屏幕尺寸不是 430×932：** iPad mini 5 竖放是 768×1024，以截图和 `iphone_status` 为准。

本分支还没在 iOS 27 的 iPad 上验证过。
