#!/usr/bin/env bash
# Runs an example in the iOS simulator that is already booted.
# Usage: scripts/run_ios_example.sh pond
set -euo pipefail

example="${1:?name an example, such as pond}"
cd "$(dirname "${BASH_SOURCE[0]}")/.."
target="aarch64-apple-ios-sim"
app="target/$target/release/$example.app"

rustup target add "$target"
cargo build --release --example "$example" --target "$target"
rm -rf "$app"
mkdir -p "$app"
cp "target/$target/release/examples/$example" "$app/"
cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key><string>$example</string>
    <key>CFBundleIdentifier</key><string>dev.oxirea.$example</string>
    <key>CFBundleName</key><string>$example</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>1.0</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>MinimumOSVersion</key><string>16.0</string>
    <key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
    <key>UILaunchScreen</key><dict/>
    <key>UISupportedInterfaceOrientations</key>
    <array>
        <string>UIInterfaceOrientationPortrait</string>
        <string>UIInterfaceOrientationLandscapeLeft</string>
        <string>UIInterfaceOrientationLandscapeRight</string>
    </array>
</dict>
</plist>
PLIST
codesign --force --sign - "$app"
xcrun simctl install booted "$app"
xcrun simctl launch --console-pty booted "dev.oxirea.$example"
