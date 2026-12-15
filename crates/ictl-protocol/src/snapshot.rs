//! Typed wire DTOs for the daemon status snapshot (`Request::Daemon`) and its device/state payloads.
//!
//! Kept in `ictl-protocol` so `ictl-mcp`, `ictl-viewer`, `ictl-update`, and CLI commands can decode
//! daemon snapshots without depending on `ictl-daemon` or the iOS device stack.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

pub use ictl_types::{DeviceInfo, DisplayGeometry, Link, ScreenSize};
use serde::{Deserialize, Deserializer, Serialize};

/// Device state machine state (`docs/architecture.md §3`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DeviceState {
    /// usbmuxd / discovery sees no phone
    #[default]
    Absent,
    /// No pairing record; user must tap "Trust" (`iphone-control setup`)
    NeedsTrust,
    DeveloperModeOff,
    /// Locked before first unlock (BFU); tunnel cannot open until unlocked manually
    NeedsUnlock,
    /// The phone runs iOS 26 or earlier: only iOS 27 and later can be controlled
    NeedsNewerIos {
        version: String,
    },
    /// Mounting the DDI / connecting AX, or backing off
    Preparing {
        last_error: Option<String>,
    },
    Ready,
    /// Another instance holds this device's lease (`docs/dev/multi-instance-plan.md 4.1`)
    ClaimedElsewhere {
        by: String,
    },
    /// The default instance beside named instances controls only an explicitly selected device
    NeedsSelection,
    /// A future state emitted by a newer daemon that this client does not recognize yet
    #[serde(other)]
    Unknown,
}

impl DeviceState {
    pub fn describe(&self) -> String {
        match self {
            Self::Absent => ictl_l10n::tr!("手机未连接", "Phone not connected").into(),
            Self::NeedsTrust => ictl_l10n::tr!(
                "未配对：运行 iphone-control setup，在手机上点「信任」",
                "Not paired: run iphone-control setup and tap “Trust” on the phone"
            )
            .into(),
            Self::DeveloperModeOff => {
                ictl_l10n::tr!("开发者模式未打开：运行 iphone-control setup", "Developer Mode is off: run iphone-control setup")
                    .into()
            }
            Self::NeedsUnlock => {
                ictl_l10n::tr!("手机锁屏，隧道建不起来：请解锁手机", "The phone is locked, the tunnel can't be opened: unlock the phone")
                    .into()
            }
            Self::NeedsNewerIos { version } => ictl_l10n::trf!(
                "手机是 iOS {version}：只能控制 iOS 27 及以上，请更新手机",
                "The phone runs iOS {version}: only iOS 27 and later can be controlled. Update the phone"
            ),
            Self::Preparing { last_error: None } => ictl_l10n::tr!(
                "正在准备手机（挂载开发者镜像、连接无障碍服务）",
                "Preparing the phone (mounting the developer disk image, connecting to the accessibility service)"
            )
            .into(),
            Self::Preparing { last_error: Some(e) } => {
                ictl_l10n::trf!("准备手机失败，稍后重试：{e}", "Preparing the phone failed, retrying later: {e}")
            }
            Self::Ready => ictl_l10n::tr!("就绪", "Ready").into(),
            Self::ClaimedElsewhere { by } => ictl_l10n::trf!(
                "这台设备由实例 {by} 控制：本实例不碰它，它放开后自动接手",
                "This device is controlled by the instance {by}: this instance leaves it alone and takes over once it is let go"
            ),
            Self::NeedsSelection => ictl_l10n::tr!(
                "有命名实例时默认实例只控制选定的那台，还没选：用 iphone-control select <UDID> 选一台（别的实例的设备除外）",
                "With named instances the default instance only controls the device selected for it, and none is: choose one with iphone-control select <UDID> (not another instance's)"
            )
            .into(),
            Self::Unknown => ictl_l10n::tr!("未知状态（请升级客户端）", "Unknown state (upgrade client)").into(),
        }
    }
}

/// Why this instance can't switch to a device: who owns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Elsewhere {
    /// Another instance controls it now (its lease)
    Controlled(String),
    /// Registered to (or being added as) a named instance that doesn't control it now
    Registered(String),
}

impl Elsewhere {
    /// For a device line, without brackets.
    pub fn describe(&self) -> String {
        match self {
            Self::Controlled(n) => ictl_l10n::trf!("由实例 {n} 控制", "controlled by the instance {n}"),
            Self::Registered(n) => ictl_l10n::trf!("登记给了实例 {n}", "registered to the instance {n}"),
        }
    }
}

/// Which daemon instance answered (`docs/dev/multi-instance-plan.md 3.2, 4.4`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceIdentity {
    /// `default` or the instance's name
    pub name: String,
    /// [`crate::instance::DEFAULT_ID`] or the id `instance add` gave it
    pub id: String,
    pub data_dir: PathBuf,
    /// The data root every instance shares
    pub root: PathBuf,
    /// The instance registry it reads
    #[serde(default)]
    pub registry: PathBuf,
    pub socket: PathBuf,
    /// New at every start: a token made with an earlier start's generation is never taken
    pub boot_id: String,
    /// Moves on with every selection written
    pub selection_generation: u64,
}

/// Read-only wire projection of persisted daemon state mirrored in [`DaemonSnapshot::persisted`].
///
/// Only fields consumed by external clients (CLI `status` / `setup` / `guide` and the web viewer)
/// cross the control socket; daemon-internal `state.json` fields (`selected_udid`, `wifi_blocked`) remain private to
/// `ictl-daemon`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedView {
    /// Legacy portrait screen size (retained to decode snapshots from older daemons and fallback-only states;
    /// omitted on the wire when `None`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<ScreenSize>,
    /// Legacy screen UDID (retained to decode snapshots from older daemons; no longer populated by current daemons).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_udid: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub screens: BTreeMap<String, ScreenSize>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub wifi_udids: BTreeSet<String>,
}

/// Looks up the recorded screen size for `udid` from per-device `screens` or legacy `screen`/`screen_udid`.
///
/// Shared by [`PersistedView::screen_for`] and daemon-side `Persisted::screen_for` so both follow identical
/// matching rules without flattening structs on disk.
pub fn screen_for_fields(
    screens: &BTreeMap<String, ScreenSize>,
    screen: Option<ScreenSize>,
    screen_udid: Option<&str>,
    udid: Option<&str>,
) -> Option<ScreenSize> {
    if let Some(u) = udid
        && let Some(s) = screens.iter().find(|(k, _)| k.eq_ignore_ascii_case(u)).map(|(_, s)| *s)
    {
        return Some(s);
    }
    let same = match (screen_udid, udid) {
        (Some(s), Some(u)) => s.eq_ignore_ascii_case(u),
        (Some(_), None) => false,
        (None, _) => true,
    };
    screen.filter(|_| same)
}

impl PersistedView {
    /// Recorded screen size for `udid`.
    pub fn screen_for(&self, udid: Option<&str>) -> Option<ScreenSize> {
        screen_for_fields(&self.screens, self.screen, self.screen_udid.as_deref(), udid)
    }

    /// Case-insensitive check for whether `udid` has Wi-Fi control enabled.
    pub fn wifi_enabled(&self, udid: &str) -> bool {
        self.wifi_udids.iter().any(|u| u.eq_ignore_ascii_case(udid))
    }
}

/// Three-state wire representation of optional JSON fields during deserialization so clients can distinguish a
/// legacy daemon that omitted `endpoint_id` and all handoff keys from a handoff-aware daemon reporting explicit
/// `null` values (e.g. `"endpoint_id": null` or `"handoff": null`).
#[derive(Debug, Default)]
enum WireField<T> {
    #[default]
    Missing,
    Null,
    Present(T),
}

impl<T> WireField<T> {
    fn is_present_key(&self) -> bool {
        !matches!(self, Self::Missing)
    }

    fn into_option(self) -> Option<T> {
        match self {
            Self::Present(v) => Some(v),
            Self::Missing | Self::Null => None,
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for WireField<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Option::<T>::deserialize(deserializer)? {
            Some(v) => Ok(Self::Present(v)),
            None => Ok(Self::Null),
        }
    }
}

/// Typed snapshot returned as JSON in `Response::Text` for [`crate::Request::Daemon`].
#[derive(Debug, Clone, Default, Serialize)]
pub struct DaemonSnapshot {
    /// Older daemons do not report process identity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maintenance: Option<bool>,
    pub state: DeviceState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state_reason: Option<String>,
    pub device: Option<DeviceInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    /// Unique across reattachments and daemon restarts. Serialized as `null` while absent or changing routes.
    pub endpoint_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff: Option<Link>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection_issue: Option<String>,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub links: HashMap<String, Vec<Link>>,
    pub devices: Vec<DeviceInfo>,
    pub display: Option<DisplayGeometry>,
    pub pinned: Option<String>,
    pub pinned_by_env: bool,
    pub persisted: PersistedView,
    pub native: bool,
    pub auto_unlock: bool,
    pub unlock_disabled: bool,
    pub notify_configured: bool,
    /// The phone keeps not answering the developer services (the developer disk image query times out again and
    /// again): it most likely has to be paired again. Omitted when false
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub repair_pairing: bool,
    pub log_tail: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<InstanceIdentity>,
    pub task_opening: usize,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub elsewhere: BTreeMap<String, Elsewhere>,
    pub no_auto: bool,
    pub no_switch: bool,
    /// True only when deserialized from a legacy pre-handoff JSON snapshot that omitted `endpoint_id`
    /// as well as all handoff metadata (`link`, `links`, `handoff`, `connection_issue`).
    #[serde(skip)]
    pub legacy_without_handoff: bool,
}

#[derive(Deserialize)]
#[serde(default)]
struct WireDaemonSnapshot {
    version: Option<String>,
    pid: Option<u32>,
    maintenance: Option<bool>,
    state: DeviceState,
    state_reason: Option<String>,
    device: Option<DeviceInfo>,
    link: WireField<Link>,
    endpoint_id: WireField<String>,
    handoff: WireField<Link>,
    connection_issue: WireField<String>,
    links: WireField<HashMap<String, Vec<Link>>>,
    devices: Vec<DeviceInfo>,
    display: Option<DisplayGeometry>,
    pinned: Option<String>,
    pinned_by_env: bool,
    persisted: PersistedView,
    native: bool,
    auto_unlock: bool,
    unlock_disabled: bool,
    notify_configured: bool,
    repair_pairing: bool,
    log_tail: Vec<String>,
    instance: Option<InstanceIdentity>,
    task_opening: usize,
    elsewhere: BTreeMap<String, Elsewhere>,
    no_auto: bool,
    no_switch: bool,
}

impl Default for WireDaemonSnapshot {
    fn default() -> Self {
        Self {
            version: None,
            pid: None,
            maintenance: None,
            state: DeviceState::default(),
            state_reason: None,
            device: None,
            link: WireField::Missing,
            endpoint_id: WireField::Missing,
            handoff: WireField::Missing,
            connection_issue: WireField::Missing,
            links: WireField::Missing,
            devices: Vec::new(),
            display: None,
            pinned: None,
            pinned_by_env: false,
            persisted: PersistedView::default(),
            native: false,
            auto_unlock: false,
            unlock_disabled: false,
            notify_configured: false,
            repair_pairing: false,
            log_tail: Vec::new(),
            instance: None,
            task_opening: 0,
            elsewhere: BTreeMap::new(),
            no_auto: false,
            no_switch: false,
        }
    }
}

impl<'de> Deserialize<'de> for DaemonSnapshot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let w = WireDaemonSnapshot::deserialize(deserializer)?;
        let handoff_aware = w.endpoint_id.is_present_key()
            || w.link.is_present_key()
            || w.links.is_present_key()
            || w.handoff.is_present_key()
            || w.connection_issue.is_present_key();
        Ok(Self {
            version: w.version,
            pid: w.pid,
            maintenance: w.maintenance,
            state: w.state,
            state_reason: w.state_reason,
            device: w.device,
            link: w.link.into_option(),
            endpoint_id: w.endpoint_id.into_option(),
            handoff: w.handoff.into_option(),
            connection_issue: w.connection_issue.into_option(),
            links: w.links.into_option().unwrap_or_default(),
            devices: w.devices,
            display: w.display,
            pinned: w.pinned,
            pinned_by_env: w.pinned_by_env,
            persisted: w.persisted,
            native: w.native,
            auto_unlock: w.auto_unlock,
            unlock_disabled: w.unlock_disabled,
            notify_configured: w.notify_configured,
            repair_pairing: w.repair_pairing,
            log_tail: w.log_tail,
            instance: w.instance,
            task_opening: w.task_opening,
            elsewhere: w.elsewhere,
            no_auto: w.no_auto,
            no_switch: w.no_switch,
            legacy_without_handoff: !handoff_aware,
        })
    }
}

/// Outcome of inspecting a snapshot's attachment endpoint for MCP preflight checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentEndpoint<'a> {
    /// Live attachment endpoint identity reported by a handoff-aware daemon.
    Live(&'a str),
    /// Legacy pre-handoff daemon snapshot: no `endpoint_id` and no handoff fields present.
    Legacy,
    /// Handoff-aware daemon whose attachment is currently unavailable (`endpoint_id` null, empty, or omitted alongside handoff fields).
    Unavailable,
}

impl DaemonSnapshot {
    /// Human-readable description of the daemon's state.
    pub fn state_describe(&self) -> String {
        self.state.describe()
    }

    /// Distinguishes a live endpoint, a legacy pre-handoff daemon, and an unavailable attachment.
    pub fn attachment_endpoint(&self) -> AttachmentEndpoint<'_> {
        match self.endpoint_id.as_deref() {
            Some(ep) if !ep.is_empty() => AttachmentEndpoint::Live(ep),
            None if self.legacy_without_handoff => AttachmentEndpoint::Legacy,
            _ => AttachmentEndpoint::Unavailable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_snapshot_distinguishes_legacy_missing_vs_explicit_null_endpoint() {
        let legacy: DaemonSnapshot = serde_json::from_str(r#"{"device":{"udid":"A"}}"#).unwrap();
        assert_eq!(legacy.device.as_ref().unwrap().udid, "A");
        assert_eq!(legacy.attachment_endpoint(), AttachmentEndpoint::Legacy);

        let live: DaemonSnapshot = serde_json::from_str(r#"{"device":{"udid":"A"},"endpoint_id":"usb:1"}"#).unwrap();
        assert_eq!(live.attachment_endpoint(), AttachmentEndpoint::Live("usb:1"));

        let null_ep: DaemonSnapshot = serde_json::from_str(r#"{"device":{"udid":"A"},"endpoint_id":null}"#).unwrap();
        assert_eq!(null_ep.attachment_endpoint(), AttachmentEndpoint::Unavailable);

        let empty_ep: DaemonSnapshot = serde_json::from_str(r#"{"device":{"udid":"A"},"endpoint_id":""}"#).unwrap();
        assert_eq!(empty_ep.attachment_endpoint(), AttachmentEndpoint::Unavailable);

        let early_handoff: DaemonSnapshot = serde_json::from_str(r#"{"device":{"udid":"A"},"handoff":"usb"}"#).unwrap();
        assert_eq!(early_handoff.attachment_endpoint(), AttachmentEndpoint::Unavailable);

        let with_links: DaemonSnapshot = serde_json::from_str(r#"{"device":{"udid":"A"},"links":{}}"#).unwrap();
        assert_eq!(with_links.attachment_endpoint(), AttachmentEndpoint::Unavailable);

        for explicit_null in [
            r#"{"device":{"udid":"A"},"handoff":null}"#,
            r#"{"device":{"udid":"A"},"link":null}"#,
            r#"{"device":{"udid":"A"},"links":null}"#,
            r#"{"device":{"udid":"A"},"connection_issue":null}"#,
        ] {
            let snap: DaemonSnapshot = serde_json::from_str(explicit_null).unwrap();
            assert_eq!(snap.attachment_endpoint(), AttachmentEndpoint::Unavailable, "{explicit_null}");
        }
    }

    #[test]
    fn daemon_snapshot_serializes_null_endpoint_id_for_wire_compatibility() {
        let snap = DaemonSnapshot::default();
        let v: serde_json::Value = serde_json::to_value(&snap).unwrap();
        assert!(v.as_object().unwrap().contains_key("endpoint_id"));
        assert!(v["endpoint_id"].is_null());
        let roundtrip: DaemonSnapshot = serde_json::from_value(v).unwrap();
        assert_eq!(roundtrip.attachment_endpoint(), AttachmentEndpoint::Unavailable);
    }

    /// Captured verbatim from pre-E1-a `c97ee09` (`DaemonSnapshot` with full `Persisted` on the wire).
    const PRE_E1A_SNAPSHOT_JSON: &str = r#"{"version":"0.3.8","pid":4242,"state":{"state":"ready"},"device":{"udid":"PHONE-UDID-1","name":"iPhone","product_type":"iPhone16,2","product_version":"27.2.1"},"link":"usb","endpoint_id":"usb:1","devices":[{"udid":"PHONE-UDID-1","name":"iPhone","product_type":"iPhone16,2","product_version":"27.2.1"}],"display":null,"pinned":"PHONE-UDID-1","pinned_by_env":false,"persisted":{"team_id":"TEAM123456","wda_bundle":"com.example.WebDriverAgentRunner.xctrunner","profile_expires":1800000000,"screen":{"width":430.0,"height":932.0},"screen_udid":"PHONE-UDID-1","screens":{"PAD-UDID-2":{"width":768.0,"height":1024.0},"PHONE-UDID-1":{"width":430.0,"height":932.0}},"last_resign":"2026-12-06 10:00:00 成功","resign_result":{"at":1796551200},"selected_udid":"PHONE-UDID-1","wifi_udids":["PAD-UDID-2","PHONE-UDID-1"],"wifi_blocked":["BLOCKED-UDID"],"detached_wda":{"udid":"PAD-UDID-2","pid":4321},"detached_wdas":{"PAD-UDID-2":4321,"PHONE-UDID-1":1234},"loopback_wdas":{"PHONE-UDID-1":1234},"tunnel_wdas":{"PAD-UDID-2":[4321,"fd00::2"]},"button_ways":{"PHONE-UDID-1":{"home_via_xctest":true,"lock_via_wda":true}}},"device_profile":{"Expires":1800000000},"native":true,"auto_unlock":true,"unlock_disabled":false,"notify_configured":true,"log_tail":["State: Ready"],"task_opening":0,"no_auto":false,"no_switch":false}"#;

    #[test]
    fn new_client_reads_pre_e1a_daemon_snapshot_fixture() {
        let snap: DaemonSnapshot = serde_json::from_str(PRE_E1A_SNAPSHOT_JSON).unwrap();
        assert_eq!(snap.version.as_deref(), Some("0.3.8"));
        assert_eq!(snap.pinned.as_deref(), Some("PHONE-UDID-1"));
        assert_eq!(snap.persisted.screen, Some(ScreenSize { width: 430.0, height: 932.0 }));
        assert_eq!(snap.persisted.screen_udid.as_deref(), Some("PHONE-UDID-1"));
        assert_eq!(snap.persisted.screen_for(Some("pad-udid-2")), Some(ScreenSize { width: 768.0, height: 1024.0 }));
        assert_eq!(snap.persisted.screen_for(None), None);
        assert!(snap.persisted.wifi_enabled("phone-udid-1"));
        assert!(snap.persisted.wifi_enabled("PAD-UDID-2"));
        assert!(!snap.persisted.wifi_enabled("BLOCKED-UDID"));
    }
}
