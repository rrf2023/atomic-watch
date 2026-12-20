# Atomic Watch

Atomic Watch is a lightweight timekeeping utility for Linux. Designed for two practical purposes: synchronizing personal watches against an accurate UTC reference and checking the accuracy of your computer's system clock. It provides UTC and local system time, NTP synchronization, an optional BBC-style six-pip time signal, and a compact interface without unnecessary features. Atomic Watch is built with Rust and [egui] (https://github.com/emilk/egui). It provides UTC/system-time switching, a secondary clock, NTP synchronization and an optional locally generated minute signal.

## Features

- **UTC / system time:** switch the primary clock between UTC and local system time.
- **Dual time display:** show the alternative time directly below the primary clock.
- **Digital and analogue modes.**
- **Optional six-pip minute signal:** five short 1 kHz pips begin at `:55`, followed by a longer pip beginning at the next minute boundary.
- **Local audio generation:** the signal is synthesized by the application; no recording or network audio is used.
- **NTP synchronisation:** select an NTP server and trigger manual synchronisation.
- **Compact window:** a small interface without unnecessary controls or unused space.
- **Saved preferences** and an always-on-top option.

## Requirements

- Linux desktop running X11 or Wayland.
- Rust stable toolchain (Rust 2021 edition).
- System libraries required by `eframe`/`glow`.
- For the minute signal, either `paplay` or `aplay`:
  - `paplay` is commonly provided by `pulseaudio-utils`.
  - `aplay` is commonly provided by `alsa-utils`.

The clock works without either audio utility; the optional signal simply will not be audible.

## Build from source

```bash
git clone https://github.com/rrf2023/atomic-watch.git
cd atomic-watch
cargo build --release
./target/release/atomic-watch
```

To build the Debian package on an amd64 Debian/Ubuntu-based system:

```bash
./debian/build-deb.sh
```

The package is written to:

```text
dist/atomic-watch_0.2.1_amd64.deb
```

Install it with:

```bash
sudo apt install ./dist/atomic-watch_0.2.1_amd64.deb
```

The supplied Debian packaging script currently targets **amd64**.

## Preferences

Application preferences are stored in:

```text
~/.config/atomic-watch/preferences.toml
```

## Minute signal timing

The signal is scheduled against the currently selected clock basis. Five short pips begin at seconds `55`, `56`, `57`, `58` and `59`. The longer sixth pip begins at the next minute boundary. The complete sequence is synthesized and sent as one audio stream to avoid per-pip process-start delays.

The signal can be enabled or muted in Settings.

## Project layout

```text
.
├── assets/
├── debian/
├── Cargo.toml
├── Cargo.lock
├── LICENSE
├── README.md
└── main.rs
```

## License

Atomic Watch is distributed under the MIT License. See [LICENSE](LICENSE).
