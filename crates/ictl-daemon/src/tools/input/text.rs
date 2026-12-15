//! Typing, text replacement, HID clipboard paste fallback, and field readback verification.

use super::super::*;

impl Daemon {
    pub(crate) async fn type_text(
        &self,
        g: &mut Inner,
        text: &str,
        submit: bool,
        field_verified: &mut Option<bool>,
    ) -> crate::error::Result<String> {
        self.ensure_unlocked(g).await.map_err(Error::preflight)?;
        let n = text.chars().count();
        *field_verified = (!text.is_empty()).then_some(false);
        let fallback = match self.route(g) {
            Route::Native => After::Native,
            Route::Hid => After::Hid,
            Route::Unavailable => After::None,
        };
        match fallback {
            After::Native => return Box::pin(self.native_type(g, text, submit, field_verified)).await,
            After::None => {
                return Err(Error::action(
                    Delivery::NotSent,
                    FailureStage::Connect,
                    not_ready(&g.conn.state, g.conn.info.as_ref()),
                ));
            }
            After::Hid => {}
        }
        let payload = if submit { format!("{text}\n") } else { text.to_owned() };
        // 美式键盘按得出来的直接按键，不动剪贴板
        if payload.chars().all(|c| ascii_to_usage(c).is_some()) {
            self.hid_do(g, move |h| Box::pin(async move { h.type_ascii(&payload).await })).await?;
            return Ok(ictl_l10n::trf!("已输入 {n} 个字符(经 HID)", "Typed {n} characters (via HID)"));
        }
        self.hid_paste(g, text, submit).await
    }

    /// Replaces the text of the focused field (`replace: true`; empty `text` empties it), and presses Return only once
    /// the field reads back as exactly `text`: through WDA ([`wda_replace`]), or natively ([`Daemon::native_replace`])
    pub(crate) async fn replace_text(
        &self,
        g: &mut Inner,
        text: &str,
        submit: bool,
    ) -> crate::error::Result<(String, Delivery)> {
        self.ensure_unlocked(g).await.map_err(Error::preflight)?;
        match self.route(g) {
            Route::Native => {}
            // no HID way: the field can't be read without WDA
            Route::Hid | Route::Unavailable => {
                return Err(Error::preflight(not_ready(&g.conn.state, g.conn.info.as_ref())));
            }
        }
        Box::pin(self.native_replace(g, text, submit)).await
    }

    /// HID 输入中文等按不出来的文字：经剪贴板粘贴（[`ictl_device::Tunnel::paste_text`]）。
    ///
    /// 手机会弹「允许粘贴」，WDA 不可用时读不到界面、点不了，交给调用方截图去点；剪贴板一改弹窗就消失，所以原来的内容
    /// 先存在守护进程里，[`PASTE_RESTORE_AFTER`] 后由巡检写回（下一次粘贴前、换设备前也会写回，见 [`Daemon::restore_pasteboard`]）。
    /// 弹窗还在时按回车会选中「不允许粘贴」，所以要回车也不按，让调用方粘上以后再按
    async fn hid_paste(&self, g: &mut Inner, text: &str, submit: bool) -> crate::error::Result<String> {
        let n = text.chars().count();
        self.restore_pasteboard(g, false).await;
        self.hid(g).await.map_err(|e| Error::action(Delivery::NotSent, FailureStage::Connect, e))?;
        let r = Box::pin(g.session.tunnel.as_mut().expect("hid() 刚建好隧道").paste_text(text)).await;
        g.session.hid.used = Some(Instant::now());
        let pending = match r {
            Ok(p) => p,
            Err(e @ (DeviceError::InvalidInput(_) | DeviceError::PasteNotSent(_))) => return Err(Error::preflight(e)),
            Err(e) => {
                self.drop_tunnel(g).await;
                return Err(Error::action(
                    Delivery::Unknown,
                    FailureStage::Send,
                    ictl_l10n::trf!("HID 粘贴失败:{e}", "HID paste failed: {e}"),
                ));
            }
        };
        let saved = pending.is_some();
        g.dev.pending_paste = pending.map(|p| (Instant::now(), p));
        let secs = PASTE_RESTORE_AFTER.as_secs();
        let clipboard = if saved {
            ictl_l10n::trf!(
                "剪贴板原来的内容 {secs} 秒后还原,还原后这个弹窗会消失(那时还没点就要重新输入)",
                "the pasteboard's old contents are put back in {secs} s, which closes that prompt (if it is still up then, type the text again)"
            )
        } else {
            ictl_l10n::tr!(
                "剪贴板原来的内容读不出来或不能原样写回,之后剪贴板里留着这段文字",
                "the pasteboard's old contents couldn't be read or written back as they were, so it keeps this text"
            )
            .into()
        };
        let enter = if submit {
            ictl_l10n::tr!(
                "。没有按回车(弹窗还在时回车会选中「不允许粘贴」):粘上以后用 iphone_type_text 输入 \"\\n\" 按回车",
                ". Return wasn't pressed (with the prompt up it would choose “Don't Allow Paste”): once the text is in, type \"\\n\" with iphone_type_text"
            )
        } else {
            ""
        };
        Ok(ictl_l10n::trf!(
            "已按 Cmd-V 粘贴 {n} 个字符(经 HID 和剪贴板;无障碍服务还没连上,读不到界面)。手机会弹「…想从“dtpasteboardd”粘贴」:截图,点「允许粘贴」文字才会进去(点「不允许粘贴」就不粘),再截图确认;{clipboard}{enter}",
            "Pressed Cmd-V to paste {n} characters (via HID and the pasteboard; the accessibility service isn't connected yet, so the screen can't be read). The phone asks “… would like to paste from dtpasteboardd”: take a screenshot and tap “Allow Paste” to let the text in (“Don't Allow Paste” keeps it out), then check with another screenshot; {clipboard}{enter}"
        ))
    }

    /// 把 HID 粘贴前存下的剪贴板写回去（[`Self::hid_paste`]）。`due_only`：只在粘贴过了 [`PASTE_RESTORE_AFTER`] 时写
    /// （巡检用）。写回失败不重试：剪贴板不归我们管，留着粘贴的文字比反复改它好
    pub(crate) async fn restore_pasteboard(&self, g: &mut Inner, due_only: bool) {
        let Some((at, _)) = &g.dev.pending_paste else { return };
        if due_only && at.elapsed() < PASTE_RESTORE_AFTER {
            return;
        }
        let Some((_, p)) = g.dev.pending_paste.take() else { return };
        let Some(device) = g.conn.device().cloned() else { return };
        let r = match self.ensure_tunnel(g, &device).await {
            Ok(t) => Box::pin(t.restore_pasteboard(p)).await,
            Err(e) => ClipboardRestore::Failed(e.to_string()),
        };
        match r {
            ClipboardRestore::Restored => tracing::info!(
                "{}",
                ictl_l10n::log_tr!("HID 粘贴前的剪贴板已还原", "Pasteboard from before the HID paste restored")
            ),
            ClipboardRestore::ChangedMeanwhile => tracing::info!(
                "{}",
                ictl_l10n::log_tr!(
                    "HID 粘贴后剪贴板被改过，没有还原",
                    "The pasteboard changed after the HID paste; not restored"
                )
            ),
            ClipboardRestore::Failed(e) => tracing::warn!(
                "{}",
                ictl_l10n::log_trf!(
                    "还原 HID 粘贴前的剪贴板失败：{e}",
                    "Restoring the pasteboard from before the HID paste failed: {e}"
                )
            ),
        }
    }
}

/// What a replacement that went through says ([`Daemon::replace_text`])
pub(in crate::tools) fn replaced(text: &str, submit: bool, note: &str) -> String {
    let n = text.chars().count();
    match (n, submit) {
        (0, true) => ictl_l10n::trf!("已清空输入框{note}，并按了回车", "Emptied the field{note} and pressed Return"),
        (0, false) => ictl_l10n::trf!("已清空输入框{note}", "Emptied the field{note}"),
        (_, true) => ictl_l10n::trf!(
            "已替换为 {n} 个字符{note}，并按了回车",
            "Replaced the field with {n} characters{note} and pressed Return"
        ),
        (_, false) => ictl_l10n::trf!("已替换为 {n} 个字符{note}", "Replaced the field with {n} characters{note}"),
    }
}

/// Verification requires the entire requested insertion in the observed field. Existing digits or
/// an unrelated field changing cannot supply part of the evidence. Phone numbers may gain display spaces.
pub(in crate::tools) fn newly_typed(before: &str, now: &str, text: &str) -> bool {
    fn inserted(before: &str, now: &str, text: &str) -> bool {
        if text.is_empty() || now.len().checked_sub(before.len()) != Some(text.len()) {
            return false;
        }
        now.match_indices(text)
            .any(|(i, _)| before.get(..i) == Some(&now[..i]) && before.get(i..) == Some(&now[i + text.len()..]))
    }
    if text.bytes().all(|b| b.is_ascii_digit()) {
        let digits = |s: &str| s.split_whitespace().collect::<String>();
        inserted(&digits(before), &digits(now), text)
    } else {
        inserted(before, now, text)
    }
}

/// The text arrived, but not the whitespace it was sent with: a single-line field turns a pasted newline into a
/// space («北京\n» reads «北京 », «北京\n上海» reads «北京 上海»; Spotlight, iPhone 15 Pro Max, iOS 27.2.1), and leading
/// or trailing whitespace can be dropped. [`newly_typed`] with all whitespace left out
pub(in crate::tools) fn typed_but_whitespace(before: &str, now: &str, text: &str) -> bool {
    let text = bare(text);
    !text.is_empty() && newly_typed(&bare(before), &bare(now), &text)
}

/// `s` without its whitespace
pub(in crate::tools) fn bare(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}
