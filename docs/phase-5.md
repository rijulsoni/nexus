# Phase 5 · The camera of another computer

**Status** Started on 2026-12-23. The camera of a Mac can be shown on another computer, inside NEXUS. It is not yet a camera that other programs there can choose.

| Part | State |
| --- | --- |
| Mac: take pictures and encode them | Written with AVFoundation, up to 1280 × 720, with the encoder of the screen. The real camera has not been turned on yet |
| Send | Done over the session. Tested over loopback |
| **Share camera**, **Watch**, **Decline**, **Turn off** | Done. Tested with sample data |
| Windows 11: a camera for Zoom and other programs | Open. Needs a COM media source that Windows loads with `MFCreateVirtualCamera`, and an administrator once to register it. No signed driver |
| Camera of a PC, microphone, choosing among cameras | Open |

Until then, OBS on the PC can take the window of NEXUS as a source and offer it as its own virtual camera. This has not been tried.

## To check on two computers

1. macOS asks for the camera once. After **Turn off**, **Decline**, locking the Mac and pulling the network cable the green light goes off.
2. Delay and picture on Wi-Fi, also while the screen is shown.
