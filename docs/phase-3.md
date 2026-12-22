# Phase 3 · Seeing the screen of another computer

**Status** Started on 2026-12-22, before the two-computer gates of [Phase 1](phase-1.md) and [Phase 2](phase-2.md) were passed, because the user needs a computer at home from the office. Nothing here has run between two computers, and the real screen of a Mac has not been captured yet.

**View screen** asks a connected computer to show its main display and to be used through that picture.

| Part | State |
| --- | --- |
| Mac: capture the main display | Written with ScreenCaptureKit, up to 1920 pixels and 30 pictures a second. Not yet run on a real screen |
| Mac: encode | Done: H.264 with VideoToolbox in low-latency mode. Drawn pictures come out of a browser decoder unchanged and with no picture held back |
| Send | Done over the session. Tested over loopback. Pictures are left out before encoding when the network is slow |
| Show and use | Done: WebCodecs in the app window. Tested with a drawn sample screen in Chrome. The Mac web view reports that it can decode the same video |
| Windows: watch and use a Mac | The app code is shared, not yet run there |
| Windows: show its own screen | Open |
| Second display, sound, sharper text, adapting the bit rate | Open |

## From another place

Sessions need an address that reaches the other computer. A private network such as Tailscale gives one, without a server of our own. Its address goes into the details of the computer in NEXUS. Discovery does not work there. This has not been tried.

Still missing for a computer nobody sits at: someone has to press **Allow**, and a locked screen ends control.

## To check on two computers

1. Permission: NEXUS appears under Screen & System Audio Recording, and works after macOS reopened it.
2. Delay while typing and dragging, on Wi-Fi and over a private network. Text at normal size is readable.
3. Command + C, V, Tab, Q and W: which of them reach the other computer and which act here.
4. Stop, locking and closing the picture end the capture. The purple macOS indicator goes away.
