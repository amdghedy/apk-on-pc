# Third-party notices

## QEMU

The emulator folder that Run APKPC downloads and runs is QEMU, built for Windows by Stefan Weil
(https://qemu.weilnetz.de/w64/). QEMU is free software under the GNU General Public License
version 2. The folder carries `COPYING` and `COPYING.LIB`, which are the licence texts.

GPLv2 section 3 allows object code to be distributed by offering access to copy it from a
designated place, provided equivalent access to the corresponding source code is offered from
the same place. The download page that serves the emulator archive therefore also serves the
matching QEMU source archive, and `engine\source.txt` records the exact upstream version.

Run APKPC itself is a separate program. It starts QEMU as its own process and talks to it
through a command line; no QEMU code is compiled into it, and it is not a derived work of QEMU.

## Android

The Android image (Bliss OS, based on Android 12L) is downloaded by the user, not by this
project, and is covered by its own licences.

## SDL, GLib and the other libraries in the emulator folder

They ship inside the QEMU Windows build and keep their own licences, which are listed in that
build's `COPYING` and in the individual packages' notices.
