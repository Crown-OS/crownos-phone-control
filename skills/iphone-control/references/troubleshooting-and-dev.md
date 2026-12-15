# Troubleshooting, Native Control, and Developer Tools

## Native Control (iOS 27 and later)

| Aspect | Behaviour |
| --- | --- |
| Setup | Nothing installed on the phone: USB pairing + Developer Mode + the Developer Disk Image from the user's own Xcode |
| Element tree | Coarser rows (often one element per cell); off-screen rows omitted, scroll first |
| Incomplete read | `incomplete: true` + `incomplete_reason` (`element_limit`, `timeout`, `depth_limit`, `unreadable`, `overlays_incomplete`) |
| Text input | Pasteboard + auto *"Allow Paste"* |
| Phone not answering | `iphone_status` says to pair again: ask the user to run `iphone-control setup` or `idevicepair pair` and tap *Trust* on the phone |

## Alerts, Lock Screen, and Stuck Screens

- **System alerts:** If a tool reports a system alert covering the screen, handle the alert first with `iphone_tap_element` (e.g. `kind: "Button"`) before tapping behind it.
- **Lock screen:** When an auto-unlock passcode is configured, reading elements, taking screenshots, and acting unlock automatically (`iphone_status`, `iphone_list_apps`, `iphone_list_devices`, `iphone_select_device`, developer tools, and pressing `lock` do not). If auto-unlock is disabled after a failure or no passcode is configured, stop and ask the user to unlock manually.
- **Incomplete element tree:** When a read reports `incomplete: true` (for instance `element_limit` or `timeout` on a complex screen), avoid assuming a target does not exist; verify with `iphone_screenshot` or scroll/filter.

## Developer Tools (`IPHONE_CONTROL_DEV_TOOLS=1`)

- **`iphone_app_logs` (two-call pattern):** `os_trace_relay` streams live logs only from the first call onward (Default/Error/Fault levels). Call once to start capture, reproduce the issue, then call again with `process`, `grep`, `since`, or `errors_only: true`. Capture stops automatically after 15 minutes idle.
- **`iphone_crash_reports`:** Call with no `name` to list recent crash reports (optionally filtered by app), then pass the exact `name` to read the report contents.
- **`iphone_install_app` / `iphone_uninstall_app`:** Confirm with the user before uninstalling apps or overwriting production data.
- **`iphone_web_targets` / `iphone_web_eval`:** Inspect Safari and `WKWebView` pages (requires *Settings → Safari → Advanced → Web Inspector* on the device).
