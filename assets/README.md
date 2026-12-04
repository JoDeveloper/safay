# Assets

| File | Use |
|---|---|
| `icon.png` | App icon, exported from the design master; re-export rather than edit the PNG |
| `android/` | Android adaptive launcher icon layers, derived from `icon.png` by `scripts/mobile_icons.py`; run it again after the icon changes |
| `ios/` | The iOS app icon, edge to edge without transparency, derived from `icon.png` by `scripts/mobile_icons.py` |
| `windows/` | The Windows title bar's mark (`mark.png`) and the executable's icon (`icon.ico`), derived from `icon.png` by `scripts/windows_icons.py` |
| `menubar-template.svg` | Menu bar icon (template image, tinted by the system, shown at 18 × 18 pt) |
| `fonts/AtkinsonHyperlegibleMono-*` | Verification-code font, Braille Institute / Applied Design Works, SIL OFL 1.1 (license alongside) |
| `brands/` | Backup-location marks; see [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) |

Fonts and icons are registered locally through NSH's asset system; nothing is downloaded at run time.
