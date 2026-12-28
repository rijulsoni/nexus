# Using NEXUS

You need NEXUS on both computers, in the same version, and for the first connection both in the same network.

## Pair two computers

1. Open NEXUS on both. If it asks for it, create an identity.
2. On both, choose **Add a computer** on the left and press **Pair a computer**.
3. The other computer appears in the list. Press **Pair** beside it, on one of the two only. If it does not appear, enter the address that the other one shows.
4. Both show a number with six digits. If it is the same on both, press **Yes, the same** on both.

If the numbers differ, press **No, it’s different**: another computer may be sitting in between.

If Windows Firewall asks, allow private networks.

## Connect

The two connect by themselves after pairing, and **Accept connections** is on at both. Later, press **Connect** on the one you sit at. If it keeps trying, look whether **Accept connections** is still on at the other one, under **Settings**.

NEXUS remembers both and goes on by itself the next time it starts. **Disconnect** ends that. If the router gives the other computer a new address, NEXUS looks for it in the network.

## See and use its screen

Choose the computer on the left and press **Open its screen**, and **Allow** on the other computer. **Only watch** there lets this computer see the screen and the pointer but do nothing, for showing something to somebody. Whoever watches can press **Ask for control**. On the computer that is seen, **Give control** and **Only watch** in NEXUS change it at any time. A Mac asks once for **Screen & System Audio Recording**; quit NEXUS and open it again after allowing that.

- **Full screen** or F11 fills your screen. At the top edge a small bar leads back.
- **Next display** in **More** shows the next display of that computer.
- **More** has the rest: a screenshot, a recording, a second window for another display, an extra display, **Hide it there**, shortcuts such as the Start menu, and the quality. **Data saver** is for slow or paid connections.
- **Zoom** in **More** enlarges the picture up to three times. Move the pointer to an edge to see the rest. **Zoom … ×** at the top shows the whole screen again. The other computer then sends more pixels, so it uses more data.
- Drop files on the picture to send them.
- **Type the copied text there** in **More** types what you copied here, up to 5,000 characters, for places that refuse to paste. First click where it should go. **Stop** ends it.

In **Settings**, **Open the other screen from anywhere** sets keys that bring up the screen you saw last, whatever is in front. It is off at first.

## One keyboard and mouse for both

Press **Use my keyboard there**, and **Allow** on the other computer. Move the pointer over the edge towards it, and back the same way. The button with the two arrows, at the top right, sets on which side it stands.

Control + Option + Esc, or Control + Alt + Esc on a PC, takes the keyboard and mouse back at any time. On a Mac, NEXUS names the permission it needs the first time.

## Files and copied things

**Files** sends files or shows the folders of the other computer. What arrives is in Downloads, marked as coming from elsewhere, so the system may warn before it opens a program. **Copy and paste**, on at both, passes on what you copy. It is off again after each start.

With a folder of the other computer open in **Files**, **Send files here** puts files into that folder instead of Downloads. Nothing there is replaced. Both computers need a version that knows this.

**Search by name** in **Files** looks in the folder that is shown and all inside it, or in all the usual folders at the beginning. Hidden files are left out.

With something chosen in a folder, a row above the list offers more:

- **Preview** shows how a text begins or a small picture, without getting the file.
- **New folder** and **Rename**. Nothing is replaced.
- **Move to Trash**, or **Recycle Bin** on a PC. Get things back at that computer. USB sticks and similar disks may have none, and then nothing happens.
- **Pin** puts the open folder at the beginning of **Files**.

## One folder on both

On the page of the other computer, press **Choose folder…** next to **One folder on both**. Do the same on the other computer. From then on, new, changed and deleted files go both ways whenever the two are connected, within about half a minute.

- Nothing is lost: a file that is replaced or deleted from the other side moves to **Old versions**, a folder named `.nexus/kept` inside yours. NEXUS never empties it, so delete there what you no longer need.
- If a file was changed on both sides, the later one keeps its name and the other one stays next to it as “(other version)”.
- If more than half of the files were deleted on the other side, and at least ten, NEXUS asks first.
- Left out: hidden files, links, empty folders, and names that Windows cannot have. At most 20,000 files.
- **Stop** ends it. Both folders stay as they are.

It is no backup. Keep one of what matters.

## What you copied before

Turn on **Keep what you copy** in **Settings**. **Copied texts** on the page of a computer then shows the last 20, and a press copies one again. They stay in memory and are gone once NEXUS is closed. Texts that a password manager marks as secret are left out, but a password that you copy elsewhere is not.

## Messages and links

**Message** writes to whoever is at the other computer. If you send a link, a button there opens it in the browser. Messages are gone once NEXUS is closed.

## Camera and microphone

**Camera and mic** offers one of yours to the other computer. Nothing is seen or heard there until someone presses **Watch** or **Listen**. For Zoom and similar programs:

- **Webcam**: works on Windows 11. A Mac needs the free [OBS](https://obsproject.com/download); NEXUS names the steps.
- **Microphone**: needs a virtual cable, [VB-CABLE](https://vb-audio.com/Cable/) on Windows or [BlackHole](https://existential.audio/blackhole/) on a Mac.

**Reduce noise** takes out a fan or hiss, but not typing.

## Reach a computer where nobody is

On that computer:

1. On the page of the other computer, turn on **It may use this computer without asking**. Whoever holds that other computer can then use this one at any time.
2. In **Settings**, turn on **Open when you log in**.
3. If you like, choose a time for **End unused control** there, so that a screen you forgot to close does not stay open.
4. Keep it plugged in, unlocked and with its lid open. It then stays awake by itself.

From another network, such as from the office, install a private network like [Tailscale](https://tailscale.com) on both and enter the Tailscale address in the details of the computer in NEXUS, behind the three dots at the top right of its page. Nobody has confirmed this way with NEXUS yet.

**Power** on the page of a computer has **Lock**, **Sleep** and **Restart**, for now, for a time, or for when the files have arrived. For a later one, NEXUS has to stay open and connected. NEXUS shows what is planned at the top of every page and can cancel it. **Settings** has the same for locking this computer or putting it to sleep.

After any of them someone has to be there to unlock it. **Wake** wakes a sleeping computer only within the same network, and only if its settings allow that.

**How busy it is** in the details of a connected computer shows its processor, its memory and the free space on its disk.

**Programs** below it lists what is open there and what each takes. **Close** asks a program to close, and it may ask there about unsaved work. **Force…** ends it at once, and what is not saved is lost. A PC also says which ones do not respond. The Explorer, the Finder and NEXUS itself are left out, and so is what runs without a window. The other computer has to allow **It may use this computer without asking**.

The list of computers shows the battery of a connected laptop. While you look at its screen, a warning appears at 20% and below if it is not plugged in.

**Notifications** in **Settings** tells you when another device connects, sees or uses this computer, or writes to you, while NEXUS is not in front. macOS asks once whether NEXUS may do that.

**History** on a computer lists what the others did with it: when they connected, saw or controlled it, looked through its folders, moved files, or locked and restarted it. A connected phone is listed too. It stays on that computer. Whoever can use the computer can also clear it.

## Settings

**Colours** is light, dark or like the system. **Look for new versions** is off at first. When it is on, NEXUS asks GitHub once a day and shows at the bottom left if there is a newer one. You install it yourself.

## Phone

Choose **Phone**, then **Connect a phone**, and scan the code with the NEXUS app on the phone. The [README](../README.md#phone-app) says how to start that app. Both must be on the same Wi-Fi.

**More**, then **Files** shows its folders. Tap a file to get it. Then **Open** or **Save** it.

**Screen** shows the screen to touch.

- The speaker button plays the computer’s sound on the phone. It is off at first, and the computer itself goes on playing too.
- With several displays, the button with two screens goes to the next one.

In the computer’s folders:

- **Search by name** looks in the folder that is shown and all inside it, or in all the usual folders at the beginning.
- **Select** takes several files and whole folders at once, up to 1,000 files in a folder. On Android, **Save all** makes the same folders on the phone. An iPhone gets the files without them.

## When something does not work

| What you see | What helps |
| --- | --- |
| It does not connect | NEXUS open on both, **Accept connections** on at the other one, the same network, and the firewall allowing it. Guest Wi-Fi often keeps devices apart |
| “A different device answered at this address” | The address belongs to another computer now. Wait for the search, or correct it in the details |
| It asks for an update | Both computers need the same version |
| A permission was given on a Mac, but NEXUS still asks | Quit NEXUS and open it again. After an update, remove it from the list in System Settings and add it again |
| Something is slow | Run the **Connection test** in the details of the other computer. It says whether the network is the reason. It uses up to 100 MB |
| The screen is slow or blurred | Use 5 GHz Wi-Fi or a cable. Choose **Data saver** in **More** |
| Task Manager ignores the mouse | It runs as administrator. Close it at that computer |
| Zoom does not list the camera | Turn on **Use as webcam** first, then start Zoom again |

For anything else, open an issue with the versions of both systems and what NEXUS said. Leave out your addresses.
