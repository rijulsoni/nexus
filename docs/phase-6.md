# Phase 6 · Files between computers

**Status** Started on 2026-12-23, before Phases 4 and 5, which depend on things outside this repository (see below).

| Part | State |
| --- | --- |
| Offer, accept, progress, stop, SHA-256 | Done. Tested over loopback, never between two real computers |
| Slower while the keyboard or a screen uses the connection | Done. The effect on the picture has not been measured |
| Dropping files on the window | Done. They go to the computer whose screen the window shows, or else to the phone if one is connected, or else to the only connected computer. Over a screen that is new, and not tried with real files between two computers |
| Folders, dropped on the window | Done. Tested over loopback. Links in them, empty folders and permissions are not sent, and names lose a leading dot |
| Copied pictures, with **Share clipboard** | Done. Tested over loopback and on a separate clipboard of a Mac; the Windows part is only compiled |
| Copied files and folders, with **Share clipboard** | Written, up to 100 MB in all. Sending is tested over loopback, the clipboard of a Mac on one of its own; the Windows part is only compiled |
| Going on after the connection broke | Written. Tested over loopback with connections that were cut, never between two real computers |

## After a break

When the connection breaks, both sides show the files as paused, and they go on where they stopped once the computers are connected again. Nobody is asked a second time. The wait ends after ten minutes, with **Stop**, or when NEXUS closes on either computer. Then the files have to be sent again from the beginning; those that were complete stay.

The hash is always about the whole file, so one that changed during the break is refused. New files from the same computer replace those that wait. Copied files do not go on. An older NEXUS that receives asks again and starts over.

To check on two computers: send a file of some gigabytes, turn Wi-Fi off on one for a minute and on again. Try it once in each direction.

## Copied files

Copying files in Finder or Explorer sends them to the connected computers that share the clipboard. Once they are there they are on its clipboard, and NEXUS says that they can be pasted. If something else was copied there in the meantime, that stays and the files are dropped. A new copy replaces one that is still on its way.

They wait in the cache folder of NEXUS until the next files are copied over or NEXUS starts again. After that they cannot be pasted any more. An older NEXUS at the other end asks as for **Send files**.

## Why not Phases 4 and 5 yet

- **Extra display** Windows needs an IddCx driver. Windows loads it on ordinary computers only with a signature from Microsoft, which takes a company account and an EV certificate. Without one, people would have to weaken the security of Windows, which the plan rules out. NEXUS therefore uses the signed driver of another project if the user has it. macOS has no supported way to add a display; the way it does have is in [Phase 4](phase-4.md).
- **Virtual camera and microphone** A camera on macOS needs a system extension, which takes a paid Apple developer account, so NEXUS uses the one of OBS if the user has it. On Windows 11 it is possible without a driver. A microphone needs a driver on both, and NEXUS uses a virtual cable if the user has one ([Phase 5](phase-5.md)).
