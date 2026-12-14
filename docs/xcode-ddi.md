# The Developer Disk Image from your own Xcode

To control an iPhone, the phone must mount Apple's **Developer Disk Image** (DDI). This fork
does not download it and does not include it. You take it from **your own copy of Xcode**, one
time, and put it in one folder. A script then puts the files where the daemon reads them.

## 1. Check the Xcode license first

Xcode and the Developer Disk Image are Apple's software. When you download Xcode, you accept
Apple's **Xcode and Apple SDKs Agreement**. That agreement, not this project, says what you may
do with them.

Before you continue:

- Read the agreement. Apple shows it when you download Xcode and when you open it the first
  time.
- Make sure that **your use is allowed**: the computer that you use it on, and what you use the
  disk image for (for example, developing and testing on your own iPhone).
- Use only a copy of Xcode that **you downloaded from Apple yourself**, with your own Apple
  account.
- **Do not share** the files that you take out of Xcode, and do not upload them anywhere.

If you are not sure that your use is allowed, stop here. This project is not affiliated with
Apple, and this guide is not legal advice. The script asks you to confirm this before it writes
anything.

## 2. Put the Xcode files in one folder

Make this folder:

```sh
mkdir -p ~/Downloads/CrownOS-Xcode
```

Then put **one** of these in it. The first way is the quickest.

### Way A: from a Mac that has Xcode (recommended)

1. On the Mac, install Xcode from the App Store or from
   [developer.apple.com/xcode](https://developer.apple.com/xcode/), and open it one time. Xcode
   then installs its device support.
2. Copy this folder of the Mac to a USB stick (or another way to move files):

   ```
   /Library/Developer/DeveloperDiskImages/iOS_DDI/Restore
   ```

   If it does not exist, copy this file instead:

   ```
   /Library/Developer/CoreDevice/CandidateDDIs/iOS_DDI.dmg
   ```

3. On the Linux computer, put the `Restore` folder (or `iOS_DDI.dmg`) in
   `~/Downloads/CrownOS-Xcode/`.

On a Mac that also runs CrownOS (dual boot), do steps 1 and 2 in macOS.

### Way B: the Xcode download, on Linux

1. Sign in at [developer.apple.com/download](https://developer.apple.com/download/applications/)
   with your Apple account and download Xcode. The file is `Xcode_<version>.xip`, several GB.
2. Put the `.xip` file in `~/Downloads/CrownOS-Xcode/`.

The script reads the `.xip` as a stream and keeps only the disk image. It finds the image in the
package `Xcode.app/Contents/Resources/Packages/XcodeSystemResources_Full.pkg`. If you already
have that package, you can put only it in the folder instead of the `.xip`.

## 3. Run the script

You need Python 3, and for a `.dmg` or `.xip` also `bsdtar` (libarchive) and `7z` (7-Zip):

```sh
# Arch / CrownOS
sudo pacman -S --needed python libarchive 7zip
# Debian / Ubuntu
sudo apt install python3 libarchive-tools 7zip
```

Then:

```sh
python3 scripts/extract-ddi-from-xcode.py
```

It shows the license notice and asks you to confirm. It then checks each file against Apple's
SHA-384 digests and writes the disk image to
`~/.local/share/iphone-control/ddi/` (`ddi/personalized/` for iOS 17–18). After that, you can
delete the files in `~/Downloads/CrownOS-Xcode/`.

Options: `--input DIR` for another folder, `--output DIR` for another place (then set
`ICTL_DDI_DIR` to it), and `--yes` if you already confirmed the notice.

## 4. After a big iOS update

A new iOS version can need a newer disk image. When the phone does not mount it any more, the
daemon log says so. Get a newer Xcode and do steps 2 and 3 again.

## Questions

**Why not download it for me?** The disk image is Apple's file. Other projects get it from a
community mirror that copies Apple's files. This fork does not use one: you get the file from
Apple, under your own agreement with Apple.

**Is my phone safe?** The phone checks Apple's signature on the disk image (personalization by
Apple's signing server) before it mounts it, so a changed file does not mount.
