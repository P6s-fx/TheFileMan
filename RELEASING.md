# Versioning and releases

For maintainers. Users only need [docs/INSTALL.md](docs/INSTALL.md).

## Version numbers

P6 follows [Semantic Versioning](https://semver.org): `MAJOR.MINOR.PATCH`.

| Change | Bump | Example |
| --- | --- | --- |
| Bug fixes only | PATCH | 0.7.0 → 0.7.1 |
| New features, nothing removed | MINOR | 0.7.1 → 0.8.0 |
| A breaking change (index format, settings, MCP tools, CLI flags) | MAJOR | 1.4.2 → 2.0.0 |
| Test build before a release | pre-release suffix | 0.8.0-beta.1 |

Before 1.0, MINOR may also carry breaking changes; say so in the changelog. **1.0.0** ships when the exit criteria of every phase in [docs/04-ROADMAP.md](docs/04-ROADMAP.md) are met, including hand checks on a clean Windows 11 and Ubuntu machine.

The version lives in three files and they must match:
- `package.json` → `"version"`
- `src-tauri/Cargo.toml` → `version`
- `src-tauri/tauri.conf.json` → `"version"` (what the installers and the About screen show)

## Making a release

1. **Update the version** in the three files above.
2. **Update `CHANGELOG.md`.** Rename `[Unreleased]` to `[x.y.z] - YYYY-MM-DD`, add a fresh empty `[Unreleased]` above it, and update the compare links at the bottom.
3. **Refresh the notices** if dependencies changed: `node scripts/notices.mjs`.
4. **Check locally:**
   ```sh
   pnpm typecheck && pnpm build
   cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
   ```
5. **Commit, tag and push:**
   ```sh
   git add -A
   git commit -s -m "Release vX.Y.Z"
   git tag -a vX.Y.Z -m "P6 File Manager vX.Y.Z"
   git push origin main
   git push origin vX.Y.Z
   ```
6. **Wait for the Release workflow** (Actions tab, about 20–30 minutes). It runs the tests again, builds Windows (NSIS, MSI) and Linux (AppImage, deb, rpm) installers, creates a **draft** release with them, and adds `SHA256SUMS.txt`.
7. **Review and publish the draft** on the Releases page: check the assets are all there, paste the changelog section into the notes, then press **Publish release**. A tag with a hyphen (`v0.8.0-beta.1`) is marked as a pre-release automatically.

8. **Release notes go out by themselves.** Publishing runs the **Release notes** workflow, which sends that version's `CHANGELOG.md` section and its downloads to the release service (`server/`, docs/07-UPDATES.md). P6 then shows the update notice, and the website lists the version. If a note needs fixing, edit `CHANGELOG.md` and run that workflow again for the tag.

## If something goes wrong

- **The workflow failed before the release was created:** fix the problem, then move the tag to the fixed commit:
  ```sh
  git tag -d vX.Y.Z && git push origin :refs/tags/vX.Y.Z
  git tag -a vX.Y.Z -m "P6 File Manager vX.Y.Z" && git push origin vX.Y.Z
  ```
  Delete the draft release first if one was created.
- **A bad release was already published:** never replace its files. Publish a new PATCH version with the fix, and mark the bad release as a pre-release or add a warning to its notes.

## Not set up yet (B5: needs the owner)

Both items need something only the owner can hold: a certificate, and a private key. The steps are below; the code side is small and is done once the owner has them.

### 1. Updater signing key (free, 10 minutes)

The updater refuses any update that is not signed with this key, so it must never leak or be lost (losing it means users must reinstall by hand once).

1. On your own computer, outside the repository:
   ```
   pnpm tauri signer generate -w "%USERPROFILE%\.tauri\p6-updater.key"
   ```
   Choose a strong password when asked. This writes the private key (`p6-updater.key`) and the public key (`p6-updater.key.pub`).
2. Back up the private key and its password somewhere safe and offline (a password manager is fine).
3. In GitHub → repository Settings → Secrets and variables → Actions, add:
   - `TAURI_SIGNING_PRIVATE_KEY`: the full contents of `p6-updater.key`;
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: its password.
4. Send the maintainer the **public** key (`.pub`) only. The code change then adds `tauri-plugin-updater`, puts the public key in `tauri.conf.json` (`plugins.updater.pubkey`), points it at `https://github.com/P6s-fx/TheFileMan/releases/latest/download/latest.json`, turns on `bundle.createUpdaterArtifacts`, and adds the "Check for updates" setting (off switch; ask before installing).

### 2. Windows code signing (costs money or an application)

Without it, Windows shows "Unknown publisher" and SmartScreen warns on first download (explained in INSTALL.md). Signing replaces "Unknown publisher" with a verified name. SmartScreen still warns until the signed file has built up download reputation; since 2024 an EV certificate no longer skips that.

Routes for a maintainer in India (checked 2026-12):
1. **SignPath Foundation** (free for open source). Requirements: an OSI license (MIT is fine), builds from GitHub Actions, MFA on the accounts, and a published code-signing policy. The publisher shown is "SignPath Foundation", not P6s.
2. **Certum Open Source Code Signing** (about €69 a year with the SimplySign cloud key, more with a card reader). It is issued to the maintainer as an individual, so the publisher shown is "Param Suthar". The cloud key signs from CI.
3. **OV certificate** (Sectigo, SSL.com, GlobalSign, DigiCert; roughly US$200–500 a year). The key must live on a hardware token or a cloud HSM (for example SSL.com eSigner). For a company name, register the business first (GST/Udyam) so the CA can verify "P6s".
4. **Microsoft Store** (individual developer registration is free). An MSIX submitted to the Store is re-signed by Microsoft and installs without SmartScreen warnings. Users who download the MSI from GitHub still need one of the routes above.
5. **Azure Artifact Signing** (formerly Trusted Signing, about US$10 a month): not available yet for individuals or companies in India; revisit later.

Whichever route: store the credentials as repository secrets, sign in the release workflow (`bundle.windows.signCommand` in `tauri.conf.json`, or `certificateThumbprint` for a local certificate), and verify with `signtool verify /pa`. Never commit a certificate, key or password.
