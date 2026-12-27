# V1 diagnostic exchange

The experimental ALPN is `nexus-diagnostics/1`. The client opens one bidirectional QUIC stream after mutual TLS authentication. No early data is used.

Each message starts with a four-byte unsigned big-endian payload length. Reject zero or more than 65,536 bytes before allocating the payload. Read exactly that many bytes and decode one protobuf Envelope. The Rust definitions in `crates/nexus-protocol/src/lib.rs` are authoritative.

| Tag | Type | Meaning |
| --- | --- | --- |
| 1 | uint32 | Version 1 |
| 2 | enum | Hello 1, HelloAck 2, Ping 3, Pong 4 |
| 3 | uint64 | Sequence starting at 1 |
| 4 | bytes | 16 random bytes chosen by the client per session |
| 5 | bool | Diagnostic capability, required true |

Hello and HelloAck share sequence 1. Each Ping increments the sequence and its Pong echoes the same value. Only one request is outstanding. A session ID associates messages with an exchange. The TLS layer authenticates peers.

The loopback harness stops after 100 complete ping pairs or fails on timeout, truncation, authentication failure or any unexpected message. It excludes setup and Hello from the RTT samples. The nearest-rank percentiles are the 50th and 95th sorted samples. Failed runs report an error instead of partial percentiles.

## Phone link

Each WebSocket binary frame is one Noise message. The phone sends the first handshake message, the computer answers, and all later frames carry one JSON object with a type in `t`. The prologue is `nexus-phone/1`. The phone must send `hello` first. Then it may send `ping`, `move`, `point`, `scroll`, `click`, `hold`, `swipe`, `zoom`, `text`, `key`, `media`, `setclip`, `getclip`, `apps`, `launch`, `lock`, `power`, `file`, `filestop`, `got`, `saved`, `fileerror`, `screen`, `room`, `hear`, `seen`, `screenoff`, `look`, `take`, `untake` and `find`. The computer sends `hello`, `pong`, `clip`, `apps`, `error`, `got`, `saved`, `fileerror`, `file`, `filestop`, `screen`, `screenoff`, `folder`, `nofolder` and `found`. After `file`, which gives a name and a size, the contents follow in messages whose first plaintext byte is zero instead of `{`. The computer answers each with `got` and the last with `saved`, and the phone keeps at most 128 KiB unanswered. Files to the phone work the same way in the other direction, except that `file` and every message about it also carry an `id`, which counts up from 1 on each connection. Answers about an earlier `id` are ignored, and claiming more than was sent ends the connection. Unknown types, unknown fields and out-of-range values end the connection. The Rust types in `crates/nexus-phone/src/lib.rs` are authoritative.

`power` names `lock`, `sleep` or `restart` in `w`. An older computer would end the connection, so the `hello` of a newer one has `power`. The computer answers only with an `error`, or acts within a second.

`screen` gives the phone's room in pixels and asks for a display. The computer's `hello` says with `screen` that it can do that. It answers with a new random key `k`, or with `screenoff` and the reason. Pictures then follow as WebSocket text frames, outside Noise: each is the base64 of one piece sealed with AES-256-GCM under `k`. The nonce is four zero bytes and the number of the piece since that key, from 0, as eight bytes, big-endian. The first byte of a piece has bit 0 set when the picture needs none before it and bit 1 for the last piece of a picture; at most 32 KiB of H.264 with start codes follow. The phone answers each picture with `seen`, and at most three wait for that. `room` tells a new size, and `point` puts the pointer at a place on that display, from 0 to 1.

A computer whose `hello` has `hear` knows more. `screen`, `room` and `point` may name a display in `d`, below 16. Without it they mean the main one, which is 0 and also stands in for one that is gone. A `room` with another `d` switches the pictures over, beginning with a whole one. The computer's `screen` says in `n` how many displays there are. `hear` turns the sound of the computer `on` or off for this viewing, and it is off at first. Its pieces come among those of the pictures, sealed and counted like them, also between the pieces of one picture. Their first byte has only bit 2 set, and 16-bit sound follows, left and right in turns, at 48,000 Hz, little-endian. They get no `seen`. Silence is not sent, and on a slow network pieces are left out.

`look` asks what is in the folder `n` of the folder `p`, or in `p` if `n` is empty, or where to begin if both are, without the first `from` entries. The `hello` of a computer that can do that has `files`. `folder` answers with the whole name of the folder, that of the one above, and as many entries as fit in 48 KiB: `n` is the name, `s` the size, which folders lack, and `p` where it is, if not simply in there. `more` says that others follow. `nofolder` gives the reason why not. One folder is looked into at a time. `take` names a file in the same way. It then comes with `file` like one that was sent from the computer, or an `error` says why not.

A computer whose `hello` has `find` knows more. `find` asks for files and folders with the words `s` in their names, in the folder `p` and all inside, or wherever one begins if it is empty. `found` answers with that folder, the `words`, and as many `entries` as fit in 48 KiB, each with `p`. `more` says that there may be others. A search ends when something else is asked, and otherwise after 20 seconds. `take` may also name a folder. All files inside then follow, at most 1,000, without hidden ones and links. Their `file` says in `within` which folders they belong into, with `/` between them. Any `file` says in `left` how many wait behind it, if there are some. `untake` drops those that the phone asked for and that have not begun.

## Keyboard and mouse sharing

`nexus-control/3` (message version 10) runs over a session, in either direction, whichever side opened it. The controlling computer opens one bidirectional stream on an authenticated connection and sends `Request`. The other computer asks its user, then answers with a lease number, or with zero and a reason. Frames are length-prefixed protobuf of at most 1 KiB. The Rust types in `crates/nexus-control/src/wire.rs` are authoritative.

- Keys, buttons and scrolling travel on the stream. Each carries the lease and a sequence number that counts up by one. A gap or a foreign lease ends control.
- Pointer movement travels in datagrams that hold the total movement since the lease began, so a lost one is made up for by the next. Every stream message repeats that total, so a click lands where the pointer was.
- Keys are USB HID usages, which name the physical key. `Request` may say which system the controlling computer runs, and the controlled one then translates shortcuts if its own differs. A repeated key-down means the key is still held.
- `Request` names the edge of the controlled computer that leads back. When the pointer is pushed over it, the controlled computer sends the lease again with the height, from 0 to 1, or at the top and bottom the distance from the left, and carries out nothing until `Enter`, which says at what height the pointer comes in again. The lease and the beats go on meanwhile. The pointer does not leave while a key or button is held.
- With `screen` in the `Request`, the controlling computer opens one more bidirectional stream after the lease and writes the room it has for the picture. The other computer answers with video of one display, at first the main one: for each picture one byte, 1 if it needs none before it, a four-byte big-endian length of at most 8 MiB, and H.264 with start codes. The viewer writes a 1 for each picture it has dealt with, and at most four are on their way without one. It writes a 2, then its width and height in pixels as two bytes each, big-endian, the number of the display it wants as one byte, the quality as another (0 automatic, 1 sharp, 2 little data), and 1 if it wants no sound or 0, first of all and whenever they change. The pictures fit into that. Display 0 is the main one, a number that does not exist means that one too, and the answer with the lease says how many there are. It may also say `extra`. Then 255 stands for one more display, which the other computer adds in the size of the viewer and removes once another one is wanted or control ends. `Point` then places the pointer on that display, from 0 to 1 in each direction. If the `Request` also asks for `sound`, what the other computer plays comes among the pictures, with 2 for the byte: 16-bit stereo at 48,000 Hz, little-endian, without silence. It is not held back by the four pictures. The end of either stream ends control.
- The user of the controlled computer may allow only watching, and the lease then comes with `watching`. All input is left out there, `extra` is not offered, and 255 stands for the main display. If the `Request` says with `pointer` that the viewer can draw it, the place of the pointer comes among the pictures whenever it changes, with 3 for the byte: how far to the right and how far down it is, of 65,535, two bytes each, big-endian, or nothing while it is on another display. A viewer that does not know `watching` shows the screen, and its input does nothing.
- While it only watches, the viewer can send `Ask` among its input. The user there gives control, takes it back or refuses with another `Answer` for the same lease, with `changed` set and `watching` as it is from now on. It comes only if the `Request` says `changes`. What was held is let go of before that.
- The viewer can send single characters of a text among its input, which are typed as they are, whatever the keyboard layout. Line ends and tabs are the keys for them, and other control characters are left out. It does so only if the answer with the lease has `letters`.
- A beat goes out every 250 ms. After 1.5 seconds without a message the controlled computer ends the lease.

## Long-lived sessions

ALPN `nexus-session/1` uses the same framing, Envelope and ordering rules on one bidirectional stream. The client sends Hello, then a Ping one second after each reply. There is no message limit. Either side ends the connection after five seconds without the message it is waiting for.

The listener checks trust before accepting and on every message. It keeps one session per certificate. Application close codes are 0 for a normal end, 1 when trust was removed and 2 when a newer session from the same device took over. The client does not retry after codes 1 and 2 or after a TLS rejection. Any other failure is retried after 1, 2, 4, 8, 16 and then 30 seconds, plus up to 25 percent. The delay resets once a session has lasted ten seconds.

## Versions

Once a session is open, each side sends one one-way stream: the byte `V`, the message version of `nexus-control/3` in four bytes, big-endian, and its system in one (1 Mac, 2 Windows, 0 unknown). More may follow in later versions. Versions before this one drop the stream and send none. The app then says which computer has to be updated before anyone presses **Control**.

## Battery

A computer with a battery sends one one-way stream when a session opens, and again within a minute whenever this has changed: the byte `B`, how full it is in percent (0 to 100), and 1 if it is plugged in or 0. More may follow in later versions. A version that does not know it drops the stream.

## Copied text and pictures

What is copied on one computer goes to the other on one-way QUIC streams of an authenticated session, one message per stream, in either direction. A message is `Sharing` (on or off), `Text` (UTF-8, at most 1 MiB) or `Picture` (PNG, at most 32 MiB). A version that does not know pictures drops them.

- Each side says when its user turns sharing on or off. The starting state is off.
- They are sent only while both sides share, and dropped on arrival if the receiver does not.
- Only the latest copy counts. Nothing is queued, sent again or caught up on after a reconnect.
- What just arrived is not sent back.

## Files

Files use one-way streams of an authenticated session as well. Their first byte tells them from copied text: `F` for an offer, `A` for the answers to one. The Rust definitions in `crates/nexus-transport/src/transfer.rs` are authoritative.

- `F`, a four-byte length and `Offer`: a random 16-byte number and 1 to 10,000 files with name, size and the folders they are in, at most 32 deep. A file has at most 64 GiB and an offer 4 MiB. Once accepted, the same stream carries each file in turn, followed by its SHA-256.
- An offer can be marked as copied. Then it has at most 100 MiB in all, and is meant for the clipboard of a computer that shares it. An older version does not know the mark and asks as usual.
- `A`, the number of the offer, and then messages with a four-byte length: `Asking`, `Accepted`, `Taken` (bytes written so far), and `Saved` or `Failed` with a reason.
- At most 2 MiB are on their way to the other disk. While the keyboard or a screen uses the session it is 128 KiB, at up to 3 MB a second, and other streams go first.
- An offer has a random `key`. If the connection breaks after `Accepted`, the receiver keeps what it has for up to ten minutes. The sender may then offer the same files with the same key and `again`, over another connection. The receiver sends `From`, the number of complete files and the bytes of the next one, before `Accepted`, and the stream goes on there. The SHA-256 is still that of the whole file. If everything had been saved already, `Saved` follows at once. Without a key of 16 bytes, and for copied files, nothing is kept.
- Resetting the stream cancels the offer or the transfer. A version that does not know offers never answers, and the sender gives up after ten seconds, or later when the offer is long.

## Connection test

`T`, a random 16-byte number and a byte begin a one-way stream. After 1 come bytes to be counted, for 1.5 seconds or 48 MiB at most. The answer is `t`, the number, and how many came in how many microseconds, eight bytes each, big-endian. For 2 the answer is `t`, the number and as many bytes. One test is answered at a time, and these streams give way to all others.

## Looking through folders

A question is one one-way stream: `L` and `Ask`, with a random 16-byte number and either a folder or the files that are wanted. The answer is another: `l`, the number and `Tell`, with the reason why not or the folder's contents. The Rust definitions in `crates/nexus-transport/src/browse.rs` are authoritative.

- An empty folder name asks where to begin: the usual folders of the user and the disks. Any other is a whole path on a disk of the asked computer. Paths to other computers are refused.
- At most 5,000 entries are told, without hidden ones. Four questions are looked into at a time.
- For wanted files the question names a key, and up to 1,000 paths. After the answer the files come as an `F` offer with that key, which is how the asking computer knows them.
- The same question can instead ask the computer to lock (1), sleep (2) or restart (3). The answer comes first, and it acts within a second. It can also ask it to hide its screen from whoever is there (4) or show it again (5), which is answered once done, and only while the asking computer looks at that screen. A version that knows folders but not this answers that it does not know the question.
- A question can also search: a folder, or nothing for the usual ones, and words that the names must all have. The asked computer looks for up to 20 seconds, follows no links and tells at most 200 entries, the nearest first. It says whether there may be more.
- A question can carry a message of up to 4,000 characters for whoever is there. It is answered once it was taken, and needs only trust. A version that does not know searching or messages says so, or says no.
- A question can ask what a file looks like. The answer is how its text begins, up to 32 KB, or a picture of at most 512 pixels a side that the system makes, or nothing.
- A question can ask for a new folder (1), another name (2) or the Trash (3), for up to 1,000 paths at once. Names have to be possible on both systems. Something with that name is never replaced. Disks, the usual folders and whatever they are in stay as they are. A disk without a Trash refuses.
- A question can name a key and a folder, by its whole name. The next offer with that key from the same computer, within two minutes, is saved in that folder instead of Downloads. The folder has to exist. A version that does not know this says so, and the files are not sent.
- A question can ask how busy the computer is. The answer has its processor in percent, and its memory and the disk of the user in bytes. It needs only trust.
- A question can ask which programs are open. The answer has the number of the process, the name, the processor in percent and the memory in bytes, both with its helpers, and whether it responds. The same question with a number and the name that belongs to it asks that program to close, or ends it with `force`.
- A version without any of this drops the question, and the asking computer gives up after 35 seconds.

## The same folder on both

Questions and answers are one-way streams as above: `Y` and `Ask` with a random 16-byte number, then `y`, the number, a four-byte length and `Tell`, and what follows it. The Rust definitions in `crates/nexus-transport/src/same.rs` and the rules in `crates/nexus-core/src/same.rs` are authoritative.

- Each side asks about every ten seconds for the list of the other: path, SHA-256, size and time of each file, and the SHA-256 that both had last. A deleted file is listed without its own SHA-256. If the list has the SHA-256 that the question names, it does not follow again.
- A file that is missing from the list means nothing. Only a side that had it in common with the other, and did not find it in two looks in a row, says that it was deleted.
- Then each side asks for the files that it lacks, by path and SHA-256. Each side changes only its own disk.
- If only one side changed a file since both had the same, that one counts. If both did, the later one does, and the other is renamed. Both sides come to the same result from the two lists.
- Each folder has a random mark in `.nexus/id`. If it is missing, nothing happens. If the mark of the other side changes, what both had last is forgotten, and so nothing counts as deleted.
- While the keyboard or a screen uses the session, files go at up to 3 MB a second, and other streams go first.

## Microphone

One one-way stream of an authenticated session for as long as the microphone is on: the byte `M`, then pieces of sound, each after its size in two bytes, big-endian, at most 19,200. The sound is 16-bit, one channel, at 48,000 Hz, little-endian. The end of the stream says that the microphone is off, and stopping it at the other end declines it. An older version drops the stream.

## Camera

Each picture is a one-way stream of an authenticated session: the byte `C`, then 1 if it needs no picture before it or 0, then H.264 with start codes, at most 4 MiB. `C` alone says that the camera is off. `C` and 2, in the other direction, declines it. The sender has at most three pictures on their way that have not reached the other computer, and other streams go first. An older version drops these streams.
