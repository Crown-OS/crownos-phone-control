//! Interactive Apple ID sign-in, device passcode management, and TTY input helpers.

use std::io::Write;
use std::path::Path;

use anyhow::bail;

use crate::PasscodeAction;
use crate::client::target_device;

pub(crate) fn read_line(prompt: &str) -> anyhow::Result<String> {
    print!("{prompt}");
    std::io::stdout().flush()?;
    // Do not use Stdin's global BufReader here: it can read ahead into the
    // next menu's pasted answer, which the raw terminal reader cannot see.
    use std::io::Read;
    use std::os::fd::AsFd;
    let mut input = std::fs::File::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    let mut bytes = Vec::new();
    let mut byte = [0];
    let mut overflow = false;
    loop {
        match input.read(&mut byte) {
            Ok(0) => break,
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) => {
                if bytes.len() < 4096 {
                    bytes.push(byte[0]);
                } else {
                    overflow = true;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        }
    }
    anyhow::ensure!(!overflow, "{}", ictl_l10n::tr!("输入超过 4096 字节", "Input exceeds 4096 bytes"));
    if byte[0] != b'\n' {
        bail!(
            "{}",
            ictl_l10n::tr!(
                "读不到输入（标准输入已关闭）：在终端里运行",
                "Can't read input (stdin is closed): run it in a terminal"
            )
        );
    }
    Ok(String::from_utf8(bytes)?.trim().to_owned())
}

/// RAII guard restoring terminal echo even if reading fails or panics.
struct EchoGuard<F: FnMut()>(Option<F>);

impl<F: FnMut()> Drop for EchoGuard<F> {
    fn drop(&mut self) {
        if let Some(mut restore) = self.0.take() {
            restore();
        }
    }
}

fn read_secret_with<S, R>(mut set_echo: S, read: R) -> anyhow::Result<String>
where
    S: FnMut(&str) -> bool,
    R: FnOnce() -> anyhow::Result<String>,
{
    let echo_off = set_echo("-echo");
    let _guard = echo_off.then(|| {
        EchoGuard(Some(move || {
            let _ = set_echo("echo");
        }))
    });
    read()
}

/// 不回显地读一行（用 stty 关回显，不引入额外依赖；RAII 守卫确保异常/panic 时也能恢复终端回显）
pub(crate) fn read_secret(prompt: &str) -> anyhow::Result<String> {
    let stty = |arg: &str| {
        std::process::Command::new("stty")
            .arg(arg)
            .stdin(
                std::fs::File::open("/dev/tty").map(std::process::Stdio::from).unwrap_or(std::process::Stdio::null()),
            )
            .status()
            .is_ok_and(|s| s.success())
    };
    read_secret_with(
        |arg| {
            let ok = stty(arg);
            if arg == "echo" {
                println!();
            }
            ok
        },
        || read_line(prompt),
    )
}

pub(crate) async fn passcode(data_dir: &Path, socket: &Path, action: PasscodeAction) -> anyhow::Result<()> {
    let cfg = ictl_daemon::Config::from_env(data_dir);
    match action {
        PasscodeAction::Clear { all: true, .. } => {
            cfg.clear_all_passcodes()?;
            println!(
                "{}",
                ictl_l10n::tr!(
                    "已删除所有设备的锁屏密码，自动解锁关闭。",
                    "Deleted the passcodes of all devices, auto-unlock is off."
                )
            );
        }
        PasscodeAction::Clear { device, .. } => {
            let d = target_device(socket, data_dir, device.as_deref()).await?;
            cfg.clear_passcode(&d.udid)?;
            println!(
                "{}",
                ictl_l10n::trf!(
                    "已删除 {} 的锁屏密码，这台的自动解锁关闭。",
                    "Deleted the passcode of {}, auto-unlock is off for it.",
                    ictl_daemon::core::device_label(&d)
                )
            );
        }
        PasscodeAction::Set { device } => {
            let d = target_device(socket, data_dir, device.as_deref()).await?;
            println!("{}", ictl_l10n::trf!("设备：{}", "Device: {}", ictl_daemon::core::device_label(&d)));
            println!(
                "{}",
                ictl_l10n::tr!(
                    "自动解锁：锁屏后，MCP 操作前会用这个密码解锁手机。",
                    "Auto-unlock: when the phone is locked, MCP actions use this passcode to unlock it first."
                )
            );
            println!(
                "{}",
                ictl_l10n::tr!(
                    "风险：能登录这台机器、或能调用这个 MCP 的人，都能解锁你的手机。",
                    "Risk: anyone who can log in to this machine or call this MCP server can unlock your phone."
                )
            );
            println!(
                "{}",
                ictl_l10n::tr!(
                    "保护：每按一位都核对；整串输完仍锁着就停用自动解锁并推送通知，不会累计输错。只支持纯数字。",
                    "Safeguards: every digit is checked; if the phone is still locked after the whole passcode, auto-unlock is disabled and a notification is sent, so wrong attempts don't pile up. Numeric passcodes only."
                )
            );
            let p = read_secret(ictl_l10n::tr!("锁屏密码(输入不显示): ", "Passcode (hidden): "))?;
            if p.len() < 4 || !p.bytes().all(|b| b.is_ascii_digit()) {
                bail!(
                    "{}",
                    ictl_l10n::tr!(
                        "只支持 4 位以上的纯数字密码",
                        "Only numeric passcodes with 4 or more digits are supported"
                    )
                );
            }
            cfg.write_passcode(&d.udid, &p)?;
            println!(
                "{}",
                ictl_l10n::tr!(
                    "已保存（只用于这台设备）。别忘了在手机上把「自动锁定」从「永不」改回较短时间。",
                    "Saved (for this device only). Remember to set Auto-Lock on the phone back from “Never” to a shorter time."
                )
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn read_secret_restores_echo_on_ok_err_and_panic_and_skips_when_disable_failed() {
        // 1. Normal return restores echo.
        let ops = RefCell::new(Vec::new());
        let got = read_secret_with(
            |arg| {
                ops.borrow_mut().push(arg.to_owned());
                true
            },
            || Ok("secret".into()),
        )
        .unwrap();
        assert_eq!(got, "secret");
        assert_eq!(*ops.borrow(), ["-echo", "echo"]);

        // 2. Error return restores echo.
        let ops = RefCell::new(Vec::new());
        assert!(
            read_secret_with(
                |arg| {
                    ops.borrow_mut().push(arg.to_owned());
                    true
                },
                || anyhow::bail!("eof"),
            )
            .is_err()
        );
        assert_eq!(*ops.borrow(), ["-echo", "echo"]);

        // 3. Panic inside read still restores echo via RAII Drop.
        let ops = RefCell::new(Vec::new());
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = read_secret_with(
                |arg| {
                    ops.borrow_mut().push(arg.to_owned());
                    true
                },
                || -> anyhow::Result<String> { panic!("boom") },
            );
        }));
        assert!(panicked.is_err());
        assert_eq!(*ops.borrow(), ["-echo", "echo"]);

        // 4. If disabling echo failed (no tty), guard does not run `stty echo`.
        let ops = RefCell::new(Vec::new());
        let got = read_secret_with(
            |arg| {
                ops.borrow_mut().push(arg.to_owned());
                false
            },
            || Ok("plain".into()),
        )
        .unwrap();
        assert_eq!(got, "plain");
        assert_eq!(*ops.borrow(), ["-echo"]);
    }
}
