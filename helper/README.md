# The Android-side helper

A small Android app that runs inside the guest, can create a virtual display and stream one
app's frames over a local socket. It is the piece that makes "one Windows window per app"
possible; the window in this repository does not use it yet.

- `app/` the source (two Java files and the manifest)
- `build.sh` builds a debug APK with the Android SDK build tools
- `apkpc-helper.apk` the debug-signed build that `engine/probe.ps1` talks to
- `debug.keystore` the throwaway signing key the build uses

Its protocol is a line-oriented text command set on port 27183: PING, VERSION, INFO, SELFTEST,
CREATEH264, CREATE, LIST, STREAMH264, STREAM, DESTROY, RESET. `engine/probe.ps1` is the client.

On an ordinary Android 11 guest, launching another app onto a display you own needs a signature
permission, so the practical route is the one in `runbook/RUNBOOK.md`: drive the guest over adb,
where `adb shell` already holds that permission.
