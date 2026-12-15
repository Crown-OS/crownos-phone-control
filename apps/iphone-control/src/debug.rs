//! `iphone-control debug …`：真机诊断（`--features debug-cmds` 才编译）。直接调用设备层，
//! 不经守护进程。`hid` 会开屏幕媒体流，和守护进程同时跑会互相干扰：
//! 先停掉守护进程。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clap::{Args, Subcommand};
use ictl_device::{Button, Device, ScreenSize};

mod wifi;

#[derive(Args)]
pub struct DebugArgs {
    /// 屏幕点尺寸（HID 坐标换算用；默认是 iPhone 15 Pro Max，别的机型按 `iphone-control status` 里的屏幕尺寸传）
    #[arg(long, default_value_t = 430.0)]
    width: f64,
    #[arg(long, default_value_t = 932.0)]
    height: f64,
    #[command(subcommand)]
    check: Check,
}

#[derive(Subcommand)]
enum Check {
    /// Inspect usbmuxd endpoints or probe a paired device's selected transport (stop the daemon before a probe).
    Wifi(wifi::WifiProbe),
    /// 1. 开发者镜像：已挂载就报告版本；否则用 restore_dir（从 Xcode 提取的文件）个性化 + TSS 并挂载
    Ddi { restore_dir: PathBuf },
    /// 2. HID：媒体流 + universalhidservice tap，再按 Home（以截图对比为准，调用成功不代表生效）
    Hid { x: f64, y: f64 },
    /// 2a. HID 键盘：逐键输入美式键盘按得出来的文字（先在手机上点中一个输入框，以截图为准）
    Type { text: String },
    /// 2b. HID 粘贴：存下剪贴板、写入文字、按 Cmd-V，等一会再还原剪贴板（先在手机上点中一个输入框；
    /// 手机会弹「允许粘贴」，要在还原之前点掉，以截图为准）
    Paste {
        text: String,
        /// 按完 Cmd-V 后等几秒还原剪贴板
        #[arg(long, default_value_t = 30)]
        restore_after: u64,
    },
    /// 2c. 读界面（remoteAXService）：打印用时、元素和 SpringBoard 盖在上面的东西，
    /// 把转成的元素树 XML 存到 `out`（含屏幕文字，用完删）。`watch` 秒内每次推送都再读一次
    AxScreen {
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value_t = 0)]
        watch: u64,
        /// 每秒重新读一次（走一遍树），不等推送
        #[arg(long)]
        dump: bool,
    },
    /// 3. 截图：screencaptureservice PNG
    Screenshot { out: PathBuf },
    /// 3a. 截屏服务认哪些格式名（`requestedFormat`）：逐个试，打印大小、用时和文件头，或手机的报错
    ShotFormats { formats: Vec<String> },
    /// 4. 隧道稳定性：同一条隧道持续截图 N 分钟
    Soak {
        #[arg(long, default_value_t = 30)]
        minutes: u64,
    },
}

fn claim_debug_device(data_dir: &Path, udid: &str) -> anyhow::Result<ictl_daemon::lease::Lease> {
    // the device's lease for as long as this runs: not while a daemon (of any instance) controls it
    // (docs/dev/multi-instance-plan.md 4.5)
    match ictl_daemon::lease::try_claim(
        &crate::client::devices_dir(data_dir),
        udid,
        ictl_daemon::lease::Holder::probe("debug"),
    )? {
        ictl_daemon::lease::Claim::Got(l) => Ok(l),
        ictl_daemon::lease::Claim::Held(h) => anyhow::bail!(
            "{}",
            ictl_l10n::trf!(
                "{} 正被 {} 使用：先停掉它（debug 会和它争 HID）",
                "{} is in use by {}: stop it first (debug would compete with it for HID)",
                udid,
                h.map(|h| h.by).unwrap_or_else(|| "?".into())
            )
        ),
    }
}

pub async fn run(data_dir: &Path, udid: Option<&str>, args: DebugArgs) -> anyhow::Result<()> {
    let screen = ScreenSize { width: args.width, height: args.height };
    if let Check::Wifi(probe) = args.check {
        return wifi::run(data_dir, probe, screen, udid).await;
    }
    let device = Device::find(udid).await?;
    let _lease = claim_debug_device(data_dir, &device.udid)?;
    let info = device.info().await?;
    println!("{}", ictl_l10n::trf!("手机 {} iOS {}", "Phone {} iOS {}", info.product_type, info.product_version));
    match args.check {
        Check::Wifi(_) => unreachable!("handled before the USB-only checks"),
        Check::Ddi { restore_dir } => {
            let mut t = device.open_tunnel().await?;
            let mounted = t.ddi_mounted().await?;
            match mounted {
                Some(v) => println!(
                    "{}",
                    ictl_l10n::trf!(
                        "开发者镜像已挂载 {v}（要测挂载流程，先在手机重启后的未挂载状态下运行）",
                        "Developer disk image already mounted {v} (to test mounting, run it after a phone reboot while it is unmounted)"
                    )
                ),
                None => {
                    let t0 = Instant::now();
                    let dir = ictl_device::ddi::require_complete(&restore_dir, &ictl_device::ddi::FILES)?;
                    let v = t.mount_ddi(&dir).await?;
                    println!(
                        "{}",
                        ictl_l10n::trf!(
                            "挂载成功 {v}，耗时 {:.1}s",
                            "Mounted {v} in {:.1}s",
                            t0.elapsed().as_secs_f64()
                        )
                    );
                }
            }
            t.close().await;
            let t = device.open_tunnel().await?;
            println!("universalhidservice: {}", t.has_service("com.apple.coredevice.hid.universalhidservice"));
        }
        Check::Hid { x, y } => {
            let mut t = device.open_tunnel().await?;
            let r = async {
                let hid = t.hid(screen, ictl_device::FULL_BITRATE).await?;
                hid.tap(x, y).await?;
                println!(
                    "{}",
                    ictl_l10n::trf!("已点 ({x},{y})，3 秒后按 Home", "Tapped ({x},{y}), pressing Home in 3 seconds")
                );
                tokio::time::sleep(Duration::from_secs(3)).await;
                hid.press(Button::Home).await
            }
            .await;
            // 停掉屏幕媒体流，否则手机端一直挂着
            t.close().await;
            r?;
            println!(
                "{}",
                ictl_l10n::tr!(
                    "完成：请以截图/肉眼确认是否真的生效",
                    "Done: confirm with a screenshot or by eye that it really worked"
                )
            );
        }
        Check::Type { text } => {
            let mut t = device.open_tunnel().await?;
            let r = async {
                let hid = t.hid(screen, ictl_device::FULL_BITRATE).await?;
                hid.type_ascii(&text).await
            }
            .await;
            t.close().await;
            r?;
            println!("{}", ictl_l10n::tr!("已发出按键", "Keys sent"));
        }
        Check::Paste { text, restore_after } => {
            let mut t = device.open_tunnel().await?;
            let r = async {
                t.hid(screen, ictl_device::FULL_BITRATE).await?;
                let pending = t.paste_text(&text).await?;
                println!(
                    "{}",
                    ictl_l10n::trf!(
                        "已按 Cmd-V：在手机上点「允许粘贴」，{restore_after} 秒后还原剪贴板",
                        "Cmd-V pressed: tap “Allow Paste” on the phone; the pasteboard is restored in {restore_after} s"
                    )
                );
                tokio::time::sleep(Duration::from_secs(restore_after)).await;
                Ok::<_, ictl_device::DeviceError>(match pending {
                    Some(p) => format!("{:?}", t.restore_pasteboard(p).await),
                    None => {
                        ictl_l10n::tr!("原来的剪贴板没存下，不还原", "The old pasteboard wasn't saved; not restored")
                            .into()
                    }
                })
            }
            .await;
            t.close().await;
            println!("{}", r?);
        }
        Check::AxScreen { out, watch, dump } => {
            let mut t = device.open_tunnel().await?;
            let r = async {
                let t0 = Instant::now();
                t.ax().await?;
                println!("connected in {:.2}s", t0.elapsed().as_secs_f64());
                let mut after: Option<Instant> = None;
                let end = Instant::now() + Duration::from_secs(watch);
                loop {
                    let s = match after {
                        Some(_) if dump => {
                            tokio::time::sleep(Duration::from_secs(1)).await;
                            let asked = Instant::now();
                            let s = t.ax_screen(Duration::from_secs(5), true).await?;
                            println!("  read in {:.0} ms", asked.elapsed().as_secs_f64() * 1000.0);
                            s
                        }
                        Some(at) => {
                            let left = end.saturating_duration_since(Instant::now()).max(Duration::from_secs(1));
                            if t.ax().await?.wait_push(at, left).await.is_none() {
                                break;
                            }
                            t.ax_screen(Duration::from_secs(5), true).await?
                        }
                        None => t.ax_screen(Duration::from_secs(5), true).await?,
                    };
                    let xml = ictl_ax::node::to_node(
                        &s.app,
                        &s.overlays,
                        args.width,
                        args.height,
                        &Default::default(),
                        s.springboard_front,
                    )
                    .to_xml();
                    let labelled: Vec<&str> =
                        s.app.iter().filter(|e| !e.label.is_empty()).map(|e| e.label.as_str()).take(6).collect();
                    println!(
                        "{:7.2}s app pid {} with {} elements ({} typed), {} over it: {} | {}",
                        t0.elapsed().as_secs_f64(),
                        s.app_pid,
                        s.app.len(),
                        s.app.iter().filter(|e| e.xc_type > 0).count(),
                        s.overlays.len(),
                        labelled.join(" / "),
                        s.overlays
                            .iter()
                            .filter(|e| !e.label.is_empty())
                            .map(|e| e.label.as_str())
                            .take(6)
                            .collect::<Vec<_>>()
                            .join(" / "),
                    );
                    if let Some(p) = &out {
                        std::fs::write(p, &xml)?;
                    }
                    if Instant::now() >= end {
                        break;
                    }
                    after = Some(s.at);
                }
                Ok::<_, anyhow::Error>(())
            }
            .await;
            t.close().await;
            r?;
        }
        Check::ShotFormats { formats } => {
            let mut t = device.open_tunnel().await?;
            for i in 0..3 {
                let t0 = Instant::now();
                let png = t.screenshot_png().await?;
                println!(
                    "png #{i} (kept connection after the first): {} bytes in {:.2}s",
                    png.len(),
                    t0.elapsed().as_secs_f64()
                );
            }
            for f in formats {
                let t0 = Instant::now();
                match t.screenshot_as(&f).await {
                    Ok(b) => println!(
                        "{f}: {} bytes in {:.2}s, starts {:02x?}",
                        b.len(),
                        t0.elapsed().as_secs_f64(),
                        &b[..b.len().min(4)]
                    ),
                    Err(e) => println!("{f}: {}", e.to_string().chars().take(200).collect::<String>()),
                }
            }
            t.close().await;
        }
        Check::Screenshot { out } => {
            let mut t = device.open_tunnel().await?;
            let t0 = Instant::now();
            let png = t.screenshot_png().await?;
            std::fs::write(&out, &png)?;
            println!(
                "{}",
                ictl_l10n::trf!(
                    "{} 字节，耗时 {:.2}s → {}",
                    "{} bytes in {:.2}s → {}",
                    png.len(),
                    t0.elapsed().as_secs_f64(),
                    out.display()
                )
            );
        }
        Check::Soak { minutes } => {
            let mut t = device.open_tunnel().await?;
            let end = Instant::now() + Duration::from_secs(minutes * 60);
            let (mut n, mut bytes, mut worst, mut fails) = (0u64, 0usize, 0f64, 0u64);
            while Instant::now() < end {
                let t0 = Instant::now();
                match t.screenshot_png().await {
                    Ok(p) => {
                        n += 1;
                        bytes += p.len();
                        worst = worst.max(t0.elapsed().as_secs_f64());
                    }
                    Err(e) => {
                        fails += 1;
                        eprintln!(
                            "{}",
                            ictl_l10n::trf!("截图失败：{e}，重建隧道", "Screenshot failed: {e}, reopening the tunnel")
                        );
                        t = device.open_tunnel().await?;
                    }
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            println!(
                "{}",
                ictl_l10n::trf!(
                    "{n} 次成功、{fails} 次失败，共 {:.1} MB，最慢 {worst:.2}s",
                    "{n} succeeded, {fails} failed, {:.1} MB total, slowest {worst:.2}s",
                    bytes as f64 / 1e6
                )
            );
        }
    }
    Ok(())
}
