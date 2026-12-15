# Security

## Reporting a vulnerability

Please report vulnerabilities privately through GitHub: **[Report a vulnerability](https://github.com/Derrors/iphone-control/security/advisories/new)** (Security tab → *Report a vulnerability*). Do not open a public issue for security problems. Reports in English or Chinese are both fine.

You can expect an acknowledgement within a week. Fixes go into the latest release; older versions are not patched while the project is at 0.x.

## What this software has access to

iphone-control is, by design, a remote control for a phone. Anyone who can talk to it can see the screen and do anything the phone's owner can do while it is unlocked. Treat the machine that runs it like the phone itself.

| Asset | Where | Who can reach it |
|---|---|---|
| Phone control (taps, typing, screenshots, apps) | Control socket: `$XDG_RUNTIME_DIR/iphone-control/ctl.sock` on Linux, `~/.local/share/iphone-control/ctl.sock` on macOS; mode 0600 | The user the daemon runs as, and root |
| Live viewer (`iphone-control viewer`, opt-in; also as a service) | A page on `127.0.0.1` (port 8200 by default), with `--lan` also on the local network over HTTPS (connections only from loopback, private, link-local and 100.64/10 addresses); MCP over HTTP on the same port (`/mcp`); nothing listens unless you run it. Its AI tasks run Claude Code or Codex as the user who started the viewer. Login tokens in `viewer-tokens.json` in the data directory (0600); browser sessions use 30-day server-enforced HMAC cookies (v3; legacy non-expiring v1/v2 cookies removed); the self-signed HTTPS key in `viewer-tls/` (key 0600) | Whoever has a token: every HTTP request needs one, from `127.0.0.1` too (a reverse proxy on the host makes visitors look local). An operating token can watch the screen, control the phone and start AI tasks (which use that user's agent login); a read-only token can only watch. Wrong tokens are rate-limited (20 a minute for the whole viewer). Other web pages in a browser are blocked by the `Host`, `Origin`, JSON and `Sec-Fetch-Site` checks. An agent working for a task gets only the task's token: it acts for that task and can't pause, resume or confirm it |
| Pairing records | The system's `/var/lib/lockdown` (Linux, kept by usbmuxd) or `/var/db/lockdown` (macOS, shared with Finder) | Root on the host. A pairing record identifies the trusted host to the phone over USB and, if enabled on the phone, wireless lockdown |
| Lock-screen passcodes | `secrets/passcodes/<UDID>` in the data directory (0600), one file per device, **plain text**, only if you ran `passcode set`. A `secrets/passcode` file from an older version is moved to the device's file when exactly one device is connected, and stays where it is until then | Whoever can read the data directory |
| Notification credentials (Bark key, Telegram token) | `~/.config/iphone-control/env` (mode 0600) | Whoever can read that file |

The data directory is `~/.local/share/iphone-control`. Everything runs as your regular user; `install.sh` refuses to run as root.

## Design choices that limit exposure

- No network listener by default. Wi-Fi access requires explicit per-device enrollment on USB. The daemon pins the paired phone’s public key and verifies the TLS handshake signature for wireless lockdown and its services. `wifi off` revokes this daemon’s wireless access even if the device is offline. Where usbmuxd doesn't list network devices (Linux; `ICTL_WIFI_DISCOVERY`), the daemon finds enrolled phones itself: it listens to Bonjour (mDNS) on the local network without announcing anything, accepts an advertisement only if it carries the auth tag derived from this host's pairing record, and holds lockdown's heartbeat to the phone over the same pinned TLS. An advertisement only says which address to try; the phone is authenticated by the TLS check, so a forged one gets nothing but a failed handshake. It keeps the pairing record in memory, and reads it from `/var/lib/lockdown` when usbmuxd isn't running (Linux's exits once the last phone is unplugged). `viewer` is opt-in and binds 127.0.0.1 by default (`viewer --lan` also listens on the local network, over HTTPS). It requires a login token for every HTTP request and checks the Host header the same way (its own names and addresses with `--lan`); its actions also need an `Origin` of the viewer page itself and a JSON body, so other web pages can't act through it, reads a browser marks as coming from another site (`Sec-Fetch-Site`) are refused, and each action carries the UDID of the device the page follows, so the daemon refuses it once another device is controlled.
- The control socket is a Unix socket with mode 0600, not TCP.
- The tunnel to the phone uses a user-space TCP stack, so no network interface or routing changes on the host, and the daemon needs no root.
- Auto-unlock is off by default. When enabled, it stops for good after a single wrong attempt (it writes a per-device stop record, `secrets/unlock-disabled/<UDID>`, before entering the second digit, alongside a legacy `logs/UNLOCK-DISABLED` shadow for 0.3.2 and earlier) and sends a notification; it never retries a passcode that might be wrong. Stop records are **per device**: a failure on one device disables auto-unlock on that device only until you run `unlock-reset`, while other devices keep unlocking. It does not work before the first unlock after a reboot (BFU) — that always needs a person.
- Dependencies are pinned to exact versions and `Cargo.lock` is committed. Each release signs a manifest per archive and, on Linux, per .deb with Ed25519; the installer and `iphone-control update` check its signature, name, size and SHA-256 before installing. CI runs gitleaks on every push.

## Known risks and recommendations

- **Anyone who can act as your user can control the phone.** The daemon runs as a per-user service and talks to the phone through the system usbmuxd. Keep the account and the host locked down.
- **Auto-unlock stores your passcode in plain text.** Anyone with root on the host, or access to backups of the data directory, can read it — and the passcode is also what protects the phone's data. Only enable it on a host you fully control, and prefer leaving Auto-Lock off on a phone dedicated to automation.
- **Agents act with your hands.** An agent with these tools can send messages, make purchases and change settings. The MCP server tells agents to ask before paying, deleting, sending messages or changing account or privacy settings, but that is an instruction, not an enforcement mechanism. The same goes for AI tasks started from the viewer: the agent is told to call `iphone_confirm` first and the page waits for your answer, and a step you reject is refused, but an agent that skips the call isn't stopped. Inside a task, `iphone_uninstall_app` always asks for human confirmation whether or not the task is restricted to specific apps. A task can also be limited to some apps (`--app`): before acting in any other app it asks the same way, and a rejected step is refused, but pressing buttons and quitting apps are never checked, since they are how the agent gets back after you say no. Viewer tasks give the agent only the phone tools: Claude Code runs without its built-in tools, user MCP servers, user/plugin hooks, slash commands/skills or auto-memory while keeping the user's login and provider settings; Codex (0.160.0+ required) runs without `~/.codex/config.toml` and with its shell, file, web, browser, app, plugin, hook, skill and sub-agent features off (older Codex versions are refused). Your own standing instructions (`~/.claude/CLAUDE.md`, `~/.codex/AGENTS.md`) may still be read. Use a phone and accounts you are comfortable automating.
- **Back up the data directory securely**, and never commit it or the settings file. `.gitignore` excludes `data/`, `secrets/` and key material in case you keep copies next to the source.

## Developer tools

`IPHONE_CONTROL_DEV_TOOLS=1` adds six MCP tools that reach well beyond the screen. They are off by default; turn them on for the work that needs them and off again afterwards.

- **`iphone_web_eval` runs arbitrary JavaScript** in any inspectable page, including Safari tabs. A script can read cookies that aren't HttpOnly and `localStorage`, and submit forms or send requests as the logged-in user.
- **`iphone_install_app` accepts any path on the machine that runs the daemon** that the daemon's user can read.
- **`iphone_app_logs` reads the system log of every process**, and `iphone_crash_reports` returns full crash reports. Both end up in the agent's context and can contain private data.
- **`iphone_uninstall_app` deletes an app and its data.** It only accepts a bundle ID or the app's exact display name.
- **The switch is not a permission boundary.** `IPHONE_CONTROL_DEV_TOOLS` only decides whether the MCP server offers these tools. The daemon always accepts the requests, so anyone who can reach the control socket (mode 0600, so the same user or root) can use them with the switch off.

## Developer Disk Image source

- This fork never downloads the Developer Disk Image. Each user takes it from their own copy of Xcode with `scripts/extract-ddi-from-xcode.py` (see `docs/xcode-ddi.md`). The phone verifies Apple's signature through personalization (TSS), so a tampered image will not mount.
- **Please verify the Xcode license (EULA) for your specific use case.** The image is Apple's file and is used under the terms of the Xcode license that came with it. iphone-control shows this notice in `status`, `doctor`, `setup`, the viewer and the MCP `iphone_status` tool whenever control works.
- To personalize the image, the daemon sends the phone's chip identifiers (ECID, board and chip ID, nonces) to Apple's signing server, `gs.apple.com`, over HTTPS, and gets back a ticket valid only for that phone. The request identifies the software honestly as `User-Agent: CrownOS-phone-control/1.0` (set in the [Crown-OS/crownos-idevice](https://github.com/Crown-OS/crownos-idevice) fork, `TSS_USER_AGENT`). Apple sees this request and can refuse it. No Apple ID or other account data is sent.
