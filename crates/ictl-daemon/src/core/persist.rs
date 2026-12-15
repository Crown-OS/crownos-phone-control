//! 存到 `state.json` 的状态（不含秘密）

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize, Serializer};

use ictl_protocol::{PersistedView, ScreenSize};

/// Private disk representation used to decode both current and older `state.json` schemas and to encode the clean
/// current schema. Keys this version doesn't know (written by older versions) are ignored.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct RawPersisted {
    #[serde(skip_serializing_if = "Option::is_none")]
    screen: Option<ScreenSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    screen_udid: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    screens: BTreeMap<String, ScreenSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_udid: Option<String>,
    selected_udid: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    wifi_udids: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    wifi_blocked: BTreeSet<String>,
}

/// Non-secret daemon state persisted to `state.json`.
///
/// Deserializes older keys via [`RawPersisted`] with one-way in-memory migration, and serializes only the clean
/// current schema. External control-socket snapshots expose only the narrow read-only projection [`PersistedView`]
/// produced by [`Persisted::to_wire`].
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(from = "RawPersisted")]
pub(crate) struct Persisted {
    pub screens: BTreeMap<String, ScreenSize>,
    /// Last device that became ready / recorded a screen size (used to resume in automatic mode).
    pub last_udid: Option<String>,
    pub selected_udid: Option<String>,
    pub wifi_udids: BTreeSet<String>,
    pub wifi_blocked: BTreeSet<String>,
    /// In-memory-only fallback for a very old `state.json` that stored `screen` without `screen_udid`. Never written back.
    legacy_screen: Option<ScreenSize>,
    /// Set when an existing `state.json` failed to load (non-`NotFound` I/O error or backup failure): prevents
    /// subsequent saves from silently overwriting the unreadable file with an empty state.
    pub(crate) save_blocked: bool,
}

impl From<RawPersisted> for Persisted {
    fn from(raw: RawPersisted) -> Self {
        let mut screens = raw.screens;
        let mut last_udid = raw.last_udid;
        let mut legacy_screen = None;
        match (raw.screen, raw.screen_udid) {
            (Some(size), Some(udid)) => {
                if !screens.keys().any(|k| k.eq_ignore_ascii_case(&udid)) {
                    screens.insert(udid.clone(), size);
                }
                if last_udid.is_none() {
                    last_udid = Some(udid);
                }
            }
            (None, Some(udid)) => {
                if last_udid.is_none() {
                    last_udid = Some(udid);
                }
            }
            (Some(size), None) => {
                legacy_screen = Some(size);
            }
            (None, None) => {}
        }
        Self {
            screens,
            last_udid,
            selected_udid: raw.selected_udid,
            wifi_udids: raw.wifi_udids,
            wifi_blocked: raw.wifi_blocked,
            legacy_screen,
            save_blocked: false,
        }
    }
}

impl Serialize for Persisted {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        RawPersisted {
            screen: None,
            screen_udid: None,
            screens: self.screens.clone(),
            last_udid: self.last_udid.clone(),
            selected_udid: self.selected_udid.clone(),
            wifi_udids: self.wifi_udids.clone(),
            wifi_blocked: self.wifi_blocked.clone(),
        }
        .serialize(serializer)
    }
}

impl Persisted {
    /// Projects the externally read subset of persisted state for [`ictl_protocol::DaemonSnapshot::persisted`].
    pub(crate) fn to_wire(&self) -> PersistedView {
        PersistedView {
            screen: self.legacy_screen,
            screen_udid: None,
            screens: self.screens.clone(),
            wifi_udids: self.wifi_udids.clone(),
        }
    }

    /// Canonical UDID if `query` matches (case-insensitively) a device already known from `state.json`.
    pub(crate) fn known_udid(&self, query: &str) -> Option<String> {
        let q = query.trim();
        if q.is_empty() {
            return None;
        }
        self.wifi_udids
            .iter()
            .chain(self.screens.keys())
            .chain(self.last_udid.iter())
            .chain(self.selected_udid.iter())
            .find(|u| u.eq_ignore_ascii_case(q))
            .cloned()
    }

    /// Recorded screen size for `udid`.
    pub(crate) fn screen_for(&self, udid: Option<&str>) -> Option<ScreenSize> {
        ictl_protocol::screen_for_fields(&self.screens, self.legacy_screen, None, udid)
    }

    /// Records `udid`'s screen size and marks `udid` as the last ready device; returns whether anything changed.
    pub(crate) fn record_screen(&mut self, udid: &str, size: ScreenSize) -> bool {
        let key =
            self.screens.keys().find(|k| k.eq_ignore_ascii_case(udid)).cloned().unwrap_or_else(|| udid.to_owned());
        let changed = self.screens.get(&key) != Some(&size) || self.last_udid.as_deref() != Some(udid);
        self.screens.insert(key, size);
        self.last_udid = Some(udid.to_owned());
        self.legacy_screen = None;
        changed
    }

    /// Case-insensitive check for whether `udid` has Wi-Fi control enabled.
    pub(crate) fn wifi_enabled(&self, udid: &str) -> bool {
        self.wifi_udids.iter().any(|u| u.eq_ignore_ascii_case(udid))
    }

    /// Case-insensitive check for whether `udid` is blocked after a Wi-Fi identity mismatch.
    pub(crate) fn wifi_is_blocked(&self, udid: &str) -> bool {
        self.wifi_blocked.iter().any(|u| u.eq_ignore_ascii_case(udid))
    }

    pub(crate) fn set_wifi(&mut self, udid: &str, on: bool) {
        self.wifi_udids.retain(|u| !u.eq_ignore_ascii_case(udid));
        if on {
            self.wifi_udids.insert(udid.to_owned());
        }
        self.wifi_blocked.retain(|u| !u.eq_ignore_ascii_case(udid));
    }

    pub(crate) fn block_wifi_udid(&mut self, udid: &str) -> bool {
        if self.wifi_is_blocked(udid) {
            return false;
        }
        let key =
            self.wifi_udids.iter().find(|u| u.eq_ignore_ascii_case(udid)).cloned().unwrap_or_else(|| udid.to_owned());
        self.wifi_blocked.insert(key)
    }

    /// Atomically persists `self` as pretty JSON to an existing directory with `0o600` permissions.
    pub(crate) fn try_save(&self, path: &Path) -> std::io::Result<()> {
        if self.save_blocked {
            return Err(std::io::Error::other("refusing to overwrite state.json after an earlier load failure"));
        }
        let data = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        ictl_fs::write_atomic_path_existing(path, &data, 0o600)
    }

    /// Loads `state.json` safely:
    /// - `NotFound` starts with an empty state;
    /// - non-`NotFound` I/O errors are returned so callers can refuse startup rather than overwriting user state;
    /// - JSON parse errors atomically rename the corrupt file to `state.json.corrupt` (syncing its directory) before
    ///   returning an empty state; if the backup itself fails, returns `Err` instead of risking silent clobbering.
    pub(crate) fn load_checked(path: &Path) -> std::io::Result<Self> {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        match serde_json::from_slice(&bytes) {
            Ok(p) => Ok(p),
            Err(e) => {
                let backup = backup_corrupt_file(path)?;
                tracing::warn!(
                    "{}",
                    ictl_l10n::log_trf!(
                        "state.json 解析失败（已备份到 {}），按空状态启动：{e}",
                        "Parsing state.json failed (backed up to {}), starting with an empty state: {e}",
                        backup.display()
                    )
                );
                Ok(Self::default())
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn load(path: &Path) -> Self {
        match Self::load_checked(path) {
            Ok(p) => p,
            Err(e) => {
                tracing::error!(
                    "{}",
                    ictl_l10n::log_trf!(
                        "读取 state.json 失败（{}），禁止回写以免覆盖原状态：{e}",
                        "Reading state.json failed ({}), disabling writes to avoid overwriting existing state: {e}",
                        path.display()
                    )
                );
                Self { save_blocked: true, ..Self::default() }
            }
        }
    }

    pub(crate) async fn save_async(&self, path: std::path::PathBuf) {
        if let Err(e) = self.try_save_async(path).await {
            tracing::warn!("{}", ictl_l10n::log_trf!("保存 state.json 失败：{e}", "Saving state.json failed: {e}"));
        }
    }

    pub(crate) async fn try_save_async(&self, path: std::path::PathBuf) -> std::io::Result<()> {
        let snapshot = self.clone();
        tokio::task::spawn_blocking(move || snapshot.try_save(&path)).await.map_err(std::io::Error::other)?
    }
}

/// Atomically moves a corrupt JSON file beside itself as `<name>.corrupt` (or `<name>.corrupt.<unix_secs>[.<n>]`
/// when a previous backup already exists so earlier corruptions are never overwritten) and fsyncs its parent directory.
pub(crate) fn backup_corrupt_file(path: &Path) -> std::io::Result<std::path::PathBuf> {
    let base = path.file_name().ok_or_else(|| std::io::Error::other("path has no file name"))?.to_os_string();
    let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty());

    let try_move_no_clobber = |candidate: &Path| -> std::io::Result<bool> {
        match std::fs::hard_link(path, candidate) {
            Ok(()) => {
                std::fs::remove_file(path)?;
                if let Some(d) = dir {
                    ictl_fs::sync_dir(d)?;
                }
                Ok(true)
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) if matches!(e.raw_os_error(), Some(libc::EPERM | libc::EOPNOTSUPP | libc::ENOSYS | libc::EXDEV)) => {
                if candidate.try_exists()? {
                    return Ok(false);
                }
                std::fs::rename(path, candidate)?;
                if let Some(d) = dir {
                    ictl_fs::sync_dir(d)?;
                }
                Ok(true)
            }
            Err(e) => Err(e),
        }
    };

    let make_candidate = |suffix: &str| {
        let mut name = base.clone();
        name.push(suffix);
        path.with_file_name(name)
    };

    let first = make_candidate(".corrupt");
    if try_move_no_clobber(&first)? {
        return Ok(first);
    }
    let stamped = make_candidate(&format!(".corrupt.{ts}"));
    if try_move_no_clobber(&stamped)? {
        return Ok(stamped);
    }
    for n in 1u32..=1000 {
        let candidate = make_candidate(&format!(".corrupt.{ts}.{n}"));
        if try_move_no_clobber(&candidate)? {
            return Ok(candidate);
        }
    }
    let fallback = make_candidate(&format!(".corrupt.{ts}.{}", uuid::Uuid::new_v4()));
    if try_move_no_clobber(&fallback)? {
        return Ok(fallback);
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "could not allocate unique .corrupt backup name"))
}
