# Phase 3 · Seeing the screen of another computer

**Status** Started on 2026-12-22, before the two-computer gates of [Phase 1](phase-1.md) and [Phase 2](phase-2.md) were passed, because the user needs a computer at home from the office. On 2026-12-22 a Windows PC showed and used the screen of a Mac over Wi-Fi, but the picture came minutes late. Since then the viewer reports each picture it has taken, and the last picture is sent again until it is sharp. That has not been tried on two computers yet.

**Open its screen** asks a connected computer to show its main display and to be used through that picture.

| Part | State |
| --- | --- |
| Mac: capture the main display | Written with ScreenCaptureKit, in just the size that the viewer shows, up to 2560 pixels, and 60 pictures a second. Runs on a real screen |
| Mac: encode | Done: H.264 with VideoToolbox in low-latency mode. Drawn pictures come out of a browser decoder unchanged and with no picture held back |
| Send | Done over the session. Tested over loopback. Pictures are left out before encoding when the network or the viewer is slow |
| Show and use | Done: WebCodecs in the app window. Tested with a drawn sample screen in Chrome. Falls back to decoding in software when the video chip gives nothing back, and can fill the screen (F11). The Mac web view reports that it can decode the same video |
| Windows: watch and use a Mac | Runs. The delay is to be checked again |
| Windows: show its own screen | Written, never run on a real PC. Desktop Duplication takes the main display, the graphics chip scales it, and Media Foundation encodes H.264 on the video chip, or in software if no chip does it in time |
| Less data per picture on a slow network | Done: when pictures are shown late, each gets less data, down to a tenth, and more again once they are on time. Tested with a simulated network and the encoder of a Mac, not on a slow connection |
| Quality | **More** has Auto, Sharp and Data saver, remembered for each computer and kept when the connection comes back. Auto blurs down to a tenth of the data on a slow network, Sharp only to half. Data saver takes a quarter of the data for each pixel, and at most 1600 pixels. With drawn moving pictures at 2560 × 1600 a Mac made 15.5 Mbit/s with Auto and 3.0 with Data saver. More data than Auto takes made nothing clearer. Both computers need this version. Not tried between two computers |
| Shortcuts that the computer here would take itself | **More** has **Press there**: Start menu, Switch windows and Task Manager for a PC, and Spotlight, Mission Control and Force Quit for a Mac. Where Windows runs the Task Manager as administrator, it ignores the mouse and keyboard of NEXUS while it is in front. Not tried between two computers |
| Other displays | Written for both systems. **Next display** in **More** shows the next one, and clicks land there. Only the switching itself is tested; never run with two real displays |
| Two displays at once | **More** has **Open a second window**. It shows the next display, or the extra one if there is only one, and closes with the first window. Each display has a video stream of its own, and every click says which display it means. The streams are tested over loopback and the page with sample pictures. Never tried between two computers. It roughly doubles the data and the work of the encoder |
| Sound | Written for both systems. It comes with the picture and can be muted, about 60 ms behind, and takes 1.5 Mbit/s while something plays. Muted, it is not sent, unless the screen is being recorded. The Windows part is only compiled; never heard between two computers |

## From another place

Sessions need an address that reaches the other computer. A private network such as Tailscale gives one, without a server of our own. Its address goes into the details of the computer in NEXUS. Discovery does not work there. This has not been tried.

For a computer nobody sits at, turn on **It may use this computer without asking** there, on the page of the computer that will use it. It then stays awake and unlocked while NEXUS runs. This has not been tried between two computers.

**Open when you log in** in Settings starts NEXUS out of sight after a restart, once someone has logged in.

When the router gives the other computer a new address, NEXUS searches the network for it and remembers the new one. That needs **Accept connections** there. The search was tried on one Mac only, not between two computers.

**Wake** asks a sleeping computer to wake up. It appears after the two were connected once, and works only in the same network, not from the office. The computer must allow it: “Wake for network access” on a Mac, and the setting of the network card, often also of the BIOS, on a PC. Over Wi-Fi many computers do not listen. Not tried with a sleeping computer yet.

Still missing: a locked screen cannot be unlocked from elsewhere, and a closed lid puts most laptops to sleep.

## To check on two computers

1. Permission: NEXUS appears under Screen & System Audio Recording, and works after macOS reopened it.
2. Delay while typing and dragging, on Wi-Fi and over a private network. Text at normal size is readable.
3. Command + C, V, Tab, Q and W: which of them reach the other computer and which act here.
4. Without asking: it starts at once, still works after an hour untouched, and asks again after **Stop** and after the computer was removed and paired anew.
5. Stop, locking and closing the picture end the capture. The purple macOS indicator goes away.
