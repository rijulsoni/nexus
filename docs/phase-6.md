# Phase 6 · Files between computers

**Status** Started on 2026-12-23, before Phases 4 and 5, which depend on things outside this repository (see below).

| Part | State |
| --- | --- |
| Offer, accept, progress, stop, SHA-256 | Done. Tested over loopback, never between two real computers |
| Slower while the keyboard or a screen uses the connection | Done. The effect on the picture has not been measured |
| Dropping files on the window | Done. They go to the phone if one is connected, or else to the only connected computer |
| Folders, dropped on the window | Done. Tested over loopback. Links in them, empty folders and permissions are not sent, and names lose a leading dot |
| Copied pictures, with **Share clipboard** | Done. Tested over loopback and on a separate clipboard of a Mac; the Windows part is only compiled |
| Resuming, copied files | Open |

## Why not Phases 4 and 5 yet

- **Extra display** Windows needs an IddCx driver. Windows loads it on ordinary computers only with a signature from Microsoft, which takes a company account and an EV certificate. Without one, people would have to weaken the security of Windows, which the plan rules out. macOS has no supported way to add a display; the way it does have is in [Phase 4](phase-4.md).
- **Virtual camera and microphone** macOS needs a system extension, which takes a paid Apple developer account. On Windows 11 a camera is possible without a driver ([Phase 5](phase-5.md)), but a microphone needs a signed one.
