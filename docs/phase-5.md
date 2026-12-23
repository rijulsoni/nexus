# Phase 5 · The camera of another computer

**Status** Started on 2026-12-23. The camera of a Mac or a PC can be shown on another computer, inside NEXUS. On Windows 11 it can also be a camera that other programs choose, which has not run on a real PC yet.

| Part | State |
| --- | --- |
| Mac: take pictures and encode them | Written with AVFoundation, up to 1280 × 720, with the encoder of the screen. The real camera has not been turned on yet |
| PC: the same | Written with Media Foundation, up to 1280 × 720 at 30 pictures a second, with the encoder of Windows in software. Tested with a camera that only exists in the test, when GitHub checks a change. No real camera has been turned on yet |
| Choosing among cameras | Done. NEXUS asks when there are several. The list of a real PC has not been seen yet |
| Send | Done over the session. Tested over loopback |
| **Share camera**, **Watch**, **Decline**, **Turn off** | Done. Tested with sample data |
| Windows 11: a camera for Zoom and other programs | Written. **Use as webcam** offers it as “NEXUS Camera”. The parts are tested on Windows when GitHub checks a change, the whole only on a real PC |
| Microphone | Open |

## The webcam of Windows 11

Windows loads the library `nexus_webcam.dll` (`crates/nexus-webcam`) into its camera service, and every program then sees a camera with 1280 × 720 points and 30 pictures per second. NEXUS decodes the video and hands the pictures to the library over a pipe. Nothing of it is a driver, so nothing has to be signed.

The service only loads libraries that an administrator has registered. So NEXUS asks for that the first time, and again after an update that changes the library. It copies the library to `Program Files\NEXUS` and names it in the registry. `nexus-desktop.exe --remove-webcam`, started as administrator, undoes both. The uninstaller does not do that yet.

The camera is there only while **Use as webcam** is on, and it goes away with NEXUS. On Windows 10 the button does not appear. There OBS can take the window of NEXUS as a source and offer it as its own virtual camera, which has not been tried.

## The camera of a PC

Windows does not ask before a program uses the camera. It has a setting for all programs instead, **Settings › Privacy & security › Camera**, and NEXUS names it when it is off. A camera often gives fewer pictures at a larger size, so NEXUS takes the largest form up to 1280 × 720 that has at least 20 a second. It leaves out “NEXUS Camera”, which shows what comes from the other computer.

On a Mac the picture can only be watched in NEXUS. A webcam for other programs there needs a system extension, which takes a paid Apple developer account.

## To check on two computers

1. macOS asks for the camera once. After **Turn off**, **Decline**, locking the Mac and pulling the network cable the green light goes off.
2. Delay and picture on Wi-Fi, also while the screen is shown.
3. The same with the camera of a PC. Also with two cameras, with one that another program uses, and with camera access turned off in Windows. The light of the camera has to go off each time.
4. Windows 11: **Use as webcam**, the permission, then the picture in the Camera app, Zoom and Meet in a browser. Two of them at once. **Stop webcam** and start it again. The camera must be gone after NEXUS was quit or ended in Task Manager.
