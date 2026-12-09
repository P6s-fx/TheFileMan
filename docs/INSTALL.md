# Installing P6 File Manager

Download the latest version from **[Releases](https://github.com/P6s-fx/TheFileMan/releases/latest)**. Every release has installers for Windows and Linux, and a `SHA256SUMS.txt` file to check them.

Requirements: Windows 10 or 11 (64-bit), or a 64-bit Linux desktop (Ubuntu 22.04+, Debian 12+, Fedora 39+ or similar). About 30 MB of disk space for the app; the search index grows with the folders you choose to index.

## Windows

1. Download **`P6.File.Manager_<version>_x64-setup.exe`** (recommended). The `.msi` is for IT departments that deploy with Group Policy or Intune.
2. Run it. It installs for your user account only, so no administrator rights are needed.
3. **"Windows protected your PC" (SmartScreen):** P6 is not code-signed yet, so Windows shows this warning for new downloads. Check the download (below), then click **More info → Run anyway**.
4. Start **P6 File Manager** from the Start menu.

The installer downloads Microsoft WebView2 if it is missing; Windows 11 already has it.

**Uninstall:** Settings → Apps → Installed apps → P6 File Manager → Uninstall. Your index and settings stay in `%LOCALAPPDATA%\p6`; delete that folder too to remove everything. AI keys are in Windows Credential Manager under `p6-file-manager`.

## Linux

Pick the format for your distribution:

| Distribution | File | Install |
| --- | --- | --- |
| Ubuntu, Debian, Mint, Pop!_OS | `.deb` | `sudo apt install ./P6.File.Manager_<version>_amd64.deb` |
| Fedora, RHEL, openSUSE | `.rpm` | `sudo dnf install ./P6.File.Manager-<version>-1.x86_64.rpm` |
| Any distribution | `.AppImage` | `chmod +x P6.File.Manager_<version>_amd64.AppImage` then run it |

API keys are stored in your desktop's keyring (GNOME Keyring or KWallet), through the Secret Service.

## Check your download

Compare the file's SHA-256 hash with the line for that file in `SHA256SUMS.txt` from the same release. They must match exactly.

Windows (PowerShell):

```powershell
Get-FileHash .\P6.File.Manager_0.8.0_x64-setup.exe -Algorithm SHA256
```

Linux:

```sh
sha256sum -c SHA256SUMS.txt --ignore-missing
```

## Updating

Download and run the newer installer; it replaces the old version and keeps your index and settings. Automatic updates are planned (see the [roadmap](04-ROADMAP.md)).

## First steps

1. Press **F1** to see every keyboard shortcut.
2. Open the **Index** tab on the right and index the folders you search most often. A whole drive is fine; P6 only re-reads files that change.
3. Search with Ctrl+F, or ask the **Chat** tab. Add a free AI key (Gemini, OpenRouter or Groq) or a local model in Settings → AI.

Problems? Open an [issue](https://github.com/P6s-fx/TheFileMan/issues).
