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

## If something goes wrong

- **The workflow failed before the release was created:** fix the problem, then move the tag to the fixed commit:
  ```sh
  git tag -d vX.Y.Z && git push origin :refs/tags/vX.Y.Z
  git tag -a vX.Y.Z -m "P6 File Manager vX.Y.Z" && git push origin vX.Y.Z
  ```
  Delete the draft release first if one was created.
- **A bad release was already published:** never replace its files. Publish a new PATCH version with the fix, and mark the bad release as a pre-release or add a warning to its notes.

## Not set up yet

- **Windows code signing.** Without a certificate, SmartScreen warns on first download (explained in INSTALL.md). Add the certificate as repository secrets and configure `bundle.windows` signing in `tauri.conf.json` when one is available.
- **Automatic updates.** Generate a key pair with `pnpm tauri signer generate`, keep the private key secret, and store it as the `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` secrets. The release workflow already passes them through.
