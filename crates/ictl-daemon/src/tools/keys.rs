//! The hardware buttons: Home (WDA or HID, whichever works on the device) and locking the screen

use super::*;

impl Daemon {
    /// `watched`: someone watches the screen ([`ictl_protocol::WATCHED`]), so Home is pressed without first looking for
    /// an alert in the way; only when it didn't get to the home screen ([`press_home`])
    pub(crate) async fn press_button(
        &self,
        g: &mut Inner,
        button: &str,
        watched: bool,
    ) -> crate::error::Result<(String, bool)> {
        let hid_button = Button::parse(button).ok_or(ictl_l10n::tr!(
            "button 只能是 home / volume_up / volume_down / lock",
            "button must be home / volume_up / volume_down / lock"
        ))?;
        if hid_button == Button::Lock {
            return self.lock_screen(g).await.map(|t| (t, false));
        }
        self.ensure_unlocked(g).await?;
        let fallback = match self.route(g) {
            Route::Native => After::Native,
            Route::Hid => After::Hid,
            Route::Unavailable => After::None,
        };
        match fallback {
            After::Native if hid_button == Button::Home => return Box::pin(self.native_home(g, watched)).await,
            After::Native | After::Hid => {}
            After::None => return Err(not_ready(&g.conn.state, g.conn.info.as_ref()).into()),
        }
        self.hid_do(g, |h| Box::pin(h.press(hid_button))).await?;
        Ok((ictl_l10n::trf!("已按 {button}", "Pressed {button}"), false))
    }

    pub(super) async fn lock_screen(&self, g: &mut Inner) -> crate::error::Result<String> {
        match self.route(g) {
            Route::Native | Route::Hid => {}
            Route::Unavailable => return Err(not_ready(&g.conn.state, g.conn.info.as_ref()).into()),
        }
        run_hid_lock(&mut DaemonHidLockOps { daemon: self, g }, LOCK_WAIT, HID_LOCK_POLL).await?;
        self.locked_now(g)
    }

    pub(super) fn locked_now(&self, g: &mut Inner) -> crate::error::Result<String> {
        g.dev.last_lock = Some(Instant::now());
        g.cache.unlocked_at = None;
        Ok(ictl_l10n::tr!("已锁屏", "Locked").into())
    }
}

/// Poll interval while verifying lockdown's `PasswordProtected` after pressing Lock via HID.
const HID_LOCK_POLL: Duration = Duration::from_millis(200);

/// Injectable operations for [`run_hid_lock`] so the HID lock-and-verify path is unit-testable directly.
trait HidLockOps {
    fn now(&self) -> Instant;
    fn is_locked(&mut self) -> impl std::future::Future<Output = crate::error::Result<bool>>;
    fn press_lock(&mut self) -> impl std::future::Future<Output = crate::error::Result<()>>;
    fn sleep(&mut self, dur: Duration) -> impl std::future::Future<Output = ()>;
}

struct DaemonHidLockOps<'a> {
    daemon: &'a Daemon,
    g: &'a mut Inner,
}

impl HidLockOps for DaemonHidLockOps<'_> {
    fn now(&self) -> Instant {
        Instant::now()
    }

    async fn is_locked(&mut self) -> crate::error::Result<bool> {
        self.daemon.native_locked(self.g).await
    }

    async fn press_lock(&mut self) -> crate::error::Result<()> {
        self.daemon.hid_do(self.g, |h| Box::pin(h.press(Button::Lock))).await
    }

    async fn sleep(&mut self, dur: Duration) {
        tokio::time::sleep(dur).await;
    }
}

/// Locks via CoreDevice HID and verifies lockdown's `PasswordProtected` up to `wait`.
///
/// Checks lock state before pressing (so an already-dark screen is never woken), presses Lock once,
/// and polls `is_locked` until confirmed or `wait` expires. Never blindly presses Lock a second time:
/// on a phone with no passcode or a delayed passcode timeout, `PasswordProtected` stays `false` even
/// when the screen actually turned off, and a second press would wake it back up.
async fn run_hid_lock<Ops: HidLockOps>(ops: &mut Ops, wait: Duration, poll: Duration) -> crate::error::Result<()> {
    // 已经锁着就不按：熄屏时再按电源键会把屏幕点亮
    if ops.is_locked().await.unwrap_or(false) {
        return Ok(());
    }
    ops.press_lock().await?;
    let deadline = ops.now() + wait;
    loop {
        let last_err = match ops.is_locked().await {
            Ok(true) => return Ok(()),
            Ok(false) => None,
            Err(e) => {
                tracing::debug!("checking lock state after HID power key failed: {e}");
                Some(e)
            }
        };
        let now = ops.now();
        if now >= deadline {
            if let Some(e) = last_err {
                tracing::info!(
                    "{}",
                    ictl_l10n::log_trf!(
                        "经 HID 按电源键后无法确认是否已锁屏：{e}",
                        "Pressed the power key via HID, but couldn't verify whether the phone locked: {e}"
                    )
                );
                return Err(ictl_l10n::trf!(
                    "经 HID 按电源键后无法确认是否已锁屏：{e}",
                    "Pressed the power key via HID, but couldn't verify whether the phone locked: {e}"
                )
                .into());
            }
            let secs = wait.as_secs();
            tracing::info!(
                "{}",
                ictl_l10n::log_trf!(
                    "经 HID 按电源键后 {secs} 秒还没确认锁屏",
                    "Still not confirmed locked {secs} s after pressing the power key via HID"
                )
            );
            return Err(ictl_l10n::trf!(
                "经 HID 按电源键后 {secs} 秒还没确认锁屏（若手机未设锁屏密码或启用了延迟锁定，系统不会报锁屏状态；先截图看看屏幕现在的样子）",
                "Still not confirmed locked {secs} s after pressing the power key via HID (if this phone has no passcode or a delayed passcode timeout, iOS won't report it as locked; take a screenshot to see the screen as it is now)"
            )
            .into());
        }
        ops.sleep(poll.min(deadline - now)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeHidLockOps {
        now: Instant,
        checks: std::collections::VecDeque<crate::error::Result<bool>>,
        default_locked: bool,
        press_err: Option<&'static str>,
        press_calls: usize,
        check_calls: usize,
        sleeps: Vec<Duration>,
    }

    impl FakeHidLockOps {
        fn new(checks: impl IntoIterator<Item = crate::error::Result<bool>>) -> Self {
            Self {
                now: Instant::now(),
                checks: checks.into_iter().collect(),
                default_locked: false,
                press_err: None,
                press_calls: 0,
                check_calls: 0,
                sleeps: Vec::new(),
            }
        }
    }

    impl HidLockOps for FakeHidLockOps {
        fn now(&self) -> Instant {
            self.now
        }

        async fn is_locked(&mut self) -> crate::error::Result<bool> {
            self.check_calls += 1;
            self.checks.pop_front().unwrap_or(Ok(self.default_locked))
        }

        async fn press_lock(&mut self) -> crate::error::Result<()> {
            self.press_calls += 1;
            if let Some(msg) = self.press_err {
                return Err(msg.into());
            }
            Ok(())
        }

        async fn sleep(&mut self, dur: Duration) {
            assert!(!dur.is_zero(), "run_hid_lock must not spin on zero sleep");
            assert!(self.sleeps.len() < 20, "run_hid_lock exceeded expected sleep count");
            self.sleeps.push(dur);
            self.now += dur;
        }
    }

    #[tokio::test]
    async fn hid_lock_skips_press_when_already_locked() {
        let mut ops = FakeHidLockOps::new([Ok(true)]);
        run_hid_lock(&mut ops, Duration::from_secs(3), Duration::from_millis(200)).await.unwrap();
        assert_eq!(ops.press_calls, 0);
        assert_eq!(ops.check_calls, 1);
        assert!(ops.sleeps.is_empty());
    }

    #[tokio::test]
    async fn hid_lock_confirms_immediately_and_after_polling_with_transient_errors() {
        // Immediate lock confirmation right after press -> 0 sleeps
        let mut ops = FakeHidLockOps::new([Ok(false), Ok(true)]);
        run_hid_lock(&mut ops, Duration::from_secs(3), Duration::from_millis(200)).await.unwrap();
        assert_eq!(ops.press_calls, 1);
        assert_eq!(ops.check_calls, 2);
        assert!(ops.sleeps.is_empty());

        // Pre-check error still proceeds; post-press false -> Err -> false -> true succeeds within budget
        let mut ops = FakeHidLockOps::new([
            Err("precheck transient".into()),
            Ok(false),
            Err("poll transient".into()),
            Ok(false),
            Ok(true),
        ]);
        run_hid_lock(&mut ops, Duration::from_secs(3), Duration::from_millis(200)).await.unwrap();
        assert_eq!(ops.press_calls, 1);
        assert_eq!(ops.check_calls, 5);
        assert_eq!(ops.sleeps, vec![Duration::from_millis(200); 3]);
    }

    #[tokio::test]
    async fn hid_lock_timeout_errors_without_second_press_and_caps_final_sleep() {
        // Transient Err followed by explicit false must clear last_err and produce the unlocked-timeout message.
        let mut ops = FakeHidLockOps::new([Ok(false), Err("transient".into()), Ok(false), Ok(false), Ok(false)]);
        let err = run_hid_lock(&mut ops, Duration::from_millis(500), Duration::from_millis(200)).await.unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("还没确认锁屏") || msg.contains("Still not confirmed locked"),
            "unexpected timeout error: {msg}"
        );
        assert!(!msg.contains("transient"), "stale error must be cleared by later Ok(false): {msg}");
        assert_eq!(ops.press_calls, 1, "must never blindly press Lock twice");
        assert_eq!(
            ops.sleeps,
            vec![Duration::from_millis(200), Duration::from_millis(200), Duration::from_millis(100)]
        );
    }

    #[tokio::test]
    async fn hid_lock_persistent_check_error_reports_verification_failure() {
        let mut ops = FakeHidLockOps::new([
            Ok(false),
            Err("lockdown disconnected".into()),
            Err("lockdown disconnected".into()),
            Err("lockdown disconnected".into()),
        ]);
        let err = run_hid_lock(&mut ops, Duration::from_millis(400), Duration::from_millis(200)).await.unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("lockdown disconnected"), "expected verification error cause, got: {msg}");
        assert_eq!(ops.press_calls, 1);
        assert_eq!(ops.sleeps, vec![Duration::from_millis(200), Duration::from_millis(200)]);
    }

    #[tokio::test]
    async fn hid_lock_propagates_press_error_without_polling() {
        let mut ops = FakeHidLockOps::new([Ok(false)]);
        ops.press_err = Some("hid stream failed");
        let err = run_hid_lock(&mut ops, Duration::from_secs(3), Duration::from_millis(200)).await.unwrap_err();
        assert!(err.to_string().contains("hid stream failed"));
        assert_eq!(ops.press_calls, 1);
        assert_eq!(ops.check_calls, 1, "must not poll is_locked after press_lock fails");
        assert!(ops.sleeps.is_empty());
    }
}
