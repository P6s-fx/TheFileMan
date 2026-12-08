## Why

<!-- What problem does this solve? Link the issue and the section of docs/ it implements. -->

## What changed

<!-- A short summary. The diff shows the details. -->

## Checks

- [ ] Docs updated if behaviour changed (`docs/` is the spec)
- [ ] `pnpm typecheck` and `pnpm build` pass (bundle under 100 KB)
- [ ] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass
- [ ] Works with the keyboard only; new shortcuts are in the F1 sheet
- [ ] No new dependency, or its licence is named here (no GPL/AGPL) and `THIRD-PARTY-NOTICES.md` is refreshed
- [ ] Every commit is signed off (`git commit -s`)
