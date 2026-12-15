//! `iphone-control doctor`：逐层诊断，每项失败都给出修复办法。

use std::time::Duration;

use crate::core::{Daemon, Inner};
use crate::machine::DeviceState;

impl Daemon {
    /// What [`Self::doctor`] checks without the phone, done before it takes the device lock (`ffmpeg -version` alone
    /// can take 5 s for each ffmpeg found, and the phone was held meanwhile)
    pub(crate) async fn doctor_host(&self) -> DoctorHost {
        let listed_gen = self.gate.generation();
        DoctorHost {
            listed_gen,
            usbmuxd: self.list_endpoints().await.map_err(|e| e.to_string()),
            usbmuxd_up: ictl_device::usbmuxd_running().await,
            usb: ictl_device::host_ios_usb_present().await,
            picture: viewer_picture().await,
            removed_env: crate::protocol::env::active_removed(),
        }
    }

    pub(crate) async fn doctor(&self, g: &mut Inner, host: DoctorHost) -> String {
        let mut out: Vec<String> = Vec::new();
        let mut fails = 0;

        out.push(ictl_l10n::tr!("== 设备连接", "== Device connection").into());
        match &host.usbmuxd {
            // nothing on USB: Linux's usbmuxd has exited after the last phone. A phone on USB without it is the error below
            Ok(_) if !host.usbmuxd_up && host.usb != Some(true) => out.push(
                ictl_l10n::tr!(
                    "ℹ️ usbmuxd 没在运行（Linux 上拔掉最后一台手机后它会退出），不影响经 Wi-Fi 控制",
                    "ℹ️ usbmuxd isn't running (on Linux it exits once the last phone is unplugged); control over Wi-Fi is unaffected"
                )
                .into(),
            ),
            Ok(_) if host.usbmuxd_up => out.push(ictl_l10n::tr!("✅ usbmuxd 在运行", "✅ usbmuxd is running").into()),
            Ok(_) => {
                out.push(ictl_l10n::tr!(
                    "❌ USB 上接着手机，但 usbmuxd 没在运行\n     → 用的是系统的 usbmuxd 服务（插上手机时由 udev 拉起）：确认已安装 usbmuxd，重新插一次手机",
                    "❌ A phone is on USB but usbmuxd isn't running\n     → using the system usbmuxd service (udev starts it when the phone is plugged in): make sure usbmuxd is installed and plug the phone in again"
                ).into());
                fails += 1;
            }
            Err(e) => {
                out.push(ictl_l10n::trf!("❌ 连不上 usbmuxd：{e}\n     → {}", "❌ Can't reach usbmuxd: {e}\n     → {}",
                    if cfg!(target_os = "macos") {
                        ictl_l10n::tr!("macOS 自带 usbmuxd，应一直在运行：sudo launchctl kickstart -k system/com.apple.usbmuxd", "macOS ships usbmuxd and it should always be running: sudo launchctl kickstart -k system/com.apple.usbmuxd")
                    } else {
                        ictl_l10n::tr!("用的是系统的 usbmuxd 服务（插上手机时由 udev 拉起）：确认已安装 usbmuxd、手机已插好", "using the system usbmuxd service (udev starts it when the phone is plugged in): make sure usbmuxd is installed and the phone is plugged in")
                    }
                ));
                fails += 1;
            }
        }
        // 判断不了（不是 Linux/macOS）就不报，免得误报「没有设备」
        match host.usb {
            Some(true) => out.push(ictl_l10n::tr!("✅ USB 上有 iPhone/iPad", "✅ An iPhone/iPad is on USB").into()),
            Some(false) if g.conn.device().is_some_and(|d| d.link() == ictl_device::Link::Wifi) => {
                out.push(ictl_l10n::tr!("当前通过 Wi-Fi 连接", "Connected over Wi-Fi").into());
            }
            Some(false) => {
                out.push(ictl_l10n::tr!("❌ USB 上没有 iPhone/iPad\n     → 插好数据线;用 USB-C 转接头的话换一根试试", "❌ No iPhone/iPad on USB\n     → check the data cable; if you use a USB-C adapter, try another cable").into());
                fails += 1;
            }
            None => {}
        }
        if let Ok(eps) = &host.usbmuxd {
            for udid in g.persisted.wifi_udids.clone() {
                if self.wifi_scope(&udid).is_err() || self.controlled_elsewhere(g, &udid).is_some() {
                    continue;
                }
                if g.persisted.wifi_is_blocked(&udid) {
                    out.push(format!("❌ {udid}: {}", crate::wifi::identity_message()));
                    fails += 1;
                    continue;
                }
                let network =
                    eps.iter().find(|e| e.udid.eq_ignore_ascii_case(&udid) && e.link == ictl_device::Link::Wifi);
                let discovery = self.discovery();
                let found = discovery.as_ref().and_then(|d| d.report(&udid));
                if network.is_none() && self.cfg.own_wifi_discovery {
                    out.push(discovery_line(&udid, found.as_ref()));
                } else if network.is_none() {
                    out.push(ictl_l10n::trf!("⚠️ {udid}：usbmuxd 没列出 Wi-Fi 端点。唤醒手机，确认手机和主机在同一子网且允许互访。企业或访客 Wi-Fi 可能隔离设备。",
                        "⚠️ {udid}: no Wi-Fi endpoint in usbmuxd. Wake the phone and check that it shares a subnet with the host and that devices can reach each other. Corporate or guest Wi-Fi may isolate devices."));
                    if cfg!(target_os = "macos") {
                        out.push(crate::wifi::finder_hint().into());
                    }
                    out.push(
                        ictl_l10n::tr!(
                            "若持续缺失，可重启 usbmuxd。",
                            "If the endpoint is still missing, you can restart usbmuxd."
                        )
                        .into(),
                    );
                }
                if let Some(ep) = network.or_else(|| eps.iter().find(|e| e.udid.eq_ignore_ascii_case(&udid))) {
                    let Ok(_hold) = self.wifi_lease(g, &udid).await else { continue };
                    let active = g.conn.device().filter(|d| d.udid.eq_ignore_ascii_case(&udid) && d.link() == ep.link);
                    let d = match active {
                        Some(d) if current_probe(g, ep, host.listed_gen, self.gate.generation()) => d.clone(),
                        Some(_) => {
                            out.push(ictl_l10n::trf!(
                                "⚠️ {udid} 的连接在诊断期间变化，请重新运行 doctor",
                                "⚠️ The connection for {udid} changed during diagnostics. Run doctor again."
                            ));
                            continue;
                        }
                        None => self.device_from_endpoint(ep),
                    };
                    match d.wifi_connections().await {
                        Ok(enabled) => {
                            out.push(format!(
                                "{} {udid} · {} · TLS ✓ · EnableWifiConnections={enabled}",
                                if enabled { "✅" } else { "❌" },
                                d.link()
                            ));
                            fails += u32::from(!enabled);
                        }
                        Err(e) => {
                            // Only the current attachment's own session may revoke its grant.
                            // A separate diagnostic probe reports its result without changing policy.
                            if active.is_some() {
                                self.maybe_block_identity(g).await;
                            }
                            out.push(format!("❌ {udid} · {}: {e}", d.link()));
                            fails += 1;
                            continue;
                        }
                    }
                    if network.is_some() {
                        let active =
                            g.conn.device().is_some_and(|d| {
                                d.udid.eq_ignore_ascii_case(&udid) && d.link() == ictl_device::Link::Wifi
                            }) && g.conn.state == DeviceState::Ready
                                && g.conn.connected_at.elapsed() > Duration::from_secs(10);
                        // by where this endpoint comes from: usbmuxd may list network devices too (macOS, netmuxd)
                        let own = network.is_some_and(|ep| discovery.as_ref().is_some_and(|d| d.owns(ep)));
                        out.push(
                            match (active, own) {
                                (true, false) => ictl_l10n::tr!(
                                    "✅ 无线控制会话仍在线（保活由 usbmuxd 管理）",
                                    "✅ Wireless control session remains online (heartbeat managed by usbmuxd)"
                                ),
                                (false, false) => ictl_l10n::tr!(
                                    "保活由 usbmuxd 管理；持续连接尚未验证",
                                    "Heartbeat managed by usbmuxd; sustained connectivity not yet verified"
                                ),
                                (true, true) => ictl_l10n::tr!(
                                    "✅ 无线控制会话仍在线（保活由守护进程管理）",
                                    "✅ Wireless control session remains online (heartbeat held by the daemon)"
                                ),
                                (false, true) => ictl_l10n::tr!(
                                    "保活由守护进程管理；持续连接尚未验证",
                                    "Heartbeat held by the daemon; sustained connectivity not yet verified"
                                ),
                            }
                            .into(),
                        );
                    }
                }
            }
        }
        if g.conn.missing.is_some() && g.waiting() {
            out.push(ictl_l10n::tr!("正在等待手机重新连接", "Waiting for the phone to reconnect").into());
            return out.join("\n");
        }
        match (g.conn.device(), &g.conn.info) {
            (Some(d), info) => {
                let i = info.clone().unwrap_or_default();
                out.push(ictl_l10n::trf!(
                    "✅ 已连接 {} {} iOS {}",
                    "✅ Connected {} {} iOS {}",
                    d.udid,
                    i.product_type,
                    i.product_version
                ));
                let major = i.major_version();
                if major > 0 && major < 17 {
                    out.push(
                        ictl_l10n::tr!(
                            "⚠️  iOS 低于 17  未在此版本测试过",
                            "⚠️  iOS below 17  not tested on this version"
                        )
                        .into(),
                    );
                } else if major > 0 && major < 27 {
                    out.push(
                        ictl_l10n::tr!(
                            "⚠️  iOS 低于 27  HID 后备路线(免签名截图/点击)不可用,只能走 WDA",
                            "⚠️  iOS below 27  no HID fallback (screenshots/taps without signing), WDA only"
                        )
                        .into(),
                    );
                }
            }
            // 选定的那台没接、别的接着：usbmuxd 没问题，不是重启它能解决的
            (None, _) if self.pinned(g).is_some() && !g.conn.connected.is_empty() => {
                let p = self.pinned(g).unwrap_or_default();
                // what select would do (as the device hints say): a named instance doesn't switch, the default
                // one only to a device no other instance has or is registered to
                let sw = self.switchable(None, g.conn.connected.iter().map(|d| d.udid.as_str()));
                let how = match (&self.cfg.instance, &self.cfg.udid) {
                    (Some(_), _) => None,
                    (None, Some(_)) => Some(ictl_l10n::tr!(
                        "或改 ~/.config/iphone-control/env 里的 IPHONE_UDID",
                        "or change IPHONE_UDID in ~/.config/iphone-control/env"
                    )),
                    (None, None) if !sw.free(None, g.conn.connected.iter().map(|d| d.udid.as_str())) => None,
                    // beside named instances the default one can't go back to automatic
                    (None, None) if sw.no_auto => Some(ictl_l10n::tr!(
                        "或 iphone-control select 换成接着的另一台",
                        "or switch to another connected device with iphone-control select"
                    )),
                    (None, None) => Some(ictl_l10n::tr!(
                        "或 iphone-control select 换成接着的另一台(auto 改回自动选)",
                        "or switch to another connected device with iphone-control select (auto for automatic)"
                    )),
                };
                let how = how.map(|h| ictl_l10n::trf!(";{h}", "; {h}")).unwrap_or_default();
                out.push(ictl_l10n::trf!(
                    "❌ 选定的设备 {p} 没连接\n     → 接上它{how}",
                    "❌ The selected device {p} is not connected\n     → plug it in{how}"
                ));
                fails += 1;
            }
            (None, _) => {
                out.push(
                    if cfg!(target_os = "macos") {
                        ictl_l10n::tr!("❌ 守护进程看不到手机\n     → 重新插拔数据线;仍不行就 sudo launchctl kickstart -k system/com.apple.usbmuxd", "❌ The daemon can't see the phone\n     → replug the cable; if that doesn't help, sudo launchctl kickstart -k system/com.apple.usbmuxd")
                    } else {
                        ictl_l10n::tr!("❌ 守护进程看不到手机\n     → 重新插拔数据线;仍不行就 sudo systemctl restart usbmuxd", "❌ The daemon can't see the phone\n     → replug the cable; if that doesn't help, sudo systemctl restart usbmuxd")
                    }
                    .into(),
                );
                fails += 1;
            }
        }
        out.push(ictl_l10n::trf!("   状态：{}", "   State: {}", self.state_describe(g)));
        if let Some(l) = self.devices_line(g) {
            out.push(format!("   {l}"));
        }

        out.push(ictl_l10n::tr!("== 原生控制", "== Native control").into());
        match Box::pin(self.ax_read(g, crate::tools::AX_WAIT)).await {
            Ok(_) => out.push(
                ictl_l10n::tr!(
                    "✅ 无障碍服务可用（读界面、按名字点击；触摸、按键经 HID）",
                    "✅ Accessibility service available (reading the screen and tapping by text; touches and keys through HID)"
                )
                .into(),
            ),
            Err(e) => {
                out.push(ictl_l10n::trf!(
                    "❌ 读不了界面：{e}\n     → 等守护进程准备好（状态见上）；只能控制 iOS 27 及以上",
                    "❌ Can't read the screen: {e}\n     → wait for the daemon to get the phone ready (state above); only iOS 27 and later can be controlled"
                ));
                fails += 1;
            }
        }

        let (lines, failed) = self.instance_lines();
        out.extend(lines);
        fails += failed;

        out.push(ictl_l10n::tr!("== 附加功能", "== Extras").into());
        if self.cfg.notify.any() {
            out.push(ictl_l10n::tr!("✅ 通知已配置", "✅ Notifications configured").into());
        } else {
            out.push(ictl_l10n::tr!("⚠️  没有配置通知  手机离线、需要输密码时不会提醒你", "⚠️  No notifications configured  you won't be alerted when the phone goes offline or a passcode is needed").into());
        }
        let unlock = self.unlock_cfg(g.conn.device().map(|d| d.udid.as_str()));
        if self.cfg.legacy_passcode_file().is_file() {
            out.push(
                ictl_l10n::tr!("⚠️  旧版锁屏密码还没有绑定设备。请确认目标设备的 UDID，再运行 iphone-control passcode set --device <UDID>", "⚠️  The legacy passcode is still unassigned. Confirm the intended device's UDID and run iphone-control passcode set --device <UDID>.")
                    .into(),
            );
        }
        if unlock.disabled_by_failure() {
            out.push(
                ictl_l10n::tr!("❌ 自动解锁已停用(之前输错过或输入中途出错)\n     → 核对密码后 iphone-control unlock-reset", "❌ Auto-unlock is disabled (a wrong passcode or an error while entering it)\n     → check the passcode, then iphone-control unlock-reset").into(),
            );
            fails += 1;
        } else if unlock.enabled() {
            out.push(ictl_l10n::tr!("✅ 自动解锁已启用(这台设备)", "✅ Auto-unlock enabled (this device)").into());
        } else if g.conn.device().is_some() {
            out.push(ictl_l10n::tr!("⚠️  这台设备没设自动解锁密码  锁屏时需要人工解锁(可选:iphone-control passcode set)", "⚠️  No auto-unlock passcode for this device  unlock it by hand when locked (optional: iphone-control passcode set)").into());
        } else {
            out.push(
                ictl_l10n::tr!("⚠️  没接设备,看不了自动解锁", "⚠️  No device connected, can't check auto-unlock")
                    .into(),
            );
        }
        let store = self.cfg.unlock_disabled();
        if store.legacy() {
            out.push(
                ictl_l10n::tr!("⚠️  旧版本停用过自动解锁、没记是哪台设备:还没解除的设备都停用着,逐台核对密码后各运行一次 unlock-reset(别的设备加 --device)", "⚠️  An older version disabled auto-unlock without saying for which device: every device not yet re-enabled stays disabled; check each one's passcode and run unlock-reset for each (--device for another one)").into(),
            );
        } else if !store.settled() {
            out.push(
                ictl_l10n::tr!("⚠️  自动解锁的停用记录没整理好(上次中断或数据目录不可写),所有设备暂时停用;看 daemon.log,修好后重启守护进程", "⚠️  The auto-unlock disabled records aren't in order (cut short last time, or the data directory isn't writable), so every device is disabled for now; see daemon.log and restart the daemon once fixed").into(),
            );
        }
        out.push(host.picture);
        out.extend(format_removed_env_notices(&host.removed_env));
        out.push(String::new());
        out.push(if fails == 0 {
            ictl_l10n::tr!("全部正常", "All good").into()
        } else {
            ictl_l10n::trf!("{fails} 项需要处理", "{fails} item(s) need attention")
        });
        out.join("\n")
    }
}

impl Daemon {
    /// The instances' part (docs/dev/multi-instance-plan.md 5.5), only when there are named ones: the output of a
    /// lone default instance stays as it was
    fn instance_lines(&self) -> (Vec<String>, u32) {
        let (mut out, mut fails) = (Vec::new(), 0);
        let registry = self.cfg.registry_dir();
        let scan: crate::registry::FreshScan = match self.registry.fresh_scan(&registry) {
            Ok(s) => s,
            Err(e) => {
                out.push(ictl_l10n::tr!("== 实例", "== Instances").into());
                out.push(ictl_l10n::trf!(
                    "❌ 读不了实例登记（{}）：{e}",
                    "❌ The instance registry can't be read ({}): {e}",
                    registry.display()
                ));
                return (out, 1);
            }
        };
        if !scan.any() && self.cfg.instance.is_none() {
            return (out, 0);
        }
        out.push(ictl_l10n::tr!("== 实例", "== Instances").into());
        let names: Vec<&str> = scan.registered.iter().map(|r| r.name.as_str()).collect();
        out.push(ictl_l10n::trf!(
            "✅ 这是实例 {}；登记的命名实例：{}",
            "✅ This is the instance {}; named instances registered: {}",
            self.cfg.instance_name(),
            if names.is_empty() { "-".into() } else { names.join(", ") }
        ));
        let mut seen_udid: Vec<(String, &str)> = Vec::new();
        let mut seen_port: Vec<(u16, &str)> = Vec::new();
        for r in &scan.registered {
            let u = r.managed.udid.to_ascii_uppercase();
            if let Some((_, other)) = seen_udid.iter().find(|(x, _)| *x == u) {
                out.push(ictl_l10n::trf!(
                    "❌ 实例 {} 和 {other} 登记了同一台设备 {u}",
                    "❌ The instances {} and {other} have the same device {u}",
                    r.name
                ));
                fails += 1;
            }
            if let Some((_, other)) = seen_port.iter().find(|(p, _)| *p == r.managed.port) {
                out.push(ictl_l10n::trf!(
                    "❌ 实例 {} 和 {other} 登记了同一个端口 {}",
                    "❌ The instances {} and {other} have the same port {}",
                    r.name,
                    r.managed.port
                ));
                fails += 1;
            }
            seen_udid.push((u, &r.name));
            seen_port.push((r.managed.port, &r.name));
        }
        if self.cfg.instance.is_none()
            && let Some(u) = &self.cfg.udid
            && let Some(by) = scan.reserved_by(u)
        {
            out.push(ictl_l10n::trf!(
                "❌ 共用设置里的 IPHONE_UDID={u} 是实例 {by} 的设备\n     → 从 ~/.config/iphone-control/env 删掉它，用 iphone-control select 给默认实例选另一台",
                "❌ IPHONE_UDID={u} in the shared settings is the instance {by}'s device\n     → remove it from ~/.config/iphone-control/env and select another device for the default instance with iphone-control select"
            ));
            fails += 1;
        }
        for p in &scan.pending {
            out.push(ictl_l10n::trf!(
                "⚠️  实例 {} 的添加没做完\n     → iphone-control instance add --resume {} 继续，或 instance remove {} 清掉",
                "⚠️  Adding the instance {} didn't finish\n     → continue with iphone-control instance add --resume {}, or clear it with instance remove {}",
                p.name, p.name, p.name
            ));
        }
        for (udid, r) in crate::adopt::all(&self.cfg.adopt_dir()) {
            if r.cleanup_pending {
                out.push(ictl_l10n::trf!(
                    "⚠️  {udid} 上的后台 WDA（进程 {}）该结束而没结束：下一个控制这台的实例会结束它",
                    "⚠️  The background WDA on {udid} (pid {}) was to be ended and wasn't: the next instance to control the device ends it",
                    r.pid
                ));
            }
        }
        if self.cfg.unlock_disabled().legacy() {
            out.push(
                ictl_l10n::tr!(
                    "⚠️  有旧版本的自动解锁停用记录，不知道是哪台：所有设备都停用\n     → 核对每台的密码后 iphone-control unlock-reset --device <UDID>",
                    "⚠️  There is an older version's auto-unlock disabled record, of no known device: every device is disabled\n     → check each device's passcode, then iphone-control unlock-reset --device <UDID>"
                )
                .into(),
            );
        }
        if !crate::protocol::running_as_root() && std::path::Path::new("/run/iphone-control/ctl.sock").exists() {
            out.push(
                ictl_l10n::tr!(
                    "⚠️  root 的守护进程也在运行：它和本用户的实例会争同一批设备",
                    "⚠️  A daemon of root's is running too: it and this user's instances would compete for the same devices"
                )
                .into(),
            );
        }
        out.push(
            ictl_l10n::tr!(
                "ℹ️  有命名实例时不要降级到 0.3.2：先 instance remove 掉所有命名实例",
                "ℹ️  With named instances don't downgrade to 0.3.2: instance remove every named instance first"
            )
            .into(),
        );
        (out, fails)
    }
}

fn current_probe(g: &Inner, listed: &ictl_device::Endpoint, listed_gen: u64, current_gen: u64) -> bool {
    !g.waiting() && current_gen == listed_gen && g.conn.device().is_some_and(|d| d.is_endpoint(listed))
}

/// What the daemon's own discovery says of a Wi-Fi phone it doesn't reach now
fn discovery_line(udid: &str, report: Option<&ictl_device::discovery::Report>) -> String {
    let Some(r) = report else {
        return ictl_l10n::trf!(
            "⚠️ {udid}：还没开始在局域网里找它，稍后再运行 doctor",
            "⚠️ {udid}: not being looked for on the network yet; run doctor again shortly"
        );
    };
    let address = r.address.map(|a| a.ip().to_string()).unwrap_or_else(|| "-".into());
    let error = r.last_error.as_deref().unwrap_or("-");
    if r.advertised {
        ictl_l10n::trf!(
            "⚠️ {udid}：局域网里能看到它（{address}），但连不上：{error}",
            "⚠️ {udid}: seen on the network ({address}) but unreachable: {error}"
        )
    } else {
        ictl_l10n::trf!(
            "⚠️ {udid}：局域网里没看到它。唤醒手机，确认它和这台电脑在同一子网、Wi-Fi 允许设备互访（企业或访客 Wi-Fi 可能隔离设备）；在容器里运行要用 --network host。上次：{address}，{error}",
            "⚠️ {udid}: not seen on the network. Wake the phone and check that it shares a subnet with this computer and that the Wi-Fi lets devices reach each other (corporate or guest Wi-Fi may isolate them); in a container, use --network host. Last: {address}, {error}"
        )
    }
}

/// [`Daemon::doctor`]'s checks of this machine ([`Daemon::doctor_host`])
pub(crate) struct DoctorHost {
    listed_gen: u64,
    usbmuxd: Result<Vec<ictl_device::Endpoint>, String>,
    /// Listing can succeed without usbmuxd when this daemon finds Wi-Fi phones itself
    usbmuxd_up: bool,
    usb: Option<bool>,
    picture: String,
    removed_env: Vec<&'static crate::protocol::env::RemovedVar>,
}

/// Gentle `doctor` warning lines for removed environment variables that are still set to a non-empty value.
fn format_removed_env_notices(removed: &[&crate::protocol::env::RemovedVar]) -> Vec<String> {
    removed
        .iter()
        .map(|v| {
            ictl_l10n::trf!(
                "⚠️  已移除的配置项 {}（{}），可从 ~/.config/iphone-control/env 或环境中移除，移除后重启守护进程生效",
                "⚠️  Removed setting {} ({}); you can remove it from ~/.config/iphone-control/env or your environment and restart the daemon",
                v.name,
                v.reason()
            )
        })
        .collect()
}

/// 控制台（`iphone-control viewer`）的画面能不能用 H.264：macOS 上本程序直接调 VideoToolbox 编 WDA 的 JPEG，不用
/// ffmpeg，但 iOS 27 起的手机自己的 HEVC 视频要在浏览器解不了 HEVC 时转成 H.264，这得有 ffmpeg（[`mac_picture`]）；
/// 其他系统要有 ffmpeg，Linux 上用显卡编码还要能打开 `/dev/dri/renderD*`（`render` 组）。只看前提，不试编码：
/// 用哪个编码器，`viewer` 启动时会说
async fn viewer_picture() -> String {
    if crate::config::env(crate::protocol::env::VIEWER_CODEC).is_some_and(|v| v.eq_ignore_ascii_case("mjpeg")) {
        return ictl_l10n::tr!(
            "✅ 控制台画面按设置用 MJPEG(IPHONE_CONTROL_VIEWER_CODEC=mjpeg)",
            "✅ Viewer picture uses MJPEG as set (IPHONE_CONTROL_VIEWER_CODEC=mjpeg)"
        )
        .into();
    }
    let mut version = None;
    for p in crate::protocol::ffmpeg_paths() {
        // killed if it doesn't answer in time (the timeout drops it; without this it would run on)
        let run = tokio::process::Command::new(&p)
            .arg("-version")
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output();
        if let Ok(Ok(o)) = tokio::time::timeout(Duration::from_secs(5), run).await
            && o.status.success()
        {
            let line = String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or_default().to_owned();
            version = Some(line.split_whitespace().nth(2).unwrap_or("?").to_owned());
            break;
        }
    }
    if cfg!(target_os = "macos") {
        return mac_picture(version.as_deref());
    }
    let Some(version) = version else {
        return ictl_l10n::trf!(
            "⚠️  没找到 ffmpeg  控制台画面用 MJPEG,流量约为 H.264 的 15 倍,走外网会卡;iOS 27 起画面判稳也会回退较慢的整屏 PNG 轮询(可选:{})",
            "⚠️  ffmpeg not found  the viewer's picture uses MJPEG (about 15x H.264 traffic, stutters over the internet) and iOS 27+ visual settling falls back to slower full-screen PNG polling (optional: {})",
            if cfg!(target_os = "macos") { "brew install ffmpeg" } else { "sudo apt install ffmpeg" }
        );
    };
    if cfg!(target_os = "linux") {
        let nodes: Vec<std::path::PathBuf> = std::fs::read_dir("/dev/dri")
            .map(|d| {
                d.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("renderD")))
                    .collect()
            })
            .unwrap_or_default();
        let usable = nodes.iter().any(|n| std::fs::OpenOptions::new().read(true).write(true).open(n).is_ok());
        if !nodes.is_empty() && !usable {
            return ictl_l10n::trf!(
                "⚠️  ffmpeg {version} 在,但打不开显卡({}),控制台画面只能用 CPU 编码
     → sudo usermod -aG render $USER,重新登录后生效",
                "⚠️  ffmpeg {version} is there, but the GPU ({}) can't be opened, so the viewer's picture is encoded on the CPU
     → sudo usermod -aG render $USER, then log in again",
                nodes[0].display()
            );
        }
    }
    ictl_l10n::trf!(
        "✅ 控制台画面可用 H.264(ffmpeg {version};用哪个编码器,运行 viewer 时显示)",
        "✅ The viewer's picture can use H.264 (ffmpeg {version}; the encoder is shown when viewer starts)"
    )
}

/// [`viewer_picture`] on macOS, given ffmpeg's version if there is one. WDA's picture is H.264 without ffmpeg; the
/// phone's own HEVC (iOS 27 and later) is shown as it is where the browser decodes HEVC, and transcoded by ffmpeg
/// where it doesn't: without ffmpeg such a page gets no picture (the control page's `/video` refuses, 404)
fn mac_picture(ffmpeg: Option<&str>) -> String {
    match ffmpeg {
        Some(version) => ictl_l10n::trf!(
            "✅ 控制台画面用 H.264(VideoToolbox,本程序直接调用);浏览器解不了手机的 HEVC 视频(iOS 27 起)时由 ffmpeg {version} 转成 H.264",
            "✅ The viewer's picture uses H.264 (VideoToolbox, called directly); ffmpeg {version} turns the phone's HEVC video (iOS 27 and later) into H.264 for a browser that can't decode HEVC"
        ),
        None => ictl_l10n::tr!(
            "✅ 控制台画面用 H.264(VideoToolbox,本程序直接调用,WDA 的画面不需要 ffmpeg)
   iOS 27 起画面是手机自己的 HEVC 视频:浏览器解不了 HEVC 时要 ffmpeg 转成 H.264,没找到 ffmpeg 就没有画面,画面判稳也会回退整屏 PNG 轮询(可选:brew install ffmpeg)",
            "✅ The viewer's picture uses H.264 (VideoToolbox, called directly, no ffmpeg needed for WDA's picture)
   From iOS 27 the picture is the phone's own HEVC video: a browser that can't decode HEVC needs ffmpeg to turn it into H.264 (without it, no picture) and visual settling falls back to PNG polling (optional: brew install ffmpeg)"
        )
        .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_the_current_generation_can_use_the_active_identity_session() {
        use ictl_device::{Device, Endpoint, Link};
        let daemon = crate::core::tests::test_daemon("doctor-probe-generation");
        let mut g = daemon.inner.lock().await;
        let ep = Endpoint {
            udid: "PHONE".into(),
            device_id: 5,
            link: Link::Wifi,
            network_address: Some("[::1]:0".parse().unwrap()),
        };
        g.conn.set_device_for_test(Some(Device::from_endpoint(&ep)));
        let listed_gen = daemon.gate.generation();
        assert!(current_probe(&g, &ep, listed_gen, daemon.gate.generation()));
        let old = Endpoint { network_address: Some("[::2]:0".parse().unwrap()), ..ep.clone() };
        assert!(!current_probe(&g, &old, listed_gen, daemon.gate.generation()));
        daemon.gate.advance_attachment_for_test(); // A new session happens to reuse the same address and mux ID.
        assert!(!current_probe(&g, &ep, listed_gen, daemon.gate.generation()));
    }

    /// On a Mac without ffmpeg, doctor no longer says H.264 needs none: the phone's HEVC (iOS 27) does, for a browser
    /// that can't decode HEVC
    #[test]
    fn a_mac_without_ffmpeg_is_told_hevc_needs_it() {
        for lang in [ictl_l10n::Lang::Zh, ictl_l10n::Lang::En] {
            ictl_l10n::with_lang(lang, || {
                let without = mac_picture(None);
                assert!(without.contains("HEVC") && without.contains("brew install ffmpeg"), "{without}");
                let with = mac_picture(Some("8.0"));
                assert!(with.contains("ffmpeg 8.0") && with.contains("HEVC"), "{with}");
                assert!(!with.contains("brew install"), "{with}");
            });
        }
    }

    #[test]
    fn doctor_warns_about_removed_env_vars_in_both_languages() {
        assert!(format_removed_env_notices(&[]).is_empty());
        let first = &crate::protocol::env::REMOVED[0];
        ictl_l10n::with_lang(ictl_l10n::Lang::Zh, || {
            let lines = format_removed_env_notices(&[first]);
            assert_eq!(lines.len(), 1);
            assert!(lines[0].starts_with("⚠️") && lines[0].contains(first.name) && lines[0].contains(first.reason_zh));
        });
        ictl_l10n::with_lang(ictl_l10n::Lang::En, || {
            let lines = format_removed_env_notices(&[first]);
            assert_eq!(lines.len(), 1);
            assert!(lines[0].starts_with("⚠️") && lines[0].contains(first.name) && lines[0].contains(first.reason_en));
        });
    }
}
