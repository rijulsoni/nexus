# Phase 4 · A display more

**Status** Started on 2026-12-23. A Mac can get one more display that is shown on another computer. So can a PC on which the user has installed the free Virtual Display Driver.

| Part | State |
| --- | --- |
| Mac: add and remove a display | Done. On macOS 27.3 it came and went in two sizes, also with twice the pixels. Shown only while somebody looks at it, in the size of the viewer's window at that moment |
| **Extra display** in the viewer | Done. Tested with sample data. Never tried between two computers |
| Windows, with the Virtual Display Driver | Written, never run on a PC. Only the choice of the size is tested; the rest is only compiled |
| Windows, without it | **Settings** on the PC names the steps, and **Extra display** in the viewer points there. A plug that pretends to be a monitor (HDMI dummy plug) should appear under **Next display**. Not tried |

## A way that Apple does not document

The Mac part uses `CGVirtualDisplay` in CoreGraphics. Other programs do the same, but Apple may change or remove it with any update. NEXUS looks for every part of it first and does not offer the button when one is missing. It would keep NEXUS out of the Mac App Store. The plan asks for a supported way on macOS, and this is none, so nothing else may depend on it.

## The driver on Windows

Windows only lets a driver add a display, and only loads one with a signature from Microsoft. NEXUS has none of its own. It uses the display of the [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver), an open-source project of others. The user installs it, and NEXUS neither downloads nor updates it.

- NEXUS knows the display by the name of its driver. It turns it on when the viewer asks for it and off afterwards, as the display settings of Windows do. It sends the driver no commands: its code for changing the number of displays while it runs looked unreliable.
- A display that was on before stays on and keeps its size. After installing, it is on all the time, so windows and the pointer can get lost on it until the user chooses **Disconnect this display**.
- It gets the largest size of the driver that fits the viewer, up to 1920 × 1200. Windows does not enlarge what is on it, so more would be tiny.
- It has no number of its own under **Next display**.
- Only one window can show it. While a second window is open, the first one cannot switch to it.
- If NEXUS crashes meanwhile, the display stays on until it is disconnected in the display settings.

## To check on two computers

On a PC with the driver, **Extra display** has to turn it on, and **Main display**, **End** and quitting NEXUS have to turn it off. The display settings of Windows show which it is.

1. Connect from the PC, press **Open its screen**, then **Extra display**. Drag a window there with the mouse of the Mac.
2. Clicks and typing in that picture land on the extra display.
3. **Main display**, **End** and pulling the network cable each remove it, and its windows come back.
4. macOS remembers where the display was put in System Settings.
