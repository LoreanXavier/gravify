# Between two gravify in a Jam

Spotify's Jam carries neither a changed key and tempo nor files of the host. Two gravify in the same Jam can tell each
other through a channel of their own. This file says how they find each other, what protects the channel and what goes
through it. `jam.md` describes the Jam itself.

State on 1 January 2027: built. The crate `gravify-together` is the channel (sections 1 to 4), `gravify-engine/src/together`
uses it (sections 7 to 9), the switch is in `gravify-ui/src/jam.rs` and the settings (section 5). It is off until somebody
turns it on. Nobody has tried it in a live Jam.

**Evidence.** This is a design of our own, nothing of it is read from Spotify's client. What it needs from Spotify's session
comes from `jam.md` §5.2 and is `unconfirmed` against a live Jam:

- that a guest gets the same `join_session_token` as the host, also after joining over a short link or nearby,
- that `session_owner_id` is the same text for all members,
- whether the token changes when somebody is removed or the host changes.

If the first is wrong, two gravify never meet. If the second is wrong, the guest does not believe the host. In both cases the
Jam works as it does without the channel.

## 1. How they find each other

Looked up on 1 January 2027: crates.io, the documentation of iroh, BEP 5 and BEP 44, Cloudflare's prices.

| | Behind usual home routers | Cost for the owner | Terms and dependence | Adds |
| --- | --- | --- | --- | --- |
| **iroh 1.7 with mainline 8 (chosen)** | Direct in about 9 of 10 networks, which is what its makers say, we have not measured it. Otherwise over a relay | None | Relays of n0 are free "for development and hobby use only", see below. The DHT belongs to nobody | Section 6 |
| Own QUIC or Noise over UDP, STUN and the DHT | Direct only. Nothing behind two strict routers or carrier NAT, common with mobile and some home lines | None | Public STUN servers | Little, but hole punching and changes of the network would be ours to write and keep |
| libp2p 0.57 | Its own measurements say about 70 % for hole punching | None | Public relays of IPFS allow only short, small connections | About as much as iroh, with more parts |
| WebRTC (str0m 0.26, webrtc 0.21) | Needs a TURN relay in the same cases | A TURN server | Needs a place to exchange offers all the same | Large, made for sound and pictures |
| Only the local network | Not at all | None | None | Little |
| A relay of our own, for example a Cloudflare Worker with a Durable Object | Always, every byte goes through it | None up to 100 000 requests and 13 000 GB-s a day, 20 incoming WebSocket messages count as one request. Then it stops for the day | The owner has an account, an address and the duty to keep it running, and sees IP addresses | WebSocket is there already |

All candidates have licenses that go with GPL-3.0-or-later (MIT, Apache-2.0 or BSD) and run on Windows, Linux and macOS.
iroh brings Mozilla's list of certificates under CDLA-Permissive-2.0 (`webpki-roots`, `webpki-root-certs`). Read on 1 January
2027: it is a license for data. Whoever passes the data on has to pass on the text of the license too (2.1), it says nothing
about what is made with the data (3.1), and it asks nothing of a program that contains it. So it adds no condition to the code,
and the list stays data of its own beside it. `THIRD_PARTY.md` has the text. Neither the FSF nor the SPDX list says whether it goes with
the GPL: this is our reading, not that of a lawyer.

**The relays of n0.** The documentation says: free, no account, no promise that they run, limited in speed by a number that is
not published, and only the latest release of iroh is supported. A page with further terms was not found. gravify is a free
hobby program and uses them for the first contact, for the other small messages where no direct way exists, and for files only
slowly (section 9). Two things follow: a gravify that is a year old may no longer get a relay, and n0 may ask us to stop. Then
what is left is direct connections to addresses in the record below, in the same network, over IPv6 or with an open router.
That is accepted while the channel is off by default. The relays stand in one list, `RELAYS` in `net.rs`, so an update can change them,
and no address in a record leads to another one. When none of them answers, the record has only the direct addresses, and a
connection that is there already stays. Nothing is said about it, because nothing else breaks. A relay of our own can be added
to the list. The owner would have to run it, so there is none.

**The meeting place.** The host writes one small sealed record into the DHT of BitTorrent (BEP 44, at most 1000 bytes), guests
read it. Nobody has to run anything. Nodes forget a record after about two hours, so the host writes it again every 50
minutes and when its address changes. Guests do not write, but everybody who knows the token could: see section 3. No node of the
DHT is kept: one is started for a question and
ended after it, and it never answers others. The price: some company or school networks block BitTorrent, and there the two do not
meet. n0 has a similar service over HTTPS. It is not used, because then one company would see all Jams of gravify.

**The local network** needs no search of its own. The record has the local addresses too, and iroh changes to the direct way
when there is one. Listening for multicast would add a package and fail where Windows treats the network as public.

Opening ports of the router (UPnP) is switched off: a music player should not change the router.

## 2. Who talks to whom

A star. Guests connect to the host and never to each other. So a guest's IP address is seen by the host only, not by the
other guests, and the host's by every guest.

```text
host:   identity ─► record ─► meeting place ◄─ record ◄─ guest
        accept  ◄─────────── connection ◄──────────────── dial
        "state of key and tempo", pieces of files ──────►
        ◄────────────── wishes (which piece), clock
```

Nobody connects without a Jam and without the yes of the user (section 5). Before that nothing exists: no socket, no thread,
no question to the meeting place.

- **Looking.** Most hosts use the official client, so a guest mostly finds nothing. It asks after 2, 4, 8, … seconds and
  then every 5 minutes, and at once after sleep or a change of the network.
- **Lost connection.** The guest first tries the last address, then the meeting place.
- **Gone.** Both sides say goodbye when they end. Whoever is silent for 40 seconds counts as gone. A ping goes out after 15
  seconds without anything else. After sleep or a change of the network it goes out at once and must be answered within 6 s.
  The program says so with `Channel::woke`. A new address is noticed by the channel itself.

## 3. Keys

Nothing that leaves the PC has the token in it or can be used to find it out, as long as the token cannot be guessed. Its
length and randomness are Spotify's matter: the tokens in our made-up answers say nothing about it, `unconfirmed`.

```text
HKDF-SHA256, salt "gravify together 1", secret = token
  "meeting"  -> Ed25519 seed: place and signature of the record
  "record"   -> ChaCha20-Poly1305 key that seals the record
  "channel"  -> psk of the handshake
```

The salt does not have the id of the session in it. The token already belongs to one session, and one more value that must be
the same on both sides would only be one more way not to meet.

**Record.** Version, name of the host's member, public key of the host, address. Filled up to 768 bytes, sealed with a random
nonce, 796 bytes in total. The DHT sees a random-looking text, a random-looking key and the IP address that asks. The size
is always the same, so somebody who knows gravify and runs nodes can guess what such a record is, and that the addresses that ask
for the same key belong together. Who they are and which Jam it is it does not say.

**Connection.** iroh encrypts with TLS 1.3 between keys that are new for each Jam. The first packet has the name of a protocol in
it that a relay and anybody on the line can read. Ours is `p2p` and not gravify. Inside it runs our own encryption, so that
each transport, also a relay of our own later, gets the same protection: the handshake `Noise_NNpsk0_25519_ChaChaPoly_SHA256`
with the key from the token. Both sides have to know the token, and each connection has new keys, so whoever gets the link
later cannot read what was recorded before. It is built on `ring`, which gravify has already, and is tested against the
package `snow`.

**Who is the host.** In the handshake the host names its member and signs the handshake with its own key, which is new for each
Jam. The guest checks two things: that it knows the token, and that the member it names is the owner that Spotify's session
names. Nothing more can be checked, and that is the limit of this design: **everybody in the Jam, and everybody with its link,
can pretend to be the host.** Three rules make that harder and none prevents it:

- The first key that was valid stays for this Jam. Another one counts only when the first has been gone for 60 seconds, as
  when the host goes on at another PC or starts gravify again.
- When another key answers and the first does too, **neither** is believed until the Jam ends or the user switches the channel off
  and on. The same happens at the third change of the key.
- Whatever a "host" says is treated as if an enemy had said it. What that means is in sections 7 and 9.

What an enemy can do with it: move key and tempo within the usual limits, move the guest inside the song that the Jam
plays, and make the guest hear a file. What not: reach a file, the settings, the library or another program of the guest.

An id of the device made from the key would let Spotify's session vouch for it. It is not done. The id belongs to the sign-in, a
new one could ask people to sign in again, and a rule that holds for new installations only would protect nobody who can
see the difference. (decision, 1 January 2027)

**Who is a guest** can not be proven at all, only that somebody knows the token. A guest names its member, and the host
accepts only members that Spotify lists, two connections for each. Somebody who was removed from the Jam still has the token and can
name another member. They could then see key, tempo and local files of the host until the Jam ends.

**Being kept apart** can not be prevented either. Who knows the token can take both places of another member, so that this one does not
get in. And they can write into the meeting place themselves, with the highest number that the DHT knows: then the host cannot
replace that record, and no guest that is not connected yet finds the host in this Jam. In both cases the Jam goes on as
without the channel.

## 4. What is on the wire

After the handshake: length in two bytes, then the sealed frame, at most 16 384 bytes of content. The first byte says what it
is.

| Kind | Content | Direction |
| --- | --- | --- |
| 1 ping | own clock in µs, 8 bytes | both |
| 2 pong | clock of the ping, own clock | both |
| 3 taken | bytes of pieces that were taken, 4 bytes, at least 32 KiB each time | both |
| 4 goodbye | nothing | both |
| 16 to 127 | a **state**: the newest replaces older ones that were not sent yet | host to guest |
| 128 to 191 | a **wish** | guest to host |
| 192 to 255 | a **piece** of something large | host to guest |
| all others | ignored | |

- **Version.** The first messages of both sides have a version, now 1. Another one ends the connection, and both sides work as
  without the channel. Inside a version new kinds may come: who does not know one ignores it. Content may get longer: who reads it ignores
  the rest.
- **Order.** Pings and states go before pieces. At most 128 KiB of pieces are under way, then the sender waits for "taken".
  So a change of the key never waits behind a file for longer than these take. Over the relay that is still almost 3
  seconds, so there a guest must not ask for more than 32 KiB at a time (section 9).
- A new guest gets all states at once.

**Limits against hostile input.** Frame 16 KiB. Handshake 10 s, at most 8 at once. 64 guests. 100 frames a second without
pieces, 400 at once. At most 64 wishes wait to be sent, the next one is refused to the program that asks. A kind in the wrong
direction ends it. What arrives is read only as fast as the program takes it. Before the handshake a stranger has one stream with
1 MiB at most, where iroh alone allows two hundred streams. A question to the meeting place ends after 30 seconds, and a guest
whose network changes all the time looks again after 5 seconds at the earliest. Nothing reserves memory by a length from the wire
before the bytes are there, except the 16 KiB of a frame. No path, no name of a file and no command exists in the
channel. What a state means is checked where it is used (sections 7 and 9).

## 5. The switch

One switch for host and guest alike, off at first: in the panel of the Jam, and in the settings under gravify. The panel asks once,
when a Jam is on in which everybody listens at home. An answer is remembered, also a no, and the switch stays in the panel.

> **Share key, tempo and local files in a Jam**
> Guests who use gravify hear the songs in the host's key and tempo, and the host's local files too. For this gravify connects them
> directly with the host. The host and these guests can see each other's IP address, and so can anybody who has the link of the Jam.
> Servers of the company n0 and computers in the BitTorrent network, which help to connect, see it too. What is sent is encrypted,
> also when it goes through n0. You can turn this off at any time.

Buttons "Turn on" and "Not now". Turned off, the channel ends at once, the guest's own key and tempo come back and the copies are
deleted. Without a Jam, without the yes, or in a Jam at one speaker, nothing exists: no socket, no thread, no question to the
meeting place.

The question is as small as it can be, so that in a window of 900 px the members stay in sight: the title, `TOGETHER_SHORT`,
which says that others can see the IP address, and the two buttons. Until the answer the host does not see the lines below
the QR code. "Show more" has the whole text, with who the others are, and stays after the answer. In the settings the whole
text stands at the switch.

Whether Windows asks with a window of its own if gravify may be reached from the network is `unconfirmed`. On the PC of the
measurements these questions are switched off.

Who sees what, in full:

| Who | Sees |
| --- | --- |
| Host | IP addresses of the guests who turned it on, the member they name, which local file they ask for |
| Guest, or anybody with the link and a program that speaks this | IP addresses of the host, also local ones. Key, tempo and place of its songs. The local file that plays and the one that is next, with the names in their addresses |
| Relays of n0 | IP addresses of both, also when the two are connected directly: iroh speaks to a relay from the start, to find the direct way. When and how much goes through it, not what |
| Nodes of the DHT | IP address of who asks, a text they cannot read, and which addresses ask for the same one |
| Spotify | Nothing of it |

## 6. What it costs

Measured on 1 January 2027 on Windows 11 with the release profile: the example `two` as two processes on one PC that meet over
the public DHT with a random token, and the whole program with the channel linked in for this purpose only.

| | Without | With |
| --- | --- | --- |
| `gravify.exe` | 59.0 MB | 70.1 MB, +11.1 MB |
| The same without its table of symbols | 52.5 MB | 61.3 MB, +8.8 MB |
| The same packed as zip | 31.5 MB | 35.8 MB, +4.3 MB |
| Packages | | 144 more over all systems |

Of the 8.8 MB, about 0.7 MB are the DHT and the rest iroh with its TLS and HTTP. Built for size instead of speed, 2 MB
less. Releases carry their symbols today. Leaving those out would save more than half of what the channel adds.

| Measured | Result |
| --- | --- |
| From opening the channel to a host that is believed, over DHT and direct | 2.8 s, in 4 of 4 tries |
| The same over the relay only | 3.3 to 3.7 s, in 3 of 3 tries |
| Idle, connected, one guest | 47 ms of processor time in 50 s on each side, 0.1 % of one core |
| Memory of the whole small process, idle | 5 MB private, 23 MB working set |
| Speed of pieces, direct, inside one PC | 200 MB with 1.2 Gbit/s |
| Speed of pieces over the relay | 1 and 2 MB with about 47 KB/s |
| Error of the clock, direct and over the relay | below 0.1 ms, below 46 ms |

How far these numbers carry: the host had written its record before the guest looked. The processor time is three ticks of the clock of
Windows, so it says "almost nothing" and no more. Each time over the relay a second pair was running on the same line, so the
47 KB/s are a first hint.

**Not measured:** a host that waits alone, a guest that finds nobody and asks every 5 minutes, two PCs in two homes, a router that
is really in the way, sleep, a change of the real network, Linux and macOS.
Both processes were in one PC, so the direct way never left it. Whether the relay or something else sets
the 47 KB/s is not known: n0 does not publish its limit.

## 7. Key, tempo and the place in the song

**Never volume, mute or normalisation.** In a Jam everybody listens at their own volume (the owner, 1 January 2027). gravify
neither sends these nor takes them from others, here or through Spotify's session. The guest's gravify measures a file of the
host as it does with its own, and only if normalisation is on there.

**State 16, what the host plays.** Numbers are big-endian, a text is its length in two bytes and then UTF-8.

| Field | Bytes | |
| --- | --- | --- |
| start | 4 | Counts the songs that the host's player began. The same song twice in a row differs in this |
| flags | 1 | 1: it can be heard now. 2: the key and tempo below count |
| crossfade | 2 | ms, as the host has it in the settings |
| place | 4 | ms in the song, not in time that passed |
| clock | 8 | The clock of the channel at that place, µs |
| for all other songs | 5 | A setting: semitones and cents as signed bytes, tempo in thousandths in two bytes, 1 for vinyl |
| songs | 1 | How many follow, at most 9. The first one plays, the others come next. None: the host plays nothing here |
| each song | | Its address as a text of at most 1500 bytes, and its setting |

It is sent when something in it changes, when the place is 30 ms or more off from what the last one says, and every 10 seconds. It
is not sent for a song on another device of the host: then there are no songs in it.

**Taking it.** A message that does not fit this table is ignored as a whole. Settings are clamped with
`KeyTempoSetting::clamped`, so 50 to 200 %, 12 semitones and 50 cents. What the host says is a layer of its own in front of the guest's
settings (`Core::foreign`): the guest's file `key-tempo.json` and what it keeps in memory never see it.

- With flag 2 the host's values count for every song while the guest is in the Jam, also when they say "as it is", and whether
  or not the guest has turned on the extension. The next songs have theirs before they begin, so that a crossfade has both.
- Without flag 2 (the host has turned the extension off), without the channel for 10 seconds, after the Jam or with the switch off, the
  guest's own settings come back. The song goes on.
- The guest's window "Key & tempo" shows the host's values and who set them, and cannot change them meanwhile.
- The guest's crossfade has the length of the host's for as long, so that both go over at the same place. Also not saved.

**Who decides the place.** Spotify decides which song, whether it plays, and where somebody jumped. The channel decides the exact
place, as long as it tells of the song that the guest plays, at most 30 seconds ago. Spotify's own messages would do harm here: a
place from them may have been counted at normal speed. Without the channel it is as before (devices.md §9.4).

`place now = place + (host's clock now − clock) × tempo`. The host's clock comes from the answer to a ping that was the shortest
on its way. Its error is at most half of that way.

Twice a second the guest compares the place of its player with this, and takes the middle one of three differences:

| Difference | What happens |
| --- | --- |
| Below 45 ms plus the error of the clock | Nothing. Less than 45 ms is no echo for the ear (ours) |
| Up to 500 ms | The song runs faster or slower until the difference is below 15 ms. By 1 % when its tempo is changed anyway, which leaves the key alone. Otherwise by 0.3 %, by turning the record faster, which is a twentieth of a semitone and costs no quality |
| More, or more than 90 ms in the first 8 seconds of a song or after somebody moved it | One jump, a little ahead by what the last jump came late |

After a jump, and after anything that came from Spotify or the user, nothing is done for 1.5 seconds. In the last 15 seconds
of a song no other speed begins. When the host itself jumps by more than half a second the guest follows at once and waits for no
middle of three, but at most once a second. After three jumps that did
not help in 30 seconds it is left alone for 30 seconds. All numbers are ours. Whether the 0.3 % are heard is `unconfirmed`.

- **Pause.** A pause comes from Spotify. While either side pauses, nothing is moved. When both play again, the table above counts.
- **The next song.** Each player goes on by itself. When the host has been in the song that is the guest's next one for 1.5 seconds
  and the guest is still in the one before, the guest goes on too, unless its song ends within those 1.5 seconds anyway. So no
  difference lasts longer than a song, also when a mixed playlist goes over at a place that the guest does not know.
- **The same song again.** When it stands in the queue twice, the end of the one and the start of the other are not compared.
- **A change in the middle of a song** never loads it again. The player makes the sound anew from 60 ms ahead (key-and-tempo.md).

**What others see of another tempo.**

- gravify publishes `playback_speed` with the place to Spotify Connect, as before. A nudge of 0.3 or 1 % is not published.
- The desktop client counts the shown place as place + time × speed for everything it plays, without asking for the kind (the
  function that the progress bars of its windows use, module 7642 of `pip-mini-player-snapshot.js`, read there, not seen running). So the
  bar of an official desktop client of the host should be right.
- The phone of the host is another program: `unconfirmed`. If it ignores the speed, its bar drifts between two messages and is right
  after each of them.
- A guest with the official client plays at normal speed: there is no way to tell it another one. It is told places by the
  service. If the service passes
  on the host's place, it falls behind or runs ahead and is moved again and again, or stays where it is. Which of these is
  `unconfirmed`, and the same in both cases as for everybody until now.

**Measured** on 1 January 2027, two engines in one process over the memory transport, without sound, with both players and mixed. The
guest's place minus the host's, as the two players tell it. What the two sound cards add is not in it.

| | Guest behind (−) or ahead |
| --- | --- |
| After the host jumps | −24 to −54 ms, once −117 ms on a PC that was busy building |
| After another tempo in the middle of a song, which is there 10 to 12 ms later | −13 to −40 ms |
| In the next song | −8 to 30 ms |
| After a pause | −5 to −30 ms |
| 55 to 85 ms apart at first, after the slow correction | −3 to 35 ms |

A normal Jam, without another key or tempo, gains by it too, and so the clock stays on there: with Spotify's messages alone everything
below 3 seconds (`NEAR_MS`) is left as it is, with the channel both are below about 50 ms.

Two limits were set while the PC was busy with other builds, and are on the careful side for it: the 90 ms of the
table above, and the time that the tests wait.

## 8. What Spotify makes of a local file

Read in `Spotify.dll` 1.3.14.3042 and the interface, static only:

- Nothing near the Jam names local files, neither in the interface nor among the texts of the native part. A queue takes them as it
  takes songs (queue.md).
- There is a reason to leave a Jam called `YOU_WERE_REMOVED_UNSUPPORTED_CONTENT`. What content is meant is `unconfirmed`. It may
  be that a guest is sent away
  because of a local file, and then nothing of this can help.

So it is `unconfirmed` whether guests are told of the song at all. gravify is ready for both, tested with made-up messages:

1. The service passes the address `spotify:local:…` on. The guest plays the copy as it would play its own file.
2. It does not. Then the guest hears of it only through the channel. When the host has played the file for 3 seconds, the guest plays
   another song and the copy can begin at once, it comes in between like a song from the queue. After it the guest goes on with
   the Jam's next song, also when that is the one it had just begun. It happens once for each start of the song at the host, and
  not for one that the guest was part of: whoever is at the end a little sooner must not go back. So
   Spotify and the channel cannot pull the guest to and fro. A guest whose player rests stays silent: whether Spotify paused it or
   somebody else did cannot be told apart, and sound that nobody asked for would be worse.

## 9. Local files

**State 17, what the host has.** The song that plays and the next one, if they are local files. At most 3 fit in: how many (1 byte),
and for each
a number that is never used again (4), the size (8), the SHA-256 of the file (32) and the address as a text. Files above 512 MiB and
files that gravify cannot play are left out. The host reads them on a thread of their own.

**Wish 128, a part of it.** Number (4), first piece (4), how many pieces (2). Only what plays or is next is given, and the song
before for 15 seconds more, as its end can be heard a little longer by a guest. That is asked again every 16 pieces. The
numbers begin anew with each channel, and without a guest nothing is offered. No name and no path comes from a guest. Each guest has 4 such wishes waiting at most, more are dropped.

**Piece 192.** Number (4), number of the piece (4), up to 16 000 bytes. **Piece 193:** number (4), this file is not given any
more. A later offer may have it again.

SHA-256 of each piece, as planned first, would be 100 KB for a large file and proves nothing more: only the host can send pieces,
and the one over the whole file
shows that they belong together.

**Getting it.** The guest asks for every file that is offered, also when its own PC has the song, and plays its own then. A guest that
asked for the missing ones only would tell the host which songs it has: the host could offer any address and see what happens.
The search for the own song goes on beside it, so the time of a wish says nothing either. The price is a file that nobody needed, and
that the exact place comes a little later when it is on its way in the same moment. The song that plays goes first. One
wish is under way
at a time. It asks for 2 pieces at first, for twice as many when they came within a quarter of a second, up to 256, and for half when they
took longer than a second. So another file, or the key, never waits long behind it. When nothing comes for 10 seconds it asks
again from where it is, and after the third time the file is given up, also when it plays: a host that is there and silent
must not hold the player. While the Jam is heard on another device of the guest it asks for nothing.

- **Starting early.** MP3, FLAC and WAV begin when 256 KiB and 128 KiB behind the place of the host are there, and what is
  missing will at this speed, with a fifth to spare, be there before it is needed. M4A may have its index at the end, and an Ogg
  file can only be looked through as a whole (below), so these two begin when they are complete.
- **A slow line.** There is no encoder in gravify, and one only for this would be another large part. So it starts later, at the place
  where the host is then. The panel says "Waiting for the host's file: 40%". When the rest would not be there before the host
  is at the end, the panel says that the connection is too slow for this song, and the guest goes on with the next one.
- **Nothing comes.** A song that the host does not offer within 10 seconds, or that turned out to be useless, is passed over like
  any local file that is not there, and the panel says so. When the host is gone for 20 seconds, what is half there is given up.

**The copy.**

- In the folder `jam` inside gravify's own cache, as `1.copy`, `2.copy` …: a number of ours. No part of a name comes from the host.
- At most 1 GiB together and 512 MiB for one, counted by the size that was offered, before the first byte comes. At most 32 of
  them. This is on top of the limit for the cache in the settings, which does not count them. The oldest that is
  in neither of the last two lists goes first. Without room a file is not asked for.
- Deleted when the Jam, the channel or the program ends. One that another program holds is tried again
  after 1, 10, 60 and 600 seconds. At every start the folder is emptied, for after a crash, of files with
  such a name and no others. A copy that the player still has open loses its name at once and its bytes when it is closed: the
  song of that moment may
  play to its end.
- Not in the library, not in "Local Files", not in Liked Songs, not in search. No menu shows its place or keeps it. Its tempo and
  key are not listened for, so nothing of it stays in `heard`.

**As if an enemy had sent it.**

- Only the first bytes decide what it is, not the host's word or the ending: MP3, FLAC, Ogg, M4A, WAV, or nothing.
- **`vet.rs` looks through it before any decoder does.** Symphonia reserves memory by numbers in the file before it reads on, and a
  program that gets no memory ends at once. A song of 200 bytes could end gravify that way. So every such length has to fit
  into its file: names and pictures of ID3 and FLAC, lists of WAV, tables and descriptions of M4A, tables of Vorbis. And a file has to
  be the same for all three readers: no other format in front of the sound, an Ogg file with one stream and no gaps. Sound in an
  M4A other than AAC, and M4A in parts, is refused.
- It is opened by our own decoders and by nothing else, never by Windows or another program. A panic in a decoder ends the song,
  not gravify, in both players. Rates outside of 2 to 768 kHz and more than 32 channels are refused. An address that
  claims more than 24 hours is no address.
- When it is complete, its SHA-256, and that its first sound can be decoded. Otherwise it is thrown away, also while it plays, and
  not asked for again under any name. What plays before it is complete has not been compared with the SHA-256. The same host sent
  both, so this
  protects from a file that changed, not from a host that lies.
- Its length is not compared with the address, as was planned: an MP3 with a changing rate and no header is measured wrongly by
  many seconds, and a good
  song would be thrown away.
- Title, artist and album come from its tags once it is complete, and from the address until then or where the tags are silent.
  Control characters,
  invisible ones and those that turn the direction of the text go, and 200 characters are the limit. The cover has to be JPEG, PNG
  or WebP of at
  most 4 MiB by its first bytes, and is made small by the same code as every other picture, with its limits for size and memory.
- More bytes than offered, pieces nobody asked for or in another order, and numbers nobody knows are dropped.

**Measured** in the same way, only the host has the file, both players and mixed:

| | |
| --- | --- |
| The guest begins to fetch it | 20 to 40 ms after the offer |
| Apart while it plays | −0 to −46 ms |
| Spotify does not tell of it: comes in between | 3.0 to 3.6 s after the host began, then −16 to −41 ms apart, then the Jam's next song |
| A slow line | Begins about 0.5 s before all is there, −22 to −42 ms apart |
| A line that is too slow (4 KB each 60 ms, one way only) | The panel says so, and the next song comes. In that one the guest can be 85 to 115 ms behind, because the clock cannot be read better over such a line |
| A host that stops sending in the middle | The song ends after the third silence, the next one 0.2 s later |
| 220 made-up and damaged files | No crash and no endless work in either player |
| 23 400 songs with a few wrong bytes, 15 of them made to ask for gigabytes | 8 936 were let in by `vet.rs`, and no reader wanted more than 2 MiB at once. Without it 12 of the 15 end the program |

**What is not solved.** Somebody who pretends to be the host (section 3) can make a guest hear their file. It is the price of
trusting a link, and the reason why the switch is off at first.
