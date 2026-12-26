Lastwrite overwrites a drive, reads every byte back to check it, and gives you a signed report.

**This is the first version that erases anything.** Earlier code in this repository, named SecureWipe, only simulated a wipe and produced a certificate for it. If you relied on one of those certificates, the data is still on the drive.

**Fixed in 1.0.1.** The `.AppImage` files in 1.0.0 contained a packaging tool instead of Lastwrite. If you downloaded one, use the file below. The other 1.0.0 files were correct.

| System | File |
| --- | --- |
| Windows 10 and 11 | `lastwrite-windows-x64.exe`, or `.msi` for managed installs. `windows-arm64` for Snapdragon PCs |
| macOS 10.15 and later, Intel and Apple silicon | `lastwrite-macos.dmg` |
| Debian, Ubuntu, Mint | `lastwrite-linux-x64.deb` |
| Fedora, openSUSE | `lastwrite-linux-x64.rpm` |
| Other Linux | `lastwrite-linux-x64.AppImage` |

Linux files are also built for `arm64`. `SHA256SUMS.txt` lists the checksums.

**First start.** These files are not signed with a paid developer certificate, so the system will warn you.
- Windows: choose **More info**, then **Run anyway**.
- macOS: open the app once, then go to **System Settings > Privacy & Security** and choose **Open Anyway**.

**Limits**
- It cannot erase the drive the computer is running from. Connect that drive to another computer.
- SSDs and flash drives keep spare areas that no software can address. For those, also use the maker's secure-erase tool, or destroy the drive.
