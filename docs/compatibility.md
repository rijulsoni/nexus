# The state of each part

As of 2026-12-26. “Used” means between one MacBook (Apple M2, macOS 27.3) and one Windows PC on the same Wi-Fi. “Tested” means automatic tests, over loopback or with sample data, and no real use between two computers yet. Help is welcome here: try something and open an issue with what you saw, the versions of both systems and the kind of network.

| Part | Mac | Windows |
| --- | --- | --- |
| Pairing and connecting | Used | Used |
| Keyboard and mouse over the left or right edge | Used | Used |
| The same above and below | Tested | Tested |
| Seeing and using the screen of the other one | Used, looking at the Mac from the PC | Tested when GitHub checks a change; its own screen has not been confirmed in use |
| Second window, second display | Tested | Compiled and partly tested |
| Extra display | A real one was made and removed in a test | Needs the free Virtual Display Driver. Not tried |
| Sound of the other computer | Tested | Compiled |
| Quality choice, mute, screenshot, recording, special keys | Tested with sample data | Tested with sample data |
| Only watching, with the pointer of the other computer | Tested | Compiled |
| Asking for control, giving it and taking it back | Tested | Compiled |
| Hide the screen there | Tested | Compiled |
| Files, folders, going on after a break | Tested | Tested when GitHub checks a change |
| Sending files into a chosen folder | Tested in parts | Compiled |
| New folder, new name | Tested | Compiled |
| Move to the Trash | Refusals are tested | Compiled |
| Preview of a file | Tested | Compiled |
| Connection test | Tested on one computer | Compiled |
| Looking for new versions | Tested with sample data | Tested with sample data |
| Clipboard | Tested | Compiled |
| Copied texts, typing a copied text, keys that open the screen | Tested in parts | Compiled |
| How busy the other computer is | Tested | Compiled |
| Seeing and closing its programs | The list is tested, closing a real one is not | Compiled |
| Camera and microphone | Tested without a real device | Tested with a camera made for the test |
| As a webcam in other programs | Needs OBS. Not tried | Windows 11 only. Its parts are tested |
| As a microphone in other programs | Needs a virtual cable. Not tried | Needs a virtual cable. Not tried |
| Connecting again at the start, finding a new address, Wake | Tested | Compiled |
| History and the battery of the other computer | Tested | Compiled |
| Search, messages, links, ending unused control | Tested | Compiled |
| The same folder on both | Its rules are tested. Not tried between two computers | Compiled. Not tried between two computers |
| Notifications | Not tried | Not tried |
| Lock, sleep, restart, now or later | Not tried | Not tried |
| Between two networks, with Tailscale or similar | Not tried | Not tried |

Linux: the CLI and the shared crates build and pass their tests there. There is no keychain, control or screen. The desktop app is not built for it.

Phone: used on Android with Expo Go. Its look into the computer’s folders has been tested in a browser only, and so have the computer’s sound and its other displays on the phone. An iPhone has not been tried.

Not measured yet: the delay from one real screen to the other, long use for hours, and the load on slow laptops. NEXUS makes no promise about any of them. [One local measurement](../benchmarks/local-phase1.md) of the network part exists.
