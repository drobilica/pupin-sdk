# pupinOS app contract

An app is a native executable and a desktop entry, normally installed in `/usr/bin` and
`/usr/share/pupinui/apps/<id>.desktop`. IDs use letters, digits, dots, underscores or hyphens.

```ini
[Desktop Entry]
Type=Application
Name=Fruit counter
Exec=/usr/bin/fruit-counter
X-Pupin-Text=true
```

`Exec` uses desktop-entry quoting. Optional `X-Pupin-Icon` points to a PNG (64 × 64 display);
`X-Pupin-Status` overrides the status id. Hidden, NoDisplay or Terminal entries are skipped.

The launcher gives one foreground app the display and keyboard at a time. Use RGB565
320 × 170 framebuffer drawing and read all keyboards; do not exclusively grab them.
Use the system theme (`pupin_gfx::theme::system()`) and wait on input, timers or engine events,
not a continuous rendering loop. Double Escape within 400 ms requests exit. Handle SIGTERM
cleanly; the launcher may terminate the app's process group after a timeout.

| Environment | Contract |
|---|---|
| `PUPINUI_APP_ID` | Effective status id (X-Pupin-Status or filename id) |
| `PUPINUI_TEXT_FD` | Inherited screen-text socket when `X-Pupin-Text=true`; use `ScreenText::from_env()` |
| `PUPINUI_STATUS_DIR` | Optional directory for status line files |
| `PUPINUI_TOAST_DIR` | Optional directory for one-shot message files |
| `PUPIN_ENGINE_DIR` | Engine socket directory override for simulation |

Status and toast files use `PUPINUI_APP_ID` as the filename, regular files, first line up to 40 characters. Write a
temporary file in the provided directory and rename it into place. Treat missing variables as
optional; the launcher can run without these facilities.

Use typed `pupin-engine` APIs for system behavior instead of assuming privileged hardware
access. Engine state belongs to engines. App-specific user documents belong in user data
directories. Third-party packaging and permissions are defined by the launcher and installer;
a desktop entry is not an authorization to access arbitrary hardware.
