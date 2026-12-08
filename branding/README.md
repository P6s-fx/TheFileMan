# P6 File Manager logo

| File | Use |
| --- | --- |
| `p6-logo.png` | Main logo, transparent, 1024 × 1024. Same image as `src-tauri/icons/app-icon.png`. |
| `p6-logo-white-bg.png` | Logo on a white background, for places that do not show transparency. |
| `p6-logo-original.png` | Original artwork before clean-up (stray pixels removed, trimmed and centred). |

Regenerate every app icon size after changing the logo:

```
pnpm tauri icon src-tauri/icons/app-icon.png
```

Then delete the `android/`, `ios/` and `64x64.png` outputs that the command adds; P6 does not ship them.

The code is MIT licensed, but the "P6 File Manager" and "P6s" names and this logo are P6s trademarks. A fork must use its own name and logo.
