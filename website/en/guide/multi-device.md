---
description: "Connect multiple USB and Wi-Fi iPhones or iPads to one Linux or macOS host and switch the active device via CLI or MCP tools."
---

# Several Devices

A host can have several iPhones and iPads connected, but it controls one at a time: every tool and command acts on that one. With a single device you can skip this page. For two agents to control a device each at the same time, see [Several Devices at Once](./instances).

Don't run two copies of iphone-control, or other usbmuxd-based tools, against the same device.

## List and switch

```bash
iphone-control devices                  # connected devices; marks the controlled one and whether it has an auto-unlock passcode
iphone-control select <UDID or name>    # control this one
iphone-control select auto              # back to automatic choice
```

Agents use `iphone_list_devices` and `iphone_select_device`, which do the same.

- You can select any device connected over USB or Wi-Fi (matched by UDID, then name, then a unique part of the name; if several match, use the UDID). You can also pre-select a known or paired offline device by UDID so it takes over automatically once online.
- After switching, wait for the device to be ready, usually a few seconds. Check with `status` (or `iphone_status`). A device that was never set up needs [setting up](#install-on-a-new-device) first.
- The control page, `iphone-control viewer`, can switch too; see [Switching on the control page](#control-page).

## Switching on the control page {#control-page}

The device picker at the top of the `iphone-control viewer` page switches the controlled device.

- **The page follows the daemon in real time.** State updates arrive over `/api/events` SSE: when the device is switched elsewhere (another tab, `iphone-control select`, the `iphone_select_device` tool, or automatically after an unplug), the page notices right away, says so, and moves its live picture and panels (apps, elements) to the new device.
- **Actions only go to the device the page shows.** Every action the page sends carries that device; if the daemon no longer controls it, the action is refused, never sent to another phone.
- **When the new device isn't ready**, the picture area says why:
  - Not connected: plug it in with a cable that carries data.
  - Not paired or Developer Mode off: run `iphone-control setup --reconfigure` in a terminal and pick Phone.
  - Preparing the phone (native control): mounting the disk image and connecting to the accessibility service, usually a few seconds to half a minute.
  - Not unlocked since a restart: unlock it by hand once.
  - The phone keeps not answering: pair it again (`iphone-control setup`, or `idevicepair pair`), then tap *Trust* on the phone.
- Only one device is controlled at a time; you can't watch two phones side by side. With [named instances](./instances), devices owned by another instance are labeled and disabled in the picker, and Automatic selection is disabled.
- Switching is refused while an AI task runs, and when `IPHONE_UDID` pins a device.

## Which device is controlled

| Priority | Source | Behaviour |
|---|---|---|
| 1 | The `IPHONE_UDID` environment variable | Pins this device; `select` can't switch away |
| 2 | Selected with `select` or `iphone_select_device` | Saved in `state.json`, so it survives a restart |
| 3 | Automatic (nothing selected, or `select auto`) | The controlled device is kept until it disconnects, then another connected one takes over |

**When the selected device isn't connected**, the state is *Phone not connected*. It does not switch to another device, so actions and auto-unlock can't land on the wrong one. After `OFFLINE_ALERT_MIN` minutes you also get an offline notification. The `Device` line of `status` shows which device is selected, and `select auto` goes back to automatic choice.

**With automatic choice**, if the controlled device changes during an `iphone_batch` (for example it was unplugged and another took over), the batch stops with an error.

## Install on a new device

```bash
iphone-control select <new device>
iphone-control setup --reconfigure     # pick Phone: pairing and Developer Mode
```

Setup only acts on the controlled device, so `select` first. Only iOS 27 and later can be controlled.

## Auto-unlock

Passcodes are kept per device:

```bash
iphone-control passcode set --device <UDID or name>     # the device must be connected
```

Stopping is per device too: if auto-unlock fails on one device, it stops on that one only, until you run `unlock-reset` for it (`--device <UDID>` for another one). See [Auto-unlock](./auto-unlock).

## Notifications

A notification's title names the device (the name set on the phone), so the title tells you which one it is; `status` and `devices` show the same name.

## iPad differences

- **Touch ID models:** swiping up on the lock screen shows a Touch ID prompt, and the keypad only appears after tapping *Use Passcode*. The daemon does that itself during auto-unlock.
- **Landscape:** coordinates follow the current orientation, and auto-unlock and the HID fallback convert them back to the device's native orientation.
- **The screen isn't 430×932:** an iPad mini 5 is 768×1024 in portrait. Go by the screenshot and `iphone_status`.

Not yet verified on an iPad with iOS 27 in this fork.
