# Android build

Atomic Watch targets Android 10 (API 29) and newer. The initial APK is built for 64-bit ARM devices (arm64-v8a).

## Features

- UTC and system-local time
- Digital and analog clock faces
- NTP synchronization and latency display
- Selectable public NTP servers
- BBC-style minute signal using Android's native ToneGenerator
- Preferences stored in the app's private data directory

The Android build uses eframe's NativeActivity backend. Because NativeActivity does not provide standard soft-keyboard/IME support, adding a custom NTP hostname is not available in this APK; the built-in server list remains available. Desktop builds retain custom server entry.

## Build

Install the Android SDK, NDK, Java 17, stable Rust, and the Android Rust target:

    rustup target add aarch64-linux-android
    cargo install cargo-apk --locked
    cargo apk build --lib --release

The APK is emitted under the cargo-apk target output directory. The manifest requests Internet access, sets minSdkVersion 29, and targets API 35.

## Automated build

The Android APK build GitHub Actions workflow creates dist/AtomicWatch-Android-0.2.1-arm64.apk and uploads it as the atomic-watch-android-arm64 artifact.
