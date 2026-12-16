# Run this on your PC

This is the Android side of the project. It runs inside the Android guest and sends the picture
of one app's window to your PC. Everything below happens on Windows, in PowerShell.

Nothing here is dangerous and nothing needs administrator rights. If a step fails, stop at that
step: each one says what you should see, so the failure tells us where it broke.

## Before you start, you need three things

1. **The guest running.** Bliss 15.9.2 booted in QEMU, the same way the app starts it.
   Leave it running.
2. **adb.** This is Google's tool for talking to an Android device. If you do not have it:
   download `platform-tools-latest-windows.zip` from
   `https://dl.google.com/android/repository/platform-tools-latest-windows.zip`, extract it
   somewhere simple like `C:\platform-tools`, and use the `adb.exe` inside it. Every command
   below that starts with `.\adb` means "run adb from that folder".
3. **Two files, both in one folder on your PC:** `helper\apkpc-helper.apk` and `engine\probe.ps1`.
   Put them in the same folder as `adb.exe` if that is easier, so one folder has everything.

To open PowerShell in a folder: open the folder in File Explorer, click once on the address bar,
type `powershell` and press Enter. The window that opens is already in that folder.

If you have never run a PowerShell script on this PC, Windows may refuse with a message about
"execution policies". Every command below starts with `powershell -ExecutionPolicy Bypass -File`,
which is the standard way around that for a single script and changes nothing on your system.

Two shortcuts that save typing: if `adb` is on your PATH you can drop the `.\` in front of it,
and if you are already sitting in the folder with `engine\probe.ps1` you can run it as
`.\probe.ps1 ping`. Everything below is copy-paste; the only thing you ever change is the
display number.

## Step 0: start Android

Everything lives in one folder, the one you unzipped: `Start-DroidDock.cmd`, `engine\`, the
`qemu` folder and the Bliss `.iso`. Double-click **Start-DroidDock.cmd**, then press
**Start Android** in the window. If you would rather not use the window at all, run
`engine\start-guest.ps1` directly and it prints the same thing in a console.

A window opens and Android boots inside it. With software emulation that takes a few minutes;
the window tells you roughly how long. Leave the window open.

What software emulation means, honestly: your PC cannot use hardware acceleration here, because
turning that on needs administrator rights and you do not have them. So the guest runs on
emulated CPU instructions. It boots in minutes rather than seconds and the interface feels like
an older phone. The two settings that genuinely help are in `engine\config.txt`: memory (3072 is a good
default; do not go above 4096) and cores (2 to 4; more cores than that makes software emulation
slower, not faster). Nothing else will make it fast.

## Step 1: check the guest is visible

```
.\adb devices
```

You should see two lines: `List of devices attached`, then a line with an IP address and port
and the word `device`, for example `127.0.0.1:5555    device`.

If the list is empty, the app forwards a port but adb has not been told to use it yet. Try:

```
.\adb connect 127.0.0.1:5555
.\adb devices
```

The app prints those two lines for you when it starts, so you can copy them from there.

If that says `cannot connect`, or the device shows as `offline`, the guest is not up yet or the
launcher is not forwarding that port. That is a launcher problem, not this helper's. Stop here
and tell me exactly what it printed.

## Step 2: install the helper

```
.\adb install -r apkpc-helper.apk
```

You should see `Performing Streamed Install` then `Success`.

If it says `INSTALL_FAILED_OLDER_SDK`, the guest is Android 11 and this build needs Android 12L.
That is exactly the image question we are still settling, so tell me the exact line.

If it says `no devices found`, go back to step 1.

## Step 3: start the helper and connect its port

```
.\adb shell am start -n com.runapkapponpc.helper/.MainActivity
.\adb forward tcp:27183 tcp:27183
```

The first command should print something containing `Starting: Intent { cmp=com.runapkapponpc.helper/.MainActivity }`.
The second prints nothing when it works, which is normal.

The second command is the important one: it makes your PC's port 27183 talk to the helper inside
the guest. If you skip it, every later step fails with "cannot reach the helper".

## Step 4: is it alive?

```
powershell -ExecutionPolicy Bypass -File .\probe.ps1 ping
```

You should see one line like:

```
OK sdk=32 abi=x86_64 model=... port=27183 version=0.2.0 uptime=12
```

`sdk=32` means the guest is Android 12L. If it says `sdk=30`, the guest is Android 11 and we
should talk before you go further. `uptime` is how many seconds the helper has been running,
which tells us whether it restarted.

If you see "Cannot reach the helper", the forward in step 3 did not take, or the app was closed.

## Step 5: self test, and this is the line to save

```
powershell -ExecutionPolicy Bypass -File .\probe.ps1 selftest
```

You should see one line starting `OK display=` and containing `private=true`, `secure=false`,
`presentation=false`, and `avc_encoder=`. For example:

```
OK display=7 name=apkpc-1 flags=0x204 private=true secure=false presentation=false state=ON mode=640x480 @60.0 avc_encoder=c2.android.avc.encoder sdk=32 created_and_released=true
```

**Copy that whole line and send it to me.** It is the single most useful piece of information in
this whole runbook: it proves the guest allows the helper to own a private display, and it tells
us whether the guest has a hardware H.264 encoder.

If `avc_encoder=none`, stop and tell me; we will use the JPEG path instead (step 6b).

## Step 6: create a display for one app

```
powershell -ExecutionPolicy Bypass -File .\probe.ps1 createh264 1280 800 160
```

You should see a line like:

```
OK display=6 path=h264 w=1280 h=800 dpi=160 bitrate=4000000 fps=30 flags=private,own_content_only,untrusted
```

**Write down the number after `display=`.** That is the display id, and you will type it in the
next steps. In this example it is 6. It may be different on your machine.

What just happened: the helper asked Android for a private screen that belongs to it. It is not
a window on the guest's own screen, and nothing is on it yet.

If it says `ERR create failed`, the guest refused. Send me the line.

## Step 7: put an app on that display

Start with something harmless, Android's own Settings:

```
.\adb shell am start --display 6 -a android.settings.SETTINGS
```

Replace `6` with your number from step 6. You should see `Starting: Intent { act=android.settings.SETTINGS }`
and no error line after it.

Why the command is not `engine\probe.ps1`: Android does not let an ordinary app start another app's
window on a screen it owns. The shell can, and that is what `am start` is. This is expected, not
a workaround.

## Step 8: watch it

```
powershell -ExecutionPolicy Bypass -File .\probe.ps1 h264 6 10 out.h264
```

Replace `6` with your number. You should see `OK path=h264 fps=30 csd=inband` and then something
like `records=143 keyframes=11 bytes=482113 file=out.h264`.

Then open `out.h264` in VLC (free, from videolan.org). Windows' own player will not open a raw
.h264 file, so if you would rather not install VLC, skip the playback: the `records=` number on
its own tells us frames arrived, and you can send me that.

If it says `records=0`, nothing was drawn: step 7 probably did not put an app on that display.
If the file opens but is black, the app has not drawn yet or it is an app that blocks screenshots
(banking apps do this on purpose).

## Step 9: click and type into it

```
.\adb shell input -d 6 tap 640 400
.\adb shell input -d 6 swipe 640 600 640 200 300
.\adb shell input -d 6 text "hello"
```

Each prints nothing when it works. Run step 8 again afterwards and the recording should show the
tap landing. The numbers are pixels on the 1280x800 screen: `tap 640 400` is the middle.

## Step 10: clean up

```
powershell -ExecutionPolicy Bypass -File .\probe.ps1 reset
```

That releases every display the helper created. Closing the helper app does the same thing.

Remember: the guest is a live image, so after a reboot the app is gone and you start again from
step 2. That is expected, not a bug.

## If something goes wrong

| What you see | Which step failed | What it means |
|---|---|---|
| `no devices found`, `offline`, empty list | 1 | The guest is not running, or the engine's port forward is not up |
| `INSTALL_FAILED_OLDER_SDK` | 2 | The guest is Android 11; this build needs Android 12L |
| `Error: Activity not started`, `does not exist` | 3 | The helper is not installed, or the package name is wrong |
| `cannot connect`, `offline` | 1 | The guest is not up, or the engine is not forwarding the port |
| `Cannot reach the helper` | 4 | The `adb forward` from step 3 is missing, or the app was closed |
| `ERR create failed` | 6 | The guest refused to create a display; send me the line |
| `avc_encoder=none` | 5 | No H.264 encoder in the guest; we switch to the JPEG path |
| `records=0` | 8 | No app was launched onto that display, or it never drew |
| Frames are black | 8 | The app has not drawn yet, or it blocks capture on purpose |

## What to send back

1. The whole `selftest` line from step 5.
2. The `createh264` line from step 6.
3. Whether step 8 produced a file you could watch, and what it showed.
4. Anything that printed an error, copied exactly, with the step number.

With those four things I can tell you precisely where the design holds and where it does not.
