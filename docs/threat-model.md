# Initial threat model

The diagnostic reads local permission flags and prints to stdout. It must avoid device identifiers, input contents, clipboard reads and screen pixels. It has no telemetry.

The desktop app asks the internet for one thing, and only if someone turns on **Look for new versions** or presses **Check now**: the name of the latest release, from GitHub, at most once a day by itself. GitHub then sees the address of the network, as with any page. The app only shows that there is a new version and can open its page. It downloads nothing.

A connected computer can start a connection test, which sends up to 48 MiB each way without a question here.

The discovery responder answers a random challenge over UDP and advertises through mDNS. Its name, address and response are untrusted. The response never grants a session. Pairing authenticates the peer independently.

While a computer accepts connections, it also advertises that through mDNS, so that a paired computer finds it after its address changed. Others on the network see that some computer there runs NEXUS, its address and a random name that changes with every start, but not whose it is. What a search finds is only a guess: a session opens with the paired certificate alone, only addresses of private networks are tried, at most eight per search, and a stranger who answers cannot end the attempts.

Paired computers tell each other the hardware addresses of their network cards, at most four, over the session. With one of them anybody in the same network can ask a sleeping computer to wake up, if its settings allow that. Waking it unlocks nothing.

The `identity init` command creates a certificate and private key in the macOS Keychain or Windows Credential Manager. On Windows, any program running as the same user can read it without a prompt. The CLI prints only the SHA-256 certificate fingerprint. Authenticated diagnostic sessions use that identity. Certificate files contain public data and must be checked against the full fingerprint through an independent channel before importing. Credential replacement, recovery and cross-platform storage still need a security review.

The loopback command creates a separate temporary trust store per endpoint in memory. Each store contains only the expected peer certificate. Both endpoints bind to IPv4 loopback. A ten-second deadline bounds the entire exchange. This preconfigured trust does not address discovery or consent on a LAN.

Pairing runs over QUIC with mutual TLS 1.3 between two computers that do not know each other yet. TLS proves that each holds the key of the certificate it shows. Both then show six digits, made with SHA-256 from both certificates and one random value of each side, and the user confirms on both that they are the same. The computer that calls commits to its random value before it sees the other one. So somebody in between, who has to use a certificate of their own, gets one guess in a million per attempt and cannot try numbers out. Each attempt asks the user once and needs a new one afterwards.

- All depends on the user comparing. Whoever presses **Yes** without looking may trust the wrong computer.
- While **Pair a computer** is open and waits, at most ten minutes, anybody in the network can call and make the question appear, and the computer can be found nearby under its name. Before that and after it, nothing answers.
- The name in the question comes from the other computer and proves nothing.
- After pairing, both computers accept connections from paired computers until the user turns that off. Seeing the screen or using the keyboard still needs **Allow**, unless unattended access is on.
- Approvals travel on that connection, so another device cannot supply them. Somebody on the network path can still block pairing.
- If the connection drops during the final confirmation, one side may keep trust that the other rolled back; sessions then fail because both must trust each other.
- This has had no independent review.

The desktop WebView loads bundled content under a strict CSP and may call only the commands defined in `apps/desktop/src-tauri/src/main.rs`. It never receives the private key. Names and addresses for trusted peers are local labels and carry no authority.

### Keyboard and mouse sharing

These rules hold in the engine and the desktop app. They are tested over loopback, and the keyboard, mouse and screen have been used between a Mac and a Windows PC. The failure cases at the end of this page have not been tried on purpose between two computers.

- Nothing is carried out before the user of the controlled computer agrees, each time or once and for all for a computer (see below). An unanswered request expires after 60 seconds, and one computer controls it at a time.
- One yes covers going back and forth over the edge until control ends. While the pointer is on the controlling computer, its keyboard and mouse are not read. Only the pointer position is looked at, and whether a mouse button is down. The controlled computer shows **Stop** all the time, in the window and in the menu bar.
- Trust and the screen lock are checked again every 250 ms during control. Losing either ends it.
- However control ends, including a crash, silence or a malformed message, every key and button it pressed is released, before the other computer is told.
- While the keyboard and mouse are used on another computer, Control, Option and Escape give them back. So do a full queue, a locked screen, an active password field here and any interruption by macOS. If NEXUS crashes, macOS removes its hold on them.
- What is typed is passed on in memory only. It is never logged or stored.
- The question names the computer by the label saved here, closing it means no, and it disappears when the other side gives up. Answers carry the number of the question, so a late yes cannot approve someone else.
- A computer cannot control another while it is being controlled, or the other way round.
- On Windows, input is refused while the session is locked, or when NEXUS cannot tell. Capture ends when Windows shows a screen of its own, such as an administrator prompt. NEXUS does not ask to run as administrator.
- Closing the window leaves NEXUS running in the menu bar, with everything that was turned on. **Quit NEXUS** ends all of it, and releases held keys and buttons first.
- A reconnected session never resumes control. It has to be asked for again. That also goes for connections that NEXUS opens by itself when it starts, because they were open when it was last used.

### Showing the screen

- The screen is captured only after someone at that computer pressed **Allow** on a question that says so, or let that computer come without being asked, and only until control ends. Trust and the screen lock are checked as for control. A viewer takes no more than four pictures and one second of sound ahead of what it shows, so the other computer cannot fill its memory.
- With **Only watch** the other computer gets the pictures, the sound and the place of the pointer. The computer that is seen leaves out all input itself, so this does not depend on the viewer. It is for one time, until that ends, and changes nothing for a computer that may use this one without asking: that one can still look through files, lock and restart, and is let in fully the next time. One who only watches is not ended for being idle. It can ask for control, and someone at the computer that is seen answers. After a no it cannot ask again for ten seconds. Whoever sits there can also give control or take it back, and what the other one still holds down is let go of.
- Everything on the display that is looked at is sent. The viewer can switch to any display of that computer without another question, and can add an extra one to a Mac, or to a PC with the Virtual Display Driver, which goes away with control. That driver is the work of others, runs on the PC whether NEXUS does or not, and lets any program there send it commands. NEXUS does not check it. This includes notifications and passwords that are shown. What the computer plays is sent too, but never its microphone. The window and macOS both show that it goes on.
- Pictures are sent over the authenticated session only, and never stored on either side.
- When the connection breaks, control ends and everything held is let go of. The viewer waits for up to ten minutes and then asks for the screen anew. That is a request like any other: the other computer checks trust and its lock again, and someone there presses **Allow**, unless that computer may be used without asking. A viewer that was stopped, refused or closed does not ask again by itself. **Hide it there** ends with the connection, so the screen can be seen there in the meantime. The viewer hides it again once it is back.

### Use without asking

- **It may use this computer without asking** is off for every computer. It is turned on per trusted computer, only at the computer that is to be used, and never over the network. It covers the keyboard, the mouse, the screen, files, and locking, sleeping or restarting while this computer is unlocked. Nothing is closed by force. macOS asks once whether NEXUS may control `loginwindow`, which a restart needs.
- A computer that is allowed to look at a screen can also keep what it sees. **Take a screenshot** and **Record the screen** work only there, so the other computer is not told, as it could not know of a photo either. They are saved unencrypted in Downloads.
- **Hide it there** needs the same permission and a screen that is being looked at. The displays turn black, and the keyboard and mouse there are held back, until it is turned off or the use ends for any reason, also when NEXUS quits or crashes. The computer is then as open as it was before: lock it first if someone could be there. Control + Option + Esc there, or Control + Alt + Esc on a PC, locks the computer before its screen shows again. It is no protection against someone who can take the computer: it can be switched off, and a camera, another program that records the screen, or a display plugged in at that moment can show a glimpse. macOS does not let programs hold back keys while a password field is in use, and Windows keeps Ctrl + Alt + Del for itself.
- Whoever holds that other computer, unlocked, can then use this one at any time. Removing the computer ends it, and pairing again does not bring it back.
- While it is on and connections are accepted, this computer does not lock or sleep by itself, so anyone near it can use it. Locking it by hand still ends control, and it cannot be unlocked from elsewhere.
- It is shown as always, with **Stop**. After **Stop**, that computer is asked about again for five minutes.
- NEXUS accepts connections as soon as it starts while this is on for any computer.
- The setting is an empty file next to the trusted certificate. Programs that run as this user could create it, just as they could add a trusted certificate.

### Microphone

- Only someone at the computer with the microphone turns it on, for one connected computer. No message asks for it. macOS asks once whether NEXUS may use it. Windows does not ask, it only has a setting for all programs. Both show a sign while it is on.
- It goes off when it is turned off or declined, the connection ends, trust is removed or that computer is locked.
- The other computer stores nothing, and plays nothing before someone there presses a button. With **Use as microphone** every program there that may use microphones can hear it. The virtual cable for that is the work of others and is not checked by NEXUS.

### Camera

- Only someone at the computer with the camera turns it on, for one connected computer. No message asks for it. macOS asks once whether NEXUS may use the camera. Windows does not ask, it only has a setting for all programs. The light of the camera is on meanwhile, if it has one.
- It goes off when it is turned off or declined, the connection ends, trust is removed or that computer is locked.
- The other computer keeps about the last two seconds in memory, at most 32 MiB, and stores nothing.
- **Use as webcam** on Windows 11 gives the incoming camera to every program of the user that may use cameras, as with a real one. Its pipe can be read by the user who runs NEXUS and by the system accounts of the camera service, not over the network, and the library opens it without lending its identity.
- On a Mac **Use as webcam** gives it to the virtual camera of OBS, which every program with access to cameras can use. OBS is the work of others and is not checked by NEXUS.
- Setting it up on Windows runs NEXUS once as administrator. That NEXUS and the library lie in a folder of the user until then, so a program that already runs as the user could swap them before the question of Windows. This is true of any program installed without an administrator, and a signature would make it visible.

### Files between computers

- Nothing is written before someone at the receiving computer accepts, unless the sender may use that computer without asking. One offer at a time is shown, and none while the screen is locked.
- Files only become new files in the Downloads folder, or in another one that the sender chose. Only a computer that may use this one without asking can choose, while the screen is unlocked. It could put them there before by controlling this one. Names lose slashes, hidden characters and anything Windows treats as a device. A folder becomes a new folder there, and the names inside are cleaned one by one, so nothing can climb out of it. Links inside a folder are not followed when it is sent. Nothing is replaced or opened.
- A file gets its name only once all of it arrived and its SHA-256 is right. Otherwise it is deleted, or kept for up to ten minutes if the connection broke. Then only the same trusted computer can go on with it, without another question, and only with the files that someone agreed to. If NEXUS is killed on the way, a hidden `.nexus-….part` file can stay.
- A computer that may use this one without asking can also look through its folders and get files, while the screen is unlocked. Nobody is asked, and only the progress of the files is shown here. It can also search them by name. It is no more than that computer could do before by controlling this one, but it is faster and less visible. All others are refused. Hidden files are left out of the list, which does not protect them. It can see the beginning of a text or a small picture of a file, for which the system opens that file as it does for its own previews.
- That computer can also make folders, rename things and move them to the Trash, never delete them for good. A disk without a Trash refuses. The History names what was changed. The same limits do not hold for what it does by controlling this one.
- A computer that was asked for files can send other ones than those, once, with the names it likes. They go to Downloads like any others.
- What arrives is marked as coming from elsewhere, for macOS and Windows as browsers do it, so that they warn before a program among it runs. A disk that cannot keep the mark loses it.

### The same folder on both

- It begins only once someone has chosen a folder on each computer. Then the other computer can read, change and delete what is in that folder without a question, also while the screen here is locked. It learns the names, sizes and times of the files there and nothing outside of it.
- A computer that was taken over can fill the disk through it, or replace the files. What was there before stays in `.nexus/kept` until someone deletes it. Neither side can touch that folder of the other one.
- Paths from the other side are checked part by part. They cannot leave the folder, name something hidden or go through a link. A file gets its place only once its SHA-256 is right, and keeps the mark that it came from elsewhere, so the system may warn before it opens a program.
- What both had is remembered next to the settings, in `same/`, with names and SHA-256 but without content. It is deleted when it is stopped or trust is removed.

### Messages, links and notifications

- Any paired computer can write while it is connected, up to 20 messages in ten seconds. They are shown as plain text without characters that turn it around, stay in memory and are gone once NEXUS is closed.
- A link opens only when someone presses its button, which names the site. Only `http` and `https` with plain characters are opened. The site itself is not checked.
- Notifications name the other device and what it does, never what it wrote, because they may show on a locked screen. The user can turn them off, so their absence proves nothing.

### Copied text, pictures and files

- Sharing is off at every launch. Copies move only while it is on at both computers, trust holds and neither screen is locked. It needs no approval per copy, so a trusted computer that shares can replace what is on this clipboard.
- Text copied before sharing was turned on is not sent. Text that programs mark as secret or short-lived, as password managers do, is not read. A password copied from a program that does not mark it is sent like any other text.
- Only text up to 1 MiB and pictures up to 32 MiB are shared. They are never logged, stored or shown. A picture that arrives must be a PNG of at most 50 million pixels, and is unpacked by macOS or by the `image` library before it goes on the clipboard. A picture may carry notes of the program it was copied from. The latest copy stays in memory until the next one or until sharing is turned off.
- Copied files up to 100 MiB in all follow the same rules, and they are read from the disk and sent without a question. At the other computer they wait in the cache folder of NEXUS and never open or replace anything by themselves. Only the latest ones are kept, until the next start. So a trusted computer that shares can put files on this disk, one lot at a time.
- On macOS, NEXUS reads the clipboard only after the user has always allowed it, apart from one read when sharing is turned on, which lets macOS ask. That text is dropped.
- **Keep what you copy** is off at first. When it is on, the last 20 texts up to 256 KiB each stay in memory, and are never written to the disk or sent. Anyone who uses this computer, also from afar, can see them there. Texts marked as secret are left out, but not every program marks them.
- **Type the copied text there** reads the clipboard once, when it is pressed, also a text that is marked as secret. It goes to the other computer as keys, into whatever is in front there.

### History

- A computer that may use this one without asking can see which programs are open here and close them, also without saving. The names of programs are shown, not the titles of their windows. Programs that run as administrator on Windows, or as another user, stay out of reach. History notes what was closed.
- The app notes on this computer when another one connects, sees or controls it, looks through its folders, asks for files, or locks, sleeps, restarts or hides it, and which files were sent either way. The names of up to five files are kept with each entry. A phone is noted in the same way, under the name it gives itself, but not each click or app it opens. What is typed or copied is never noted.
- It is a plain file next to the settings, `history.jsonl`, that on macOS only this user can read. It is not sent anywhere, and older entries are dropped once it is larger than 512 KB.
- It helps to notice something, but it proves nothing. A computer that may control this one can clear it, and so can any program of the same user.

### Phone control

`nexus-phone` lets one phone move the pointer, click, type and exchange clipboard text, look at its displays and hear what it plays. That is full control of the signed-in user's session, so these rules apply.

- It is off at launch and starts only from the Phone page. macOS permission to control the computer is also required (Accessibility, or System & App Protection Override since 27.3), and NEXUS refuses to start with permission for chosen apps only.
- The QR code carries a random 256-bit secret. It is held in memory, never written to disk, and replaced each time the feature starts. Anyone who sees the code while the feature is on can take control.
- The connection uses `Noise_NNpsk0_25519_ChaChaPoly_SHA256` over a WebSocket on TCP port 49050. The computer uses the `snow` library. The phone uses a small handshake written for this project on top of the noble cryptography libraries. It is tested against `snow` but has had no independent review.
- The phone can lock, sleep or restart the computer, each after a second tap. All three end its control.
- Messages are a fixed list with size limits. A phone can open an installed app by its listed name, without arguments, but cannot run a command.
- The phone can look through the folders of the signed-in user and get files from there without a question at the computer, because it can already open them with the pointer. Hidden files are not listed and paths to other computers are refused. It can also search them by name and ask for whole folders, of up to 1,000 files. History notes it.
- The phone can look at any display, and hear what the computer plays, whenever it is connected, without another question, because it can already do everything there. The dashboard says so while it does. macOS must allow NEXUS to record the screen. Pictures and sound have a random key of their own, sent through the Noise connection and used for one viewing. They are opened in a web view that loads nothing from the network and gets nothing else, and any piece that is changed, repeated or missing ends the viewing. Nothing is stored.
- Files from the phone go only into Downloads, as new files. Names lose any folder, leading dot and hidden or reordering characters, an existing file is never replaced, and an unfinished file is deleted. NEXUS never opens a received file. A phone can still fill the disk, at up to 4 GB per file.
- Files also go to the phone when someone at the computer picks them in the system dialog or drops them on the window. The WebView never sees their paths. The phone keeps them inside the app until its user opens or saves them, and cleans their names in the same way.
- One phone is connected at a time, and the dashboard names it and offers Stop. A new phone with the same code replaces the old one.
- Locking the computer disconnects the phone. The Windows check has not been tried yet, and Linux has none.
- Held buttons are released when the phone disconnects or goes silent for six seconds.

Before connecting two machines, test these failure cases.

| Threat | Required behavior |
| --- | --- |
| Nearby device copies a trusted name | Discovery grants no privileges. Verify identity and require approval on both devices. |
| Trusted device requests a different feature | Check each grant locally and reject unapproved actions. |
| Peer goes offline during a key press | Expire ownership, release held input and restore local control. |
| Old input arrives after a handoff | Reject stale session and ownership identifiers. |
| User locks the screen or revokes access | Stop the affected session and require fresh approval. |

These are design requirements. Input between two computers has been used between a Mac and a PC, but these failures have only been tested over loopback.
