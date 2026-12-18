# Scripts

PowerShell helpers for running Godri, measuring performance and capturing screenshots.

- `stealth-run.ps1` starts a program without stealing focus. It accepts `-File` (an alias of `-Path`), `-Args`, `-Log`, `-Hidden`, `-Desktop` and `-Wait`. By default the window is created minimized and inactive (`SW_SHOWMINNOACTIVE`); `-Hidden` hides it (`SW_HIDE`) and `-Desktop` runs it on a separate Win32 desktop. stdout/stderr go to `-Log`. It prints the process record (`pid=... log=... desktop=...`) and, with `-Wait`, the exit code.
- `bench-gate.ps1`, `bench.ps1`, `compat.ps1` and `capture.ps1` use `stealth-run.ps1` from this folder and never touch the real profile: every launch gets a throw-away `APPDATA`/`LOCALAPPDATA`/`WEBVIEW2_USER_DATA_FOLDER` under `-Scratch` (or `-Out`).
- `verify-scripts.ps1` checks that no script points to a `stealth-run.ps1` outside the repo and runs `stealth-run.ps1` against a trivial app (exit code, `-Hidden`, `-Desktop`, minimized window without focus).

Run the verification with:

```
pwsh -NoProfile -File scripts/verify-scripts.ps1
```
