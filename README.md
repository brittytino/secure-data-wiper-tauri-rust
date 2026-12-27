# Lastwrite

Erase a drive, and prove it. A free desktop app for Windows, macOS and Linux that overwrites a whole drive, reads every byte back to check it, and gives you a signed report. It also erases single files and overwrites free space.

![Lastwrite erasing a drive](site/public/shots/erasing-light.webp)

**[Download the latest release](https://github.com/brittytino/secure-data-wiper-tauri-rust/releases/latest)**

> This project was called SecureWipe. That version only simulated a wipe. If you have one of its certificates, the data is still on the drive.

## What it does

- **Drives.** Unmounts the drive, overwrites it from the first sector to the last (zeros, random data, or three passes), then compares every byte. Bad sectors and drives that lie about saving are reported.
- **Files and folders.** Overwrites, checks, renames and deletes. Links are removed, not followed.
- **Free space.** Fills it with random data and releases it, for files you deleted earlier.
- **Reports.** Signed with an Ed25519 key that belongs to the installation, saved as JSON or PDF. The app and the website can both check that a report was not edited.

The drive the system runs from is locked. Before anything is written, the drive's model, serial number and size are compared again with what you picked.

## What it cannot do

- **Reach spare areas.** SSDs, USB sticks and SD cards keep some flash that software cannot address, and hard disks retire bad sectors. For secrets, also use the maker's secure-erase tool, or destroy the drive.
- **Purge.** A drive erase follows what NIST SP 800-88 describes as Clear. It is not Purge, and nobody has certified this app.
- **Prove who signed.** A valid signature shows a report has not changed. Compare the key with the one the sender gives you.

## How it is built

| Path | What |
| --- | --- |
| `src-tauri/engine` | The erase engine in Rust, with one file per operating system in `src/platform` |
| `src-tauri/src` | The Tauri shell. For drives it starts a second copy of itself with administrator rights, which only erases |
| `src` | The app's interface, in Vue |
| `site` | The website, with the 3D drive in three.js |

You need Node 22, Rust, and [Tauri's system libraries](https://tauri.app/start/prerequisites/).

```sh
npm install
npm run tauri dev                 # the app
npm run tauri build               # installers for this system
cd src-tauri && cargo test -p lastwrite-engine --lib

npm --prefix site install
npm --prefix site run dev         # the website
```

Every push is tested on all three systems. That includes `engine/tests/disk_image.rs`, which creates a disk image, formats and mounts it, erases it and inspects the result. It is meant for CI machines and does nothing unless told to.

## Releasing

Set the version in `package.json`, `src-tauri/Cargo.toml`, `src-tauri/engine/Cargo.toml` and `src-tauri/tauri.conf.json`, update `RELEASE_NOTES.md`, and merge to `main`. The workflow builds every package and publishes the release, unless that version already has one. The website's buttons always point to the latest one.

## The website on Vercel

[Import the repository](https://vercel.com/new/import?s=https://github.com/brittytino/secure-data-wiper-tauri-rust) and deploy. `vercel.json` has all the settings.

## License

[MIT](LICENSE)
