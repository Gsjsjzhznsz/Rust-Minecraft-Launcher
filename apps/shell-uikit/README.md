# Quartz UIKit (iOS/iPadOS)

Native UIKit frontend for Quartz. It links `quartz-uikit-ffi` + `QuartzIosBridge`,
not Tauri/WKWebView.

## Local build

```bash
cargo build -p quartz-uikit-ffi --target aarch64-apple-ios --release
mkdir -p apps/shell-uikit/Externals/arm64/Release
cp target/aarch64-apple-ios/release/libquartz_uikit_ffi.a \
  apps/shell-uikit/Externals/arm64/Release/
cd apps/shell-uikit
xcodegen generate
xcodebuild -project QuartzUIKit.xcodeproj -scheme QuartzUIKit \
  -sdk iphoneos -configuration Release CODE_SIGNING_ALLOWED=NO build
```

The CI workflow (`ios.yml`) builds the static library, generates the project,
downloads the JRE packs, signs them ad-hoc, packages `.ipa`/`.tipa`, and uploads
the artifact. The Android APK workflow still builds the WebView UI unchanged.

## Status (MVP)

- Native login (offline), home/instances, versions/install, accounts, logs, settings.
- Microsoft/authlib login, content browser, modpack import, controls editor are
  the next parity milestones; the FFI/API surface is in `CoreClient.swift`.
- Game launch uses the existing `QuartzIosBridge` JLI path; iOS rendering packs
  remain the same M-i2 limitation as the Tauri iOS shell.
