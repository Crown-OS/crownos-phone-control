---
description: "iphone-control 全部 18 个核心 MCP 工具与 6 个可选开发者工具（日志、崩溃、安装 App、Web Inspector）参数与用法说明。"
---

# 工具一览

MCP 服务提供 18 个工具，开启[开发者工具](#开发者工具-显式开启)后 24 个。坐标单位是**点**，和整屏截图的像素一一对应（iPhone 15 Pro Max 是 430×932），agent 从截图上读到的位置可以直接点。坐标随屏幕方向变化：转屏后同一个位置的坐标不同，要重新截图。不同设备屏幕尺寸不同，iPad mini 5 竖放是 768×1024。

## 看屏幕

| 工具 | 作用 |
|---|---|
| `iphone_status` | 是否就绪、是否锁屏、前台 App、屏幕尺寸；手机一直不应答时说明怎么重新配对，并附 Xcode 许可提示 |
| `iphone_screenshot` | 截图；给出 `x`、`y`、`width`、`height` 时只返回这块区域的放大图，看清小字和小图标 |
| `iphone_list_elements` | 列出屏幕上带文字的元素：类型、文字、中心点、尺寸；`filter` 可按文字或类型筛选。结构化输出含 `matched_count`（本次读到且匹配的元素数）和 `truncated`（是否受 `limit` 截断）；原生读树提前截断时还会返回 `incomplete: true` 与 `incomplete_reason`（`element_limit` / `timeout` / `depth_limit` / `unreadable` / `overlays_incomplete`）。操作和批量的 `then: "elements"` 也返回这些字段 |
| `iphone_wait_for` | 默认等文字出现，支持 `kind`（元素类型）、`id`（精确 accessibility identifier）与 `match`（`auto` / `exact` / `contains`）；传入 `kind` 或 `id` 时 `text` 可为空字符串。`state: "disappeared"` 等当前界面不再匹配。输入框里正在编辑的字不计入匹配。`timeout` 默认 5 秒，最多 30 秒 |
| `iphone_list_apps` | 已安装的 App；只读，没有 `then` |

开启[自动解锁](./auto-unlock)时，手机锁着的话，`iphone_screenshot`、`iphone_list_elements`、`iphone_wait_for` 也会先解锁。这些工具标为「只读」，指的是不改界面内容。`iphone_status`、`iphone_list_apps` 不会解锁。

## 操作

| 工具 | 作用 |
|---|---|
| `iphone_tap` | 按坐标点击；`count` 在同一点连点（双击、要短时间内连点几下的入口） |
| `iphone_scroll_collect` | 逐屏滚动收集列表行，支持按文字过滤和看到目标就停止。默认在屏幕正中滑动；iPad 分栏界面（设置、邮件）用 `x` 指定滚动哪一栏，比如左栏。操作被暂停或接管时，仍连接的客户端会收到已读到的行和停止原因 `interrupted`。手机停留在最后一屏。 |
| `iphone_tap_element` | 按文字点击，支持 `kind`（元素类型）、`id`（精确 accessibility identifier）与 `match`（`auto` / `exact` / `contains`；传入 `kind` 或 `id` 时 `text` 可为空字符串）；中心被悬浮栏、键盘挡住时改点露出来的部分，整个被挡住就不点。带 `scroll`（`down` / `up`）时，屏幕上没有就慢慢边滑边找，找到就点，滑到底或滑满 `max_scrolls`（默认 8）次为止 |
| `iphone_long_press` | 长按；`seconds` 默认 1，最多 10 |
| `iphone_swipe` | 滑动；列表停稳后才返回。`seconds` 默认 0.3，最多 10。`hold` 先在起点按住几秒再移动，用来拖动要先长按才拿得起来的东西（主屏幕图标、可排序的列表项），0.6 左右即可；`seconds + hold` 总计不超过 10 秒 |
| `iphone_type_text` | 在当前输入框输入文字（支持中文），输完读回核对，丢字会补上；`submit` 时按回车。`replace: true` 替换当前普通输入框的全文（`text` 为空时清空），核对全文后才会按回车；先选中原文再粘贴覆盖，失败时原文还在 |
| `iphone_press_button` | `home`、`volume_up`、`volume_down`、`lock` |
| `iphone_launch_app` / `iphone_terminate_app` | 启动 / 结束 App，可以用名字（如「设置」）或 Bundle ID |
| `iphone_open_url` | 打开链接或 URL Scheme |
| `iphone_batch` | 一次执行最多 20 步，出错就停。步骤全是坐标点击时，`one_gesture` 把它们放进一个手势里依次点完，适合在同一个键盘上连按。MCP 客户端取消调用时，剩下的步骤不再执行；没选定设备时，执行中控制的设备变了也会停下报错 |

点击、长按、滑动和输入会在 `structuredContent.delivery` 中明确报告输入的发送状态（使用 `then` 时，界面回读结果另由 `readback` 报告）：

| `delivery` 状态 | 含义 | Agent 建议动作 |
|---|---|---|
| `sent` | 输入已成功发送给设备 | 继续下一步或看 `readback` 确认界面变化 |
| `not_sent` | 发送前即失败（如设备锁屏、超时未排队、参数拒绝） | 动作确定未执行，可安全重试或换策略 |
| `unknown` | 请求已发出但中途断连/超时 | **切勿盲目重试**，先截图或读元素确认是否已生效 |

## 接着多台设备

同一时间只控制一台，其他工具都作用在它上面。只接着一台时不用管这两个工具。

| 工具 | 作用 |
|---|---|
| `iphone_list_devices` | 列出经 USB 或 Wi-Fi 连接的 iPhone/iPad：名字、型号、iOS 版本、UDID，标出正在控制哪台、有没有设自动解锁密码；`links: true` 时附带各设备连接线路 |
| `iphone_select_device` | 改为控制另一台（UDID 或设备名；已配对或历史已知的离线设备也可按 UDID 预选，上线后自动接管），重启后还记得；`auto` 改回自动选。切过去后通常几秒就绪。设了 `IPHONE_UDID` 时不能切换 |

详见[多台设备](./multi-device)。

## 开发者工具（显式开启）

给 MCP 服务设 `IPHONE_CONTROL_DEV_TOOLS=1` 后多出六个工具。默认关闭，用不到的 agent 不必多读这些工具说明。

| 工具 | 作用 |
|---|---|
| `iphone_app_logs` | 读手机的系统日志（默认、Error、Fault 级别；Debug、Info 会拖慢手机，不记录），可按 App 或进程、文字、时间筛选。第一次调用才开始记录：先调一次，复现问题，再调一次。缓冲有上限，结果会说明覆盖多久 |
| `iphone_crash_reports` | 列出崩溃报告，或读取其中一份 |
| `iphone_install_app` | 安装签好名的 `.ipa` 或 `.app`（路径在运行守护进程的机器上） |
| `iphone_uninstall_app` | 卸载 App 及其数据。只接受 Bundle ID 或完整的显示名（不分大小写），对不上或同名的有多个时不卸载，并列出候选 |
| `iphone_web_targets` | 列出可检查的网页和 WebView（Safari 标签页、混合 App 的调试构建）；页面所在的 App 要在前台 |
| `iphone_web_eval` | 在页面里执行 JavaScript，以 JSON 返回结果：读网页内容比截图快、省 token、也更准 |

这些工具都不会自动解锁手机。开启前先看[安全与隐私](./security)。

## 操作后顺带看界面：`then`

上面「操作」一节的工具（`iphone_scroll_collect` 除外，它本来就返回收集到的行和最后一屏）都可以带 `then`，等界面稳定后顺带返回操作后的样子，省一次往返：

| 参数 | 含义 |
|---|---|
| `then` | `elements`（元素列表）或 `screenshot`（截图） |
| `then_filter` | 只列包含这段文字（或这种类型）的元素 |
| `then_region` | 只返回截图里 `[x, y, width, height]` 这块的放大图，例如游戏棋盘 |
| `then_settle` | 最多等几秒让界面稳定，默认 1.5，最多 10 |

结果里会说明等了多久、页面是否可能还在加载、有没有弹窗挡着。不带 `then` 时，如果有系统弹窗挡着也会提醒。

## 原生控制的几处细节

手机经原生控制操作，agent 要知道这几点：

- **屏幕外的列表行**不列出，须先滚动（可用 `iphone_scroll_collect` 或 `iphone_tap_element` + `scroll`）。
- **文字输入**一律经剪贴板粘贴，守护进程自动点「允许粘贴」并在核对后还原剪贴板；`replace: true` 失败时保留原文。
- **元素粒度**：常将列表整行合并为一个元素（如「Wi-Fi、Home-WiFi」），子串匹配照常可用。
- **不会重做**：请求已经发到手机、连接才断开时不重做，因为动作可能已经做了。工具会报错，agent 要先截图确认再决定。

## AI 任务里：`iphone_confirm`

agent 在 [AI 任务](./remote#给-agent-平台用-ai-任务)里时（控制台交给它的任务，或 `task run` 启动的），工具列表里多一个 `iphone_confirm`：付款、删除、发消息、改账号或隐私设置之前，它用这个工具请你确认，等你在控制台上或用 `iphone-control task approve`/`reject` 回答；拒绝时它停下，不做这一步。任务限定了 App 时，到了别的 App 也会停下来问你；卸载 App（`iphone_uninstall_app`）在任务内无论是否限定范围，守护进程一律先暂停等待人工确认。任务进行中，别的客户端只能看，操作手机会被拒绝。

完整参数见仓库里的 [docs/tools.md](https://github.com/Derrors/iphone-control/blob/main/docs/tools.md)（英文）。
