//! Coordinate preparation, taps, touches, long presses, and swipes.

use super::super::*;
use crate::protocol::MAX_TAP_COUNT;

/// 一个手势里依次点几个点时，前一个抬起到后一个按下停多久（毫秒）。真机上 20、40、60 都没有漏键、多键
const SEQUENCE_GAP_MS: u64 = 40;
/// 连点时两下之间停多久（毫秒）：双击要在约 250 毫秒内，「800 毫秒内点 5 下」要每下不到 160 毫秒
const MULTI_TAP_GAP_MS: u64 = 100;

/// 一次滑动（[`Daemon::swipe`]）：从 `from` 用 `seconds` 秒移到 `to`；`hold` 秒大于 0 时先在起点按住再移动
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stroke {
    pub from: (f64, f64),
    pub to: (f64, f64),
    pub seconds: f64,
    pub hold: f64,
}

impl Daemon {
    /// A stale pointer must neither unlock nor act on a new display. Unlock can itself
    /// rotate the foreground app, so take the final measurement after it completes.
    pub(in crate::tools) async fn prepare_coordinates(
        &self,
        g: &mut Inner,
        view: Option<&str>,
        start: bool,
    ) -> crate::error::Result<Option<Rotation>> {
        let changed = || {
            ictl_l10n::tr!(
                "画面已变化或尺寸尚未确认，请在新画面上重试",
                "The display changed or its geometry is unavailable. Retry on the new picture."
            )
            .to_owned()
        };
        if let Some(id) = view
            && g.dev.display.as_ref().is_none_or(|v| v.id != id)
        {
            return Err(changed().into());
        }
        // Move and Up use the finger's orientation from Down. A known display change
        // has already invalidated the token and released that finger in update_display.
        if !start {
            return Ok(None);
        }
        if matches!(self.route(g), Route::Native) {
            let pre_rot = self.prepare_native_gesture(g).await?;
            let Some(id) = view else { return Ok(pre_rot) };
            let (rotation, _) = match pre_rot {
                Some(r) => self.record_native_display(g, Some(r), true).await,
                None => self.sample_display(g, true).await,
            };
            if g.dev.display.as_ref().is_none_or(|v| v.id != id) {
                return Err(changed().into());
            }
            return Ok(rotation);
        }
        self.ensure_unlocked(g).await?;
        let Some(id) = view else { return Ok(None) };
        let (rotation, _) = self.sample_display(g, true).await;
        if g.dev.display.as_ref().is_none_or(|v| v.id != id) {
            return Err(changed().into());
        }
        Ok(rotation)
    }

    /// 点击 `count` 下（1 = 普通点击）。连点时 WDA 发一个手势（[`WdaClient::multi_tap`]），HID 在同一个会话里连发
    pub(crate) async fn tap(
        &self,
        g: &mut Inner,
        x: f64,
        y: f64,
        count: u32,
        view: Option<&str>,
    ) -> crate::error::Result<String> {
        if !(1..=MAX_TAP_COUNT).contains(&count) {
            return Err(Error::preflight(ictl_l10n::trf!(
                "count 要是 1 到 {MAX_TAP_COUNT} 的整数",
                "count must be a whole number from 1 to {MAX_TAP_COUNT}"
            )));
        }
        let measured = self.prepare_coordinates(g, view, true).await.map_err(Error::preflight)?;
        let pos = format!("({},{})", fmt_g(x), fmt_g(y));
        let times = if count > 1 { ictl_l10n::trf!(",连点 {count} 下", ", {count} times") } else { String::new() };
        let native = match self.route(g) {
            // natively HID is the way, not a fallback: the page's view was checked above as through WDA
            Route::Native => true,
            Route::Hid if view.is_none() => false,
            Route::Hid | Route::Unavailable => {
                return Err(Error::preflight(not_ready(&g.conn.state, g.conn.info.as_ref())));
            }
        };
        self.hid_do_rotated(g, measured, move |h| {
            Box::pin(async move {
                for i in 0..count {
                    if i > 0 {
                        tokio::time::sleep(Duration::from_millis(MULTI_TAP_GAP_MS)).await;
                    }
                    h.tap(x, y).await?;
                }
                Ok(())
            })
        })
        .await?;
        if native {
            return Ok(ictl_l10n::trf!("已点击 {pos}{times}", "Tapped {pos}{times}"));
        }
        Ok(ictl_l10n::trf!("已点击 {pos}{times}(经 HID)", "Tapped {pos}{times} (via HID)"))
    }

    /// 依次点几个点（`iphone_batch` 的 `one_gesture`）：WDA 发一个手势（[`WdaClient::tap_sequence`]），HID 在同一个会话里连发。
    /// 和 [`Self::tap`] 一样只有连不上 WDA 才退到 HID
    pub(crate) async fn tap_sequence(&self, g: &mut Inner, points: &[(f64, f64)]) -> crate::error::Result<String> {
        if points.is_empty() || points.len() > crate::protocol::MAX_SEQUENCE_POINTS {
            return Err(ictl_l10n::trf!(
                "一个手势要点 1 到 {} 个点",
                "a gesture takes 1 to {} points",
                crate::protocol::MAX_SEQUENCE_POINTS
            )
            .into());
        }
        let measured = self.prepare_coordinates(g, None, true).await?;
        let n = points.len();
        let list: Vec<String> = points.iter().map(|(x, y)| format!("({},{})", fmt_g(*x), fmt_g(*y))).collect();
        let list = list.join(" ");
        let native = match self.route(g) {
            Route::Native => true,
            Route::Hid => false,
            Route::Unavailable => return Err(not_ready(&g.conn.state, g.conn.info.as_ref()).into()),
        };
        let pts = points.to_vec();
        self.hid_do_rotated(g, measured, move |h| {
            Box::pin(async move {
                for (i, (x, y)) in pts.into_iter().enumerate() {
                    if i > 0 {
                        tokio::time::sleep(Duration::from_millis(SEQUENCE_GAP_MS)).await;
                    }
                    h.tap(x, y).await?;
                }
                Ok(())
            })
        })
        .await?;
        if native {
            return Ok(ictl_l10n::trf!("依次点了 {n} 个点:{list}", "Tapped {n} points: {list}"));
        }
        Ok(ictl_l10n::trf!("依次点了 {n} 个点(经 HID):{list}", "Tapped {n} points (via HID): {list}"))
    }

    /// Follow the viewer pointer with one HID report per call. The first event prepares the device.
    /// Later events reuse the open HID session and reject a change in display orientation.
    pub(crate) async fn touch(
        &self,
        g: &mut Inner,
        phase: TouchPhase,
        x: f64,
        y: f64,
        view: Option<&str>,
    ) -> Result<(), Response> {
        if phase == TouchPhase::Prepare {
            self.hid(g).await.map_err(Response::error)?;
            g.session.hid.used = Some(Instant::now());
            return Ok(());
        }
        let measured = self.prepare_coordinates(g, view, phase == TouchPhase::Down).await.map_err(Response::error)?;
        if phase == TouchPhase::Down {
            let rotation = if let Some(rotation) = measured {
                rotation
            } else {
                // Clients without a view id can use the HID fallback.
                let wda_or_after = match self.route(g) {
                    Route::Native => Err(After::Native),
                    Route::Hid => Err(After::Hid),
                    Route::Unavailable => Err(After::None),
                };
                match wda_or_after {
                    Ok(r) => {
                        self.observe_rotation(g, r, crate::core::RotationSource::Wda).await;
                        r
                    }
                    // no HID fallback below iOS 27: as `send_touch` says it, so the page sends the whole gesture
                    Err(After::None) => {
                        return Err(Response::Error {
                            message: not_ready(&g.conn.state, g.conn.info.as_ref()),
                            retry_as_gesture: true,
                            failure: None,
                        });
                    }
                    Err(After::Native | After::Hid) => self.hid_touch_rotation(g).await.map_err(Response::error)?,
                }
            };
            g.session.hid.touch_rotation = Some(rotation);
            g.session.hid.touch_device_id = g.conn.device().map(ictl_device::Device::device_id);
        }
        self.send_touch(g, phase, x, y).await
    }

    pub(in crate::tools) async fn send_touch(
        &self,
        g: &mut Inner,
        phase: TouchPhase,
        x: f64,
        y: f64,
    ) -> Result<(), Response> {
        let Some(rot) = g.session.hid.touch_rotation else {
            return Err(Response::error(ictl_l10n::tr!(
                "没有按下的手指,先发 down",
                "No finger is down; send down first"
            )));
        };
        if g.session.hid.touch_device_id != g.conn.device().map(ictl_device::Device::device_id) {
            g.session.hid.touch_rotation = None;
            g.session.hid.touch_device_id = None;
            return Err(Response::error(ictl_l10n::tr!(
                "连接已变化，请重新按下",
                "Connection changed; touch down again"
            )));
        }
        let contact = phase != TouchPhase::Up;
        // Reuse the open session without another WDA screen-size lookup on every move.
        let h = match g.session.tunnel.as_mut().and_then(|t| t.open_hid()) {
            Some(h) => h,
            None => match self.hid(g).await {
                Ok(h) => h,
                Err(message) => {
                    g.session.hid.touch_rotation = None;
                    return Err(Response::Error {
                        message: message.into(),
                        retry_as_gesture: phase == TouchPhase::Down,
                        failure: None,
                    });
                }
            },
        };
        h.rotation = rot;
        let result = Box::pin(h.touch(contact, x, y)).await;
        g.session.hid.used = Some(Instant::now());
        match result {
            // the finger is up once that was sent, not before: an up refused below leaves it down, to be lifted
            Ok(()) if !contact => g.session.hid.touch_rotation = None,
            Ok(()) => {}
            // refused before anything was sent (a point that isn't a number, an unknown screen size): the tunnel and
            // its sessions are fine; a finger that is down stays where it was
            Err(e @ ictl_device::DeviceError::InvalidInput(_)) => {
                if phase == TouchPhase::Down {
                    g.session.hid.touch_rotation = None;
                }
                return Err(Response::error(e.to_string()).with_failure(Delivery::NotSent, FailureStage::Preflight));
            }
            Err(e) => {
                // A failed write may still have reached the phone.
                g.session.hid.touch_rotation = None;
                self.drop_tunnel(g).await;
                return Err(Response::error(ictl_l10n::trf!("HID 命令失败: {e}", "HID command failed: {e}")));
            }
        }
        Ok(())
    }

    pub(crate) async fn long_press(
        &self,
        g: &mut Inner,
        x: f64,
        y: f64,
        seconds: f64,
        view: Option<&str>,
    ) -> crate::error::Result<String> {
        let measured = self.prepare_coordinates(g, view, true).await.map_err(Error::preflight)?;
        let (px, py, s) = (fmt_g(x), fmt_g(y), fmt_g(seconds));
        // as for a tap: without WDA (or when it can't be reached) by HID where the phone has it, unless the point was
        // measured on the page's view through WDA
        let native = match self.route(g) {
            Route::Native => true,
            Route::Hid if view.is_none() => false,
            Route::Hid | Route::Unavailable => {
                return Err(Error::preflight(not_ready(&g.conn.state, g.conn.info.as_ref())));
            }
        };
        Box::pin(self.native_long_press_with_rotation(g, x, y, seconds, measured)).await?;
        // said like the other gestures when HID stood in for WDA (natively it is the way, not a fallback)
        if !native {
            return Ok(ictl_l10n::trf!(
                "已长按 ({px},{py}) {s} 秒(经 HID)",
                "Long-pressed ({px},{py}) for {s} s (via HID)"
            ));
        }
        Ok(ictl_l10n::trf!("已长按 ({px},{py}) {s} 秒", "Long-pressed ({px},{py}) for {s} s"))
    }

    pub(crate) async fn swipe(
        &self,
        g: &mut Inner,
        stroke: Stroke,
        view: Option<&str>,
        watched: bool,
    ) -> crate::error::Result<String> {
        let Stroke { from, to, seconds, hold } = stroke;
        let measured = self.prepare_coordinates(g, view, true).await.map_err(Error::preflight)?;
        let mut desc = format!("({},{}) → ({},{})", fmt_g(from.0), fmt_g(from.1), fmt_g(to.0), fmt_g(to.1));
        if hold > 0.0 {
            desc = ictl_l10n::trf!("{desc},先按住 {} 秒", "{desc}, held {} s first", fmt_g(hold));
        }
        let native = match self.route(g) {
            Route::Native => true,
            Route::Hid if view.is_none() => false,
            Route::Hid | Route::Unavailable => {
                return Err(Error::preflight(not_ready(&g.conn.state, g.conn.info.as_ref())));
            }
        };
        self.hid_do_rotated(g, measured, move |h| {
            Box::pin(async move {
                if hold > 0.0 { h.held_drag(from, to, hold, seconds).await } else { h.drag(from, to, seconds).await }
            })
        })
        .await?;
        if !native {
            return Ok(ictl_l10n::trf!("已滑动 {desc}(经 HID)", "Swiped {desc} (via HID)"));
        }
        // a list still scrolling only stops at the next tap; someone watching sees when it stops
        g.cache.swiped_snap = None;
        let note = if watched {
            String::new()
        } else {
            let vertical = (to.1 - from.1).abs() >= (to.0 - from.0).abs();
            let (note, snap) = Box::pin(self.native_scrolled(g, vertical)).await;
            g.cache.swiped_snap = snap.map(|(s, still)| crate::core::Swiped::now(s, still));
            note
        };
        Ok(ictl_l10n::trf!("已滑动 {desc}{note}", "Swiped {desc}{note}"))
    }
}
