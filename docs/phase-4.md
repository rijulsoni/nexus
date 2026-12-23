# Phase 4 · A display more

**Status** Started on 2026-12-23. A Mac can get one more display that is shown on another computer. Windows cannot yet.

| Part | State |
| --- | --- |
| Mac: add and remove a display | Done. On macOS 27.3 it came and went in two sizes, also with twice the pixels. Shown only while somebody looks at it, in the size of the viewer's window at that moment |
| **Extra display** in the viewer | Done. Tested with sample data. Never tried between two computers |
| Windows | Needs an IddCx driver, which Windows only loads with a signature from Microsoft. A plug that pretends to be a monitor (HDMI dummy plug) needs none, and **Next display** should then show it. Not tried |

## A way that Apple does not document

The Mac part uses `CGVirtualDisplay` in CoreGraphics. Other programs do the same, but Apple may change or remove it with any update. NEXUS looks for every part of it first and does not offer the button when one is missing. It would keep NEXUS out of the Mac App Store. The plan asks for a supported way on macOS, and this is none, so nothing else may depend on it.

## To check on two computers

1. Connect from the PC, press **View screen**, then **Extra display**. Drag a window there with the mouse of the Mac.
2. Clicks and typing in that picture land on the extra display.
3. **Main display**, **End** and pulling the network cable each remove it, and its windows come back.
4. macOS remembers where the display was put in System Settings.
