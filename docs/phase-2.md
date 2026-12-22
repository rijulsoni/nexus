# Phase 2 · Keyboard and mouse sharing

**Status** Started on 2026-12-22, before the two-computer gate of [Phase 1](phase-1.md) was passed, because no second computer is available. Everything here is tested on one Mac only. The gate stays open and Phase 2 cannot be called complete before it passes.

| Plan item | State |
| --- | --- |
| Input interfaces and mock backend | Done: `nexus-control` |
| Control request, approval, one active owner | Engine done and tested over loopback. No approval screen yet |
| Reliable keys and buttons, sequence and lease checks | Done |
| Release everything on disconnect, silence, revocation, lock or stop | Done in the engine |
| Pointer movement in datagrams, loss and stale state | Done |
| macOS: carry out input | Written. Its events are checked without posting them; not yet tried for real |
| macOS: capture input and an emergency shortcut | Written. Real macOS events are read in tests; the tap itself has not been switched on yet |
| Screen edges and arrangement | Open |
| Text clipboard between computers | Open |
| Dashboard: approval, layout, stop, tray | Open |
| Windows adapter | Open, needs the PC |

## Next

1. Join control to the sessions of the desktop app, with an approval prompt on the controlled computer.
2. Try typing, shortcuts, drags, double clicks and the escape shortcut for real, with permission.
