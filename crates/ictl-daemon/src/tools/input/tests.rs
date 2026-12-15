use super::super::*;
use super::search::*;

/// Settings' list with 「隐私与安全」 at `y` (its center), between two other rows
fn settings_at(y: f64) -> Tree {
    let row = |label: &str, y: f64| {
        format!(
            r#"<XCUIElementTypeButton type="XCUIElementTypeButton" name="{label}" label="{label}" x="20" y="{}" width="400" height="51"/>"#,
            y - 25.5
        )
    };
    let rows = [row("SOS紧急联络", y - 52.0), row("隐私与安全", y), row("钱包与Apple Pay", y + 86.0)].concat();
    let xml = format!(
        r#"<XCUIElementTypeApplication type="XCUIElementTypeApplication" name="设置" label="设置" x="0" y="0" width="440" height="956"><XCUIElementTypeTable type="XCUIElementTypeTable" x="0" y="0" width="440" height="956">{rows}</XCUIElementTypeTable></XCUIElementTypeApplication>"#
    );
    elements::parse_tree(&xml, ScreenSize { width: 440.0, height: 956.0 })
}

/// What [`target_at_rest`] read (how many times) and where it left the target, the reads coming from `ys` (None:
/// a failed read)
async fn rest_from(first: f64, ys: &[Option<f64>]) -> (usize, Option<i64>) {
    let mut reads = ys.iter().copied();
    let mut n = 0;
    let pace = (Duration::from_millis(1), Duration::from_millis(200));
    let tree = target_at_rest(settings_at(first), (elements::Selector::text("隐私与安全"), 0), pace, async || {
        n += 1;
        reads.next().flatten().map(settings_at)
    })
    .await;
    (n, target_place(&tree, elements::Selector::text("隐私与安全"), 0).map(|(c, _)| c.1))
}

/// Found by scrolling, the row is tapped only once it is where it was a read before: a list still creeping by a
/// point or two counts as stopped for the scroll search, and a tap on it only stops it (Settings, iOS 27.2.1)
#[tokio::test]
async fn a_target_found_by_scrolling_is_tapped_at_rest() {
    // creeping 846 → 831, then still: tapped where it stopped
    let creeping = [846.0, 840.0, 836.0, 833.0, 831.0, 831.0].map(Some);
    assert_eq!(rest_from(850.0, &creeping).await, (6, Some(831)));
    // already at rest: one more read
    assert_eq!(rest_from(831.0, &[Some(831.0)]).await, (1, Some(831)));
    // a failed read: tapped where last seen
    assert_eq!(rest_from(840.0, &[Some(836.0), None]).await, (2, Some(836)));
    // gone from the screen (the list went on past it): no more waiting
    assert_eq!(rest_from(840.0, &[Some(-200.0), Some(-200.0)]).await, (1, None));
}

/// A list that never settles is waited for no longer than the limit
#[tokio::test]
async fn a_target_that_never_settles_is_waited_for_a_while_only() {
    let moving: Vec<_> = (0..10_000).map(|i| Some(800.0 - i as f64)).collect();
    let t0 = Instant::now();
    let (n, _) = rest_from(801.0, &moving).await;
    assert!((2..10_000).contains(&n), "{n}");
    assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
}

#[test]
fn target_context_drift_detects_foreground_orientation_and_bounds() {
    let portrait = Some(ScreenSize { width: 430.0, height: 932.0 });
    assert_eq!(target_context_drift(portrait, (215.0, 466.0), Some(false), Some(100), Some(100), None, None), None);
    // unknown live probes don't block taps
    assert_eq!(target_context_drift(portrait, (215.0, 466.0), None, Some(100), None, None, None), None);
    // foreground app switched between tree read and tap (native PID)
    assert_eq!(
        target_context_drift(portrait, (215.0, 466.0), Some(false), Some(100), Some(200), None, None),
        Some(TargetDrift::ForegroundChanged)
    );
    // foreground app switched between cached WDA tree read and tap (bundle ID)
    assert_eq!(
        target_context_drift(
            portrait,
            (215.0, 466.0),
            Some(false),
            None,
            None,
            Some("com.apple.Preferences"),
            Some("com.apple.Preferences"),
        ),
        None
    );
    assert_eq!(
        target_context_drift(
            portrait,
            (215.0, 466.0),
            Some(false),
            None,
            None,
            Some("com.apple.Preferences"),
            Some("com.apple.mobilesafari"),
        ),
        Some(TargetDrift::ForegroundChanged)
    );
    // phone rotated from portrait to landscape before tap
    assert_eq!(
        target_context_drift(portrait, (215.0, 466.0), Some(true), Some(100), Some(100), None, None),
        Some(TargetDrift::OrientationChanged)
    );
    // point outside screen bounds
    assert_eq!(
        target_context_drift(portrait, (500.0, 100.0), Some(false), Some(100), Some(100), None, None),
        Some(TargetDrift::OutOfBounds)
    );
    assert_eq!(
        target_context_drift(portrait, (f64::NAN, 100.0), Some(false), Some(100), Some(100), None, None),
        Some(TargetDrift::OutOfBounds)
    );
}
