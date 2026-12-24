# Navette threat model

Status: **draft**, written before the code (roadmap step 2). It is updated with every feature. The exact messages are
in [protocol.md](protocol.md).

## What Navette protects

1. **What you copy and the files you send**: passwords, codes, messages, documents. This is the first priority.
2. **The information around it**, as far as possible: which devices you have, when you copy, how much.

## Who might attack, and what Navette guarantees

| Attacker | What they can do | What Navette guarantees |
|---|---|---|
| **The relay** (your Cloudflare Worker), if it is hacked or modified | See packets pass, delay, drop, replay or forge them, show different things to different devices | It **cannot read anything, change anything unnoticed, add a device, or make a device sign anything**. If it shows different versions of the device book, devices notice through the book fingerprint carried everywhere. It can prevent delivery (acknowledgements make it visible) and sees metadata (below). |
| **Cloudflare**, or someone who takes over your Cloudflare account | The same as the relay | The same |
| **Someone on your Wi-Fi** | See local traffic, connect to your devices | Nothing readable. Device names on the network change every hour, and the connection needs a secret of your network before a device reveals its key, so you cannot be followed from day to day. For 60 days, a device that you **removed** can still recognise yours on the same Wi-Fi. During the first 7 days it can also connect to say what it knows of the device book: it reads nothing new, but it can contest its removal, as a thief can (next lines), and make the devices involved pause |
| **A thief of your phone or computer** | Use the device, even change the device book | You **remove** it from any other device: whatever it did in parallel is cancelled, including devices it added. If the thief removes your devices at the same moment, the conflict is left undecided and the devices involved are **paused** (they receive nothing) until a third device of yours, or the **recovery key** (held by no device), settles it. With two devices only, the recovery key is needed in that case, or a new network in local-only mode. It is also needed if the thief contests **every** device at once. A device that the thief added before you noticed stays until you remove it: check the list of devices after a theft. A thief can also pretend that it acted long ago, and so make other devices lose their place if they were added after it; the app shows them and you can add them again. After a theft, restart the network with the recovery key: it forgets the past. What is already stored on the stolen device stays exposed if it is unlocked. |
| **One of your devices, compromised** | Read what it receives | It **cannot change** what the others receive: the content is signed, and every recipient checks the same key commitment. |
| **Someone who photographs your pairing QR code, or finds the short code** | Try to pair their device in place of yours | The four check icons differ: one chance in 16 million, and each code allows one attempt only |
| **An app or a page that opens a pairing link on your phone** | Make your phone join the network of someone else | The phone waits for you, then shows icons that no device of yours shows |
| **Malware on your device** | Read the screen and the clipboard | **Out of scope**: no app can protect itself from a device that is already compromised |
| **An attacker who records everything today** and waits for a quantum computer | Decrypt later | **Not covered yet.** A hybrid post-quantum suite is planned as soon as HPKE-PQ is published; the suite is signed and a minimum suite is enforced, so nobody can force a downgrade. |

## What the relay sees

| It sees | How it is reduced |
|---|---|
| Device identifiers, who sends to whom, how many recipients | Unavoidable to route packets |
| Small header fields: when an item was created, the book fingerprint, which day's key was used | Needed by recipients before decryption; the kind of item (text, image, file), whether it is sensitive or one-time, its name and type are encrypted |
| When you copy | Unavoidable |
| The size of packets | Sizes are **padded**: to a power of two up to 64 KiB (at least 256 bytes), then with Padmé (at most about 12 % overhead), so a short password cannot be told from another short text |
| IP addresses | Visible to Cloudflare, as for any website |

The relay stores the packets that are not delivered yet (24 hours by default, up to 7 days), the encrypted device book, and
what it needs to work: the identifier of your network, the public keys of your devices and of the recovery key, the
announcements of receive keys, and a hash of the setup code. It logs nothing. Cloudflare can restore the database for
30 days: whoever controls your account could get deleted packets back, still encrypted.

## Keys after a theft

- **Receive keys change every day** and are destroyed after their expiry: what was encrypted with a destroyed key can
  no longer be read by anyone, even with everything recorded.
- Limits: a key lives for its day plus the relay retention plus one day, so this protects what is older than about
  two days with the default 24-hour retention, and up to nine days with the maximum one; not the last hours; the **local history** stays readable on
  a stolen, unlocked device (it is encrypted, short by default, and can require a fingerprint); a device whose keys were
  stolen keeps receiving **until you remove it**.

## The recovery key

The recovery key exists for networks with a relay. It is 12 words that you save with the address of your relay, in a
password manager or on paper. It lets you take back control after a theft, and find your network again after losing
every device. It opens the list of your devices, never what you copied. It can do anything in your network: that is its
purpose. Once you have saved the words, no device keeps them.

A local-only network has no recovery key: its device list exists only on its devices, so there would be nothing to
recover. If a thief takes control of it, you start a new network. Adding a relay later moves your devices to a new
network that has a key, without pairing them again; each device asks you first, so a thief cannot move them.

If the words leak, replace them at once from any device: once the replacement is known, the old key can no longer act.
If an attacker uses the leaked key too, the two uses conflict: the network detects it and freezes rather than letting either
side win, the apps explain what happened, and you start over with a new network.

## Calls, notifications and ringing

These functions are off until you turn them on, on the phone. The messages are encrypted like copies, expire after a
minute and are not kept in the history. Once they are on:

- The notifications of the apps you chose appear on **all** your connected computers, codes received by text message
  included. Anyone who sees the screen of the computer sees them, and Windows keeps them in its notification center.
  Notifications of a work profile, and those that their app marks as secret, are never sent.
- A stolen and unlocked computer can read these notifications, answer them and make the phone ring until you remove it.
- Computers learn that a call takes place, never who calls.

## Updates and the relay that the app installs

- **The apps ask GitHub whether there is a new version.** GitHub learns the address of the device and when it asks,
  nothing else. The file is only used if it is the one that was published (length and SHA-256), and never installed
  without the person. Whoever controls the project on GitHub controls the updates: Android also checks that the app still
  has the same signature, Windows has nothing of the kind yet.
- **To install or update the relay, the app can use a key of Cloudflare** that the person creates. This key can change
  every Worker of the account. Navette only uses it for a relay, never stores it, and reminds the person to delete it.
  The app sends the relay that it contains, built from the public sources and checked against them.
- **A link that the person shares with a device opens there by itself.** Only `http` and `https` addresses, only from a
  device of the network, and only at once. A stolen device can thus open a page on the others until it is removed.

## What Navette does not promise

- To protect a device that is already infected.
- To hide **that** you use Navette, **when** you copy, or **how many** devices receive an item.
- To protect what is already on a stolen **and unlocked** device.
- To be flawless: **Navette has not been audited**. An external audit is planned once the protocol and the core are
  stable.

## How this is checked

- Official test vectors (RFC 9180, RFC 8032, RFC 7748, XChaCha20-Poly1305).
- Property tests: every round trip returns the original; every modified byte is rejected; every replay is rejected; a
  removed device reads nothing new; two device books changed offline end up identical; no signature of one context is
  accepted in another.
- Fuzzing of everything that reads packets, book entries and QR codes.
- A **blind relay test**: everything the relay stores is inspected, and no content or name may appear in it.
- End-to-end attack scenarios: a relay that shows two device books, a stolen device that removes the others, a
  photographed QR code, a relay that drops packets.
