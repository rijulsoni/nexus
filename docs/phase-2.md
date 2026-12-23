# Phase 2 · Keyboard and mouse sharing

**Status** Started on 2026-12-22, before the two-computer gate of [Phase 1](phase-1.md) was passed, because no second computer is available. Everything here is tested on one Mac only. The gate stays open and Phase 2 cannot be called complete before it passes.

| Plan item | State |
| --- | --- |
| Input interfaces and mock backend | Done: `nexus-control` |
| Control request, approval, one active owner | Done in the engine and the app. Tested over loopback and with sample data in the browser |
| Reliable keys and buttons, sequence and lease checks | Done |
| Release everything on disconnect, silence, revocation, lock or stop | Done in the engine |
| Pointer movement in datagrams, loss and stale state | Done |
| macOS: carry out input | Written. Its events are checked without posting them; not yet tried for real |
| macOS: capture input and an emergency shortcut | Written. Real macOS events are read in tests; the tap itself has not been switched on yet |
| Screen edges and arrangement | Done for all four sides, in the engine and the app. The rules and the way over the network are tested. Left and right have been used between a Mac and a PC, above and below have not |
| Text clipboard between computers | Done in the engine and the app. Its rules are tested over loopback. Not yet tried between two computers |
| Dashboard: ask, approve, stop, permission steps | Done |
| Dashboard: left, right, above or below | Done |
| Menu bar icon: who is in control, stop, quit | Done. What it shows is tested, stopping from it is not yet tried between two computers |
| Windows: carry out and capture input | Written. Key tables, shortcut and pointer rules are tested on a Mac. The Windows calls are only type-checked and have never run |

## Next

1. Build on the PC and run `cargo test --locked --workspace` there.
2. On two computers, try typing, shortcuts, drags, double clicks and the escape shortcut for real, with permission.

3. Turn on **Share clipboard** on both, then copy and paste each way, also after a reconnect and with a locked screen. On a Mac, check that macOS asks once and that **Open settings** leads to the right list.
4. Go over the edge and back, with the other computer on the left and on the right, at several heights, with a second display, and while dragging. See whether 150 ms at the edge here and a push of 30 pixels there feel right.
5. The same above and below. Menus, the Dock and the taskbar are there, so it takes 400 ms here, and there a push of 100 pixels that lasts 300 ms. See whether the menu bar, a hidden Dock and a hidden taskbar can still be used without going over.

## To check on the PC

- Copied text: line breaks, emoji, and that a password manager's text stays on the PC.
- Pointer: exact places with display scaling and two displays, and no drift while a Mac is controlled from the PC.
- Keys: AltGr, right Shift, Num Lock, Pause, Print Screen, and that the Windows key opens nothing here while it is used on the other computer.
- Coming back: Control + Alt + Escape, Windows + L, and Control + Alt + Delete.
- Windows gives a program's keyboard hook nothing while its own window is in front and registered for raw input. The app therefore turns that registration off.
- Windows drops hooks that answer too slowly, without saying so. The keyboard and mouse then work here again, but a key held at that moment stays down on the other computer until control ends.
- Programs run as administrator neither receive shared input nor let it be captured, unless NEXUS runs that way too.

Between a Mac and a PC, shortcuts are translated on the computer being controlled (`nexus-control/src/habits.rs`), so everyone keeps their own:

- From a PC to a Mac: Control acts as Command, and the Windows key as Control. Stopping a program in Terminal therefore takes Windows + C. Alt + Tab, Alt + F4, Control + Y, Home, End and moving by word also act as on a PC.
- From a Mac to a PC: Command acts as Control, and Control stays Control. Command + Tab, Q, Space and the arrows, and Option with the arrows, also act as on a Mac.
- Between two equal systems nothing is changed. Both computers need a version that says which system it runs. Without that, keys keep their position.
