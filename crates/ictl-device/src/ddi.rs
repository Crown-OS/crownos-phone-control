//! The Developer Disk Image (DDI) of iOS 27 and later.
//!
//! The DDI is Apple's file, so this fork never downloads it. Each user takes it from their own
//! copy of Xcode with `scripts/extract-ddi-from-xcode.py` (see `docs/xcode-ddi.md`). The script
//! writes it to the data directory (`ddi/`), or `ICTL_DDI_DIR` names another directory. The layout is the `Restore` directory that
//! `Cryptex1Assets::load` reads: `BuildManifest.plist` and the payloads under fixed names.

use std::path::{Path, PathBuf};

use crate::{DeviceError, Result};

/// Where the steps to get the DDI from Xcode are written down.
pub const GUIDE: &str = "docs/xcode-ddi.md";

/// Shown wherever control works (status, doctor, setup, the viewer, the daemon log): the DDI is Apple's file, taken
/// from the user's own Xcode, so its license decides what it may be used for.
pub fn xcode_eula_notice() -> &'static str {
    ictl_l10n::tr!(
        "请确认 Xcode 许可协议（EULA）是否允许你的具体用途：开发者镜像来自你自己的 Xcode，按它的条款使用。",
        "Please verify the Xcode license (EULA) for your specific use case: the developer disk image comes from your own copy of Xcode and is used under its terms."
    )
}

const BUILD_MANIFEST: &str = "BuildManifest.plist";

/// The files of the cryptex image, mounted through cryptexd over the CoreDevice tunnel.
pub const FILES: [&str; 5] =
    ["BuildManifest.plist", "Image.dmg", "Image.dmg.trustcache", "Image.dmg.cryptex_info", "Image.dmg.root_hash"];

/// A required file exists and is non-empty (rejects zero-byte truncated files).
fn file_present(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
}

/// `BuildManifest.plist` parses as a plist dictionary.
fn valid_manifest(path: &Path) -> bool {
    plist::Value::from_file(path).ok().and_then(plist::Value::into_dictionary).is_some()
}

/// Whether `dir` holds every file of `files`, with a readable build manifest.
pub fn cache_complete(dir: &Path, files: &[&str]) -> bool {
    files.iter().all(|f| file_present(&dir.join(f))) && valid_manifest(&dir.join(BUILD_MANIFEST))
}

/// The DDI directory, when it is complete. It is never changed or deleted: the files are the user's own.
pub fn require_complete(dir: &Path, files: &[&str]) -> Result<PathBuf> {
    let missing: Vec<&str> = files.iter().copied().filter(|f| !file_present(&dir.join(f))).collect();
    if missing.is_empty() && valid_manifest(&dir.join(BUILD_MANIFEST)) {
        return Ok(dir.to_owned());
    }
    let what = if missing.is_empty() { vec![BUILD_MANIFEST] } else { missing };
    Err(DeviceError::Io(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        ictl_l10n::trf!(
            "开发者镜像目录（{}）里缺少或损坏 {}。请从你自己的 Xcode 提取开发者镜像：见 {}",
            "The developer disk image in {} is missing or damaged: {}. Take it from your own copy of Xcode: see {}",
            dir.display(),
            what.join(ictl_l10n::tr!("、", ", ")),
            GUIDE
        ),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(dir: &Path) {
        let mut dict = plist::Dictionary::new();
        dict.insert("ProductBuildVersion".into(), "22A1".into());
        plist::Value::Dictionary(dict).to_file_xml(dir.join(BUILD_MANIFEST)).unwrap();
    }

    #[test]
    fn a_complete_directory_needs_all_five_files_and_a_readable_manifest() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        manifest(dir);
        for f in &FILES[1..4] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        assert!(!cache_complete(dir, &FILES));
        let e = require_complete(dir, &FILES).unwrap_err().to_string();
        assert!(e.contains("Image.dmg.root_hash") && e.contains(GUIDE), "{e}");
        std::fs::write(dir.join(FILES[4]), b"x").unwrap();
        assert!(cache_complete(dir, &FILES));
        assert!(require_complete(dir, &FILES).is_ok());
    }

    #[test]
    fn empty_files_and_damaged_manifests_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        for f in &FILES {
            std::fs::write(dir.join(f), b"").unwrap();
        }
        assert!(!cache_complete(dir, &FILES));
        for f in &FILES {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        std::fs::write(dir.join(BUILD_MANIFEST), b"<html>502 Bad Gateway</html>").unwrap();
        let e = require_complete(dir, &FILES).unwrap_err().to_string();
        assert!(e.contains(BUILD_MANIFEST), "{e}");
        manifest(dir);
        assert!(require_complete(dir, &FILES).is_ok());
    }
}
