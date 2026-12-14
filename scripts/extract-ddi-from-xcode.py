#!/usr/bin/env python3
"""Take the Developer Disk Image (DDI) out of your own copy of Xcode.

The DDI is Apple's file. This fork never downloads it: you get Xcode from Apple yourself, put it
(or the DDI part of it) in one folder, and this script writes the files that the daemon mounts.
Read docs/xcode-ddi.md first. You alone are responsible for your use of Xcode under its license.

Put ONE of these in the input folder (default: ~/Downloads/CrownOS-Xcode):

  Restore/        the folder /Library/Developer/DeveloperDiskImages/iOS_DDI/Restore of a Mac
                  that has opened Xcode once (the quickest way, and no big download)
  iOS_DDI.dmg     /Library/Developer/CoreDevice/CandidateDDIs/iOS_DDI.dmg of such a Mac,
                  or the same file from inside Xcode.app (needs 7z)
  Xcode_*.xip     the Xcode download from developer.apple.com (needs bsdtar and 7z; it reads
                  several GB, and keeps only the DDI)
  XcodeSystemResources_Full.pkg
                  the package in Xcode.app/Contents/Resources/Packages that installs the DDI

The result goes to ${XDG_DATA_HOME:-~/.local/share}/iphone-control/ddi (the cryptex image) and
ddi/personalized (the image of iOS 17-18), or to --output.

Only the standard library is used. Each payload is checked against the SHA-384 digest in
Apple's build manifest before it is written.
"""

from __future__ import annotations

import argparse
import hashlib
import lzma
import os
import plistlib
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import BinaryIO, Iterator

DEFAULT_INPUT = Path.home() / "Downloads" / "CrownOS-Xcode"
GUIDE = "docs/xcode-ddi.md"

# The manifest key that marks a variant, and each payload key -> the fixed file name the daemon reads.
VARIANTS = {
    "cryptex": (
        "Cryptex1,GenericDmg",
        {
            "Cryptex1,GenericDmg": "Image.dmg",
            "Cryptex1,GenericTrustCache": "Image.dmg.trustcache",
            "Cryptex1,CryptexInfoPlist": "Image.dmg.cryptex_info",
            "Cryptex1,GenericVolume": "Image.dmg.root_hash",
        },
    ),
    "personalized": (
        "PersonalizedDMG",
        {"PersonalizedDMG": "Image.dmg", "LoadableTrustCache": "Image.dmg.trustcache"},
    ),
}

LICENSE_NOTICE = """\
Before you continue:
  * Xcode and the Developer Disk Image are Apple's software, under the Xcode and Apple SDKs
    license agreement that you accepted when you downloaded Xcode.
  * Read that agreement and make sure that your use is allowed: which computer you run it on,
    and what you use the disk image for. If you are not sure, do not continue.
  * Use only a copy of Xcode that you downloaded from Apple yourself. Do not share the files
    that this script writes.
This project is not affiliated with Apple, and this is not legal advice."""


class ExtractError(Exception):
    pass


def default_output() -> Path:
    data_home = os.environ.get("XDG_DATA_HOME") or str(Path.home() / ".local" / "share")
    return Path(data_home) / "iphone-control" / "ddi"


def need(tool: str) -> str:
    path = shutil.which(tool)
    if path is None:
        raise ExtractError(f"'{tool}' is not installed. Install it and run the script again.")
    return path


def seven_zip() -> str:
    for tool in ("7z", "7zz"):
        if shutil.which(tool):
            return tool
    raise ExtractError("7-Zip ('7z' or '7zz') is not installed. Install it and run the script again.")


# --- Finding the Restore directory -------------------------------------------------------------


def manifest_dirs(root: Path) -> Iterator[Path]:
    """Directories under `root` with a BuildManifest.plist that describes a DDI."""
    for manifest in sorted(root.rglob("BuildManifest.plist")):
        try:
            identities = plistlib.loads(manifest.read_bytes()).get("BuildIdentities", [])
        except (plistlib.InvalidFileException, ValueError, OSError):
            continue
        markers = {marker for marker, _ in VARIANTS.values()}
        if any(markers & set(identity.get("Manifest", {})) for identity in identities):
            yield manifest.parent


def unpack_dmg(dmg: Path, work: Path) -> Path:
    """Unpacks a disk image with 7-Zip and returns the Restore directory in it.

    Some images hold a partition image (APFS or HFS+) instead of files, so a second pass
    unpacks the largest one."""
    tool = seven_zip()
    first = work / "dmg"
    run([tool, "x", "-y", f"-o{first}", str(dmg)])
    found = next(manifest_dirs(first), None)
    if found:
        return found
    inner = sorted((p for p in first.rglob("*") if p.is_file()), key=lambda p: p.stat().st_size)
    if inner:
        second = work / "volume"
        run([tool, "x", "-y", f"-o{second}", str(inner[-1])])
        found = next(manifest_dirs(second), None)
        if found:
            return found
    raise ExtractError(f"{dmg.name} holds no Restore/BuildManifest.plist. Is it the iOS_DDI.dmg of Xcode?")


def pbzx_chunks(stream: BinaryIO) -> Iterator[bytes]:
    """Decodes the rest of Apple's pbzx stream, after its 4-byte magic, chunk by chunk."""
    stream.read(8)
    while True:
        header = stream.read(16)
        if not header:
            return
        if len(header) != 16:
            raise ExtractError("the file ends in the middle of a chunk; is the download complete?")
        _, size = struct.unpack(">QQ", header)
        chunk = stream.read(size)
        if len(chunk) != size:
            raise ExtractError("the file ends in the middle of a chunk; is the download complete?")
        yield lzma.decompress(chunk) if chunk.startswith(b"\xfd7zXZ\x00") else chunk


def unpack_member(archive: Path, member: str, out: Path, patterns: list[str]) -> bool:
    """Streams the cpio `member` of a xar archive (.xip or .pkg) into `out`, keeping only `patterns`.

    The member is pbzx (a .xip, newer packages) or anything that bsdtar reads (gzip cpio).
    Returns whether the archive could be read to its end."""
    bsdtar = need("bsdtar")
    reader = subprocess.Popen([bsdtar, "-xOf", str(archive), member], stdout=subprocess.PIPE)
    includes = [arg for pattern in patterns for arg in ("--include", pattern)]
    writer = subprocess.Popen(
        [bsdtar, "-x", "-f", "-", "-C", str(out), *includes], stdin=subprocess.PIPE, stderr=subprocess.DEVNULL
    )
    assert reader.stdout is not None and writer.stdin is not None
    try:
        magic = reader.stdout.read(4)
        if magic == b"pbzx":
            for chunk in pbzx_chunks(reader.stdout):
                writer.stdin.write(chunk)
        else:
            writer.stdin.write(magic)
            shutil.copyfileobj(reader.stdout, writer.stdin, 1 << 20)
    except BrokenPipeError:
        pass
    finally:
        writer.stdin.close()
        reader.stdout.close()
    # bsdtar also fails when a pattern matches nothing, so only the reader's result counts.
    read_ok = reader.wait() == 0
    writer.wait()
    return read_ok


def restore_in(out: Path, work: Path) -> Path | None:
    """The Restore directory in unpacked files, from a folder or from an iOS_DDI.dmg."""
    found = next(manifest_dirs(out), None)
    if found:
        return found
    dmgs = sorted(out.rglob("iOS_DDI.dmg"))
    return unpack_dmg(dmgs[0], work) if dmgs else None


def unpack_pkg(pkg: Path, work: Path) -> Path | None:
    """Takes the iOS DDI out of Xcode's XcodeSystemResources package."""
    bsdtar = need("bsdtar")
    listing = subprocess.run([bsdtar, "-tf", str(pkg)], capture_output=True, text=True)
    payloads = [m for m in listing.stdout.splitlines() if m == "Payload" or m.endswith("/Payload")]
    out = work / f"pkg-{pkg.stem}"
    out.mkdir()
    for payload in payloads:
        if not unpack_member(pkg, payload, out, ["*iOS_DDI*"]):
            raise ExtractError(f"bsdtar could not read {pkg.name}")
    return restore_in(out, work)


def unpack_xip(xip: Path, work: Path) -> Path:
    """Streams Xcode out of a .xip and keeps only the parts that hold the iOS DDI."""
    seven_zip()
    print(f"Reading {xip.name}. This takes several minutes; only the disk image is kept.")
    out = work / "xip"
    out.mkdir()
    patterns = ["*iOS_DDI.dmg", "*iOS_DDI/Restore/*", "*/Resources/Packages/XcodeSystemResources*.pkg"]
    read_ok = unpack_member(xip, "Content", out, patterns)
    found = next(manifest_dirs(out), None) or restore_in(out, work)
    if found:
        return found
    if not read_ok:
        raise ExtractError(f"bsdtar could not read {xip.name}. Is the download complete?")
    for pkg in sorted(out.rglob("XcodeSystemResources*.pkg"), key=lambda p: "Full" not in p.name):
        print(f"Opening {pkg.name}")
        found = unpack_pkg(pkg, work)
        if found:
            return found
    raise ExtractError(f"{xip.name} holds no iOS developer disk image. Is it a full Xcode download (15 or later)?")


def find_restore(input_dir: Path, work: Path) -> Path:
    if not input_dir.is_dir():
        raise ExtractError(f"{input_dir} does not exist. Make it and put Xcode's files in it ({GUIDE}).")
    found = next(manifest_dirs(input_dir), None)
    if found:
        print(f"Using the Restore folder {found}")
        return found
    dmgs = sorted(input_dir.glob("*.dmg"))
    if dmgs:
        print(f"Unpacking {dmgs[0].name}")
        return unpack_dmg(dmgs[0], work)
    xips = sorted(input_dir.glob("*.xip"))
    if xips:
        return unpack_xip(xips[-1], work)
    pkgs = sorted(input_dir.glob("XcodeSystemResources*.pkg"))
    if pkgs:
        print(f"Opening {pkgs[0].name}")
        found = unpack_pkg(pkgs[0], work)
        if found:
            return found
        raise ExtractError(f"{pkgs[0].name} holds no iOS developer disk image")
    raise ExtractError(f"{input_dir} has no Restore folder, .dmg, .pkg or .xip of Xcode. See {GUIDE}.")


# --- Writing the variants ----------------------------------------------------------------------


def write_variant(restore: Path, manifest: dict, manifest_format, name: str, target: Path) -> bool:
    """Writes one variant under fixed file names. Returns False when the DDI has no such variant."""
    marker, payloads = VARIANTS[name]
    identities = [i for i in manifest["BuildIdentities"] if marker in i.get("Manifest", {})]
    if not identities:
        return False
    staging = target.with_name(f".{target.name}.new")
    shutil.rmtree(staging, ignore_errors=True)
    staging.mkdir(parents=True)
    for key, fixed_name in payloads.items():
        entries = [i["Manifest"][key] for i in identities if key in i["Manifest"]]
        if not entries:
            raise ExtractError(f"{name}: the build manifest declares no {key}")
        source = restore / entries[0]["Info"]["Path"]
        if not source.is_file():
            raise ExtractError(f"{name}: {source} is missing")
        data = source.read_bytes()
        if hashlib.sha384(data).digest() not in [entry.get("Digest") for entry in entries]:
            raise ExtractError(f"{name}: {source.name} does not match Apple's digest; the copy is damaged")
        (staging / fixed_name).write_bytes(data)
        for identity in manifest["BuildIdentities"]:
            entry = identity.get("Manifest", {}).get(key)
            if entry is not None:
                entry["Info"]["Path"] = fixed_name
    (staging / "BuildManifest.plist").write_bytes(plistlib.dumps(manifest, fmt=manifest_format))
    target.mkdir(parents=True, exist_ok=True)
    for item in staging.iterdir():
        os.replace(item, target / item.name)
    staging.rmdir()
    return True


def write_ddi(restore: Path, output: Path) -> list[str]:
    raw = (restore / "BuildManifest.plist").read_bytes()
    fmt = plistlib.FMT_BINARY if raw.startswith(b"bplist") else plistlib.FMT_XML
    written = []
    # The cryptex files go in `output` itself, the personalized ones in a folder beside them, as the daemon reads them.
    for name, target in (("cryptex", output), ("personalized", output / "personalized")):
        if write_variant(restore, plistlib.loads(raw), fmt, name, target):
            written.append(f"{name}: {target}")
    if not written:
        raise ExtractError("the build manifest describes no cryptex or personalized image")
    return written


def run(command: list[str]) -> None:
    result = subprocess.run(command, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    if result.returncode != 0:
        raise ExtractError(f"{Path(command[0]).name} failed: {result.stderr.strip()[-400:]}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--input", type=Path, default=DEFAULT_INPUT, help=f"default: {DEFAULT_INPUT}")
    parser.add_argument("--output", type=Path, default=default_output(), help="default: %(default)s")
    parser.add_argument("--yes", action="store_true", help="I have read the notice and checked the Xcode license")
    args = parser.parse_args()

    print(LICENSE_NOTICE, end="\n\n")
    if not args.yes:
        answer = input("Have you checked that the Xcode license allows your use? [y/N] ").strip().lower()
        if answer not in ("y", "yes"):
            print("Stopped. Nothing was written.")
            return 1

    try:
        with tempfile.TemporaryDirectory(prefix="ddi-from-xcode-") as work:
            restore = find_restore(args.input.expanduser(), Path(work))
            written = write_ddi(restore, args.output.expanduser())
    except ExtractError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    print("Done. The developer disk image is in place:")
    for line in written:
        print(f"  {line}")
    print("You can now delete the Xcode files from the input folder.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
