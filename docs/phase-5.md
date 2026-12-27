# Phase 5 · The camera and microphone of another computer

**Status** Started on 2026-12-23. The camera of a Mac or a PC can be shown on another computer, inside NEXUS. On Windows 11, and on a Mac with OBS, it can also be a camera that other programs choose, which has not been tried for real yet.

| Part | State |
| --- | --- |
| Mac: take pictures and encode them | Written with AVFoundation, up to 1280 × 720, with the encoder of the screen. The real camera has not been turned on yet |
| PC: the same | Written with Media Foundation, up to 1280 × 720 at 30 pictures a second, with the encoder of Windows in software. Tested with a camera that only exists in the test, when GitHub checks a change. No real camera has been turned on yet |
| Choosing among cameras | Done. NEXUS asks when there are several. The list of a real PC has not been seen yet |
| Send | Done over the session. Tested over loopback |
| **Camera and mic**, **Watch**, **Decline**, **Turn off** | Done. Tested with sample data |
| Windows 11: a camera for Zoom and other programs | Written. **Use as webcam** offers it as “NEXUS Camera”. The parts are tested on Windows when GitHub checks a change, the whole only on a real PC |
| Mac: the same | Written, for a Mac with OBS. Decoding and scaling are tested with drawn pictures. Nothing has been given to OBS yet |
| Microphone of a Mac or PC | Written. Sending is tested over loopback, playing with silence. No real microphone has been turned on yet |
| As a microphone for Zoom and other programs | Written, for a computer with a virtual cable that the user installs. Not tried with one yet |

## The webcam of Windows 11

Windows loads the library `nexus_webcam.dll` (`crates/nexus-webcam`) into its camera service, and every program then sees a camera with 1280 × 720 points and 30 pictures per second. NEXUS decodes the video and hands the pictures to the library over a pipe. Nothing of it is a driver, so nothing has to be signed.

The service only loads libraries that an administrator has registered. So NEXUS asks for that the first time, and again after an update that changes the library. It copies the library to `Program Files\NEXUS` and names it in the registry. Uninstalling NEXUS undoes both, for which Windows asks for an administrator once more, but only if the webcam was set up. An update leaves it alone. A library that Windows still uses is deleted at its next start. If the permission is refused, the uninstaller offers to try again, and otherwise the library stays without doing anything. `nexus-desktop.exe --remove-webcam`, started as administrator, removes it without uninstalling.

The camera is there only while **Use as webcam** is on, and it goes away with NEXUS. On Windows 10 the button does not appear. There OBS can take the window of NEXUS as a source and offer it as its own virtual camera, which has not been tried.

## The camera of a PC

Windows does not ask before a program uses the camera. It has a setting for all programs instead, **Settings › Privacy & security › Camera**, and NEXUS names it when it is off. A camera often gives fewer pictures at a larger size, so NEXUS takes the largest form up to 1280 × 720 that has at least 20 a second. It leaves out “NEXUS Camera”, which shows what comes from the other computer.

## The webcam of a Mac

Only a system extension can add a camera to macOS, and that takes a paid Apple developer account. [OBS](https://obsproject.com/download) is free and has one, which takes pictures from any program. NEXUS decodes the video, brings it to 1920 × 1080 with black bars where needed, and hands it over. The user installs OBS 30 or later, presses **Start Virtual Camera** in it once, allows it in System Settings and quits OBS. After that **Use as webcam** works without OBS running, and other programs choose **OBS Virtual Camera**. While NEXUS gives it nothing, it shows a picture of OBS.

## The microphone

**Camera and mic** also lists the microphones of this computer, the usual one first and without a virtual cable. Unplugging the one in use ends it. The other one plays nothing by itself: **Listen** plays it over the speakers, and **Use as microphone** offers it to other programs. In one room, a speaker next to the microphone can whistle. NEXUS always takes the usual microphone of the system, and leaves out the virtual cable.

Only a driver can add a microphone, and NEXUS has none. A virtual cable is one: what is played into it comes out as a microphone. NEXUS plays into it when the user has installed one, and otherwise opens its page.

- Windows: [VB-CABLE](https://vb-audio.com/Cable/), donationware. Other programs then choose **CABLE Output**.
- Mac: [BlackHole](https://existential.audio/blackhole/), free. Other programs choose **BlackHole 2ch**. No Apple developer account is needed for that, because its authors have signed it.
- **Reduce noise** takes steady noise, such as a fan, out of the microphone before it is sent. With a drawn voice and hiss it took away about 20 dB of the noise and left the voice as loud as before. It adds about 21 ms, leaves typing in, and has not been tried with a real microphone.
- The Virtual Audio Driver of the project whose display driver NEXUS can use is not supported: its description asks people to let Windows load test drivers, which weakens its security.

Sound waits 60 milliseconds, so that late pieces leave no gap. After a break of the network only the newest is played. It takes about 0.8 megabits a second.

## To check on two computers

1. macOS asks for the camera once. After **Turn off**, **Decline**, locking the Mac and pulling the network cable the green light goes off.
2. Delay and picture on Wi-Fi, also while the screen is shown.
3. The same with the camera of a PC. Also with two cameras, with one that another program uses, and with camera access turned off in Windows. The light of the camera has to go off each time.
4. Windows 11: **Use as webcam**, the permission, then the picture in the Camera app, Zoom and Meet in a browser. Two of them at once. **Stop webcam** and start it again. The camera must be gone after NEXUS was quit or ended in Task Manager.
5. A Mac with OBS: the same with **OBS Virtual Camera**. Whether macOS asks for the camera, and whether it works while OBS is open.
6. **Listen** in both directions with the computers in different rooms, and the delay. Then **Use as microphone** with the cable and a recording in Zoom. The sign for a microphone in use has to go away after **Turn off**, **Decline** and locking.
