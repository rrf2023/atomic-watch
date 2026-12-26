# Windows build

The Windows build is produced by GitHub Actions on Windows Server. It targets 64-bit Windows (MSVC).

## Build locally

Install the stable Rust toolchain and Inno Setup 6, then run:

```powershell
rustup target add x86_64-pc-windows-msvc
cargo build --release --locked --target x86_64-pc-windows-msvc
& "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" windows\atomic-watch.iss
```

The installer is written to `dist/AtomicWatch-Setup-0.2.1-x64.exe`.

The Windows minute signal uses the native Windows Beep API. Linux keeps its existing PulseAudio/ALSA playback implementation. The NTP clock, preferences and interface are unchanged.

## Automated builds

The `Windows build` workflow runs for pushes to the Windows build branch, pull requests to `main`, manual dispatches, and version tags. Successful runs publish the installer and standalone executable as a downloadable workflow artifact. Pushing a `v*` tag also attaches the installer to a GitHub Release.
