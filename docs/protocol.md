# Navette protocol, version 1

Status: **draft**. The cryptography (§1 to §3), the items (§5 to §7), the device book (§4) and the recovery words
(§12.1) are implemented in [`core/`](../core/), the relay (§8, §12.3) in [`server/`](../server/); the rest is not yet. Every implementation (core, relay) follows this
document; when they disagree, this document wins until it is corrected.

The goals and the attackers are described in [threat-model.md](threat-model.md). The reasons behind the main choices
are in [adr/](adr/).

The key words MUST, MUST NOT, SHOULD and MAY are used as in [RFC 2119](https://www.rfc-editor.org/rfc/rfc2119).

## Contents

1. [Conventions](#1-conventions)
2. [Cipher suites](#2-cipher-suites)
3. [Keys and identifiers](#3-keys-and-identifiers)
4. [The device book](#4-the-device-book)
5. [Items: clipboard and files](#5-items-clipboard-and-files)
6. [Acknowledgements](#6-acknowledgements)
7. [Replay and time](#7-replay-and-time)
8. [The relay](#8-the-relay)
9. [Pairing a new device](#9-pairing-a-new-device)
10. [Local network](#10-local-network)
11. [Modes and relay changes](#11-modes-and-relay-changes)
12. [Recovery](#12-recovery)
13. [Versions and compatibility](#13-versions-and-compatibility)
14. [Limits](#14-limits)
15. [Open points](#15-open-points)

## 1. Conventions

### 1.1 Encoding

Every structure is encoded in **CBOR** ([RFC 8949](https://www.rfc-editor.org/rfc/rfc8949)) with the **core
deterministic encoding** of its §4.2.1: shortest-form integers and lengths, definite lengths only, map keys sorted by
the bytewise order of their encoding. Structures are described in **CDDL** ([RFC 8610](https://www.rfc-editor.org/rfc/rfc8610)).
Maps use small integer keys; `?` marks an optional key.

A decoder MUST reject:

- any input that is not in core deterministic encoding (the simplest check: re-encode the decoded value and compare
  the bytes);
- floating-point numbers, tags, indefinite lengths, duplicate map keys, `undefined` and trailing bytes;
- unknown map keys and unknown enumeration values, **except** where this document says a value is kept opaque
  (book operations, §4.1).

### 1.2 Notation

| Notation | Meaning |
|---|---|
| `H(x)` | SHA-256 of `x`, 32 bytes |
| `H16(x)` | the first 16 bytes of `H(x)` |
| `x ‖ y` | concatenation of byte strings |
| `enc(v)` | the deterministic CBOR encoding of `v` |
| `L(x)` | the **label** `"navette/v1/" ‖ x ‖ 0x00`, where `x` is ASCII without `0x00` |
| `HKDF(ikm, salt, info, n)` | HKDF-SHA256 ([RFC 5869](https://www.rfc-editor.org/rfc/rfc5869)), `n` bytes of output |
| `uintN_be(x)` | `x` as an unsigned big-endian integer of `N` bits |
| `now` | Unix time in **milliseconds**, UTC |
| `random(n)` | `n` bytes from the operating system's secure random generator |

Every hash, every HKDF `info` and every signature in this document starts with a label. Because labels end with
`0x00`, which no label contains, no input of one label can be read as the input of another.

**Text encodings.** Identifiers and codes shown to people use **base32** with the alphabet of
[RFC 4648 section 6](https://www.rfc-editor.org/rfc/rfc4648#section-6), lowercase, without padding; decoders accept
both cases and ignore `-`. URLs and QR codes use **base64url** ([RFC 4648 section 5](https://www.rfc-editor.org/rfc/rfc4648#section-5))
without padding.

### 1.3 Signatures

A signature is never made over raw data. For a **context** `ctx` taken from the table below:

```text
Sign(sk, ctx, data)   = Ed25519.Sign(sk, L(ctx) ‖ data)
Verify(pk, ctx, data) = Ed25519 strict verification of L(ctx) ‖ data
```

**Strict verification** ([RFC 8032](https://www.rfc-editor.org/rfc/rfc8032) §5.1.7, with these additional rules) rejects
the signature if:

- `S ≥ L`, where `L` is the order of the prime-order subgroup;
- the encoding of the public key `A` or of `R` is not canonical: a y-coordinate ≥ p, or x = 0 with the sign bit set;
- `A` or `R` is of small order (one of the 8 points of order dividing 8);

and otherwise checks the cofactorless equation `[S]B = R + [k]A`. Implementations MUST pass the edge-case vectors of
[Chalkias et al., "Taming the many EdDSAs"](https://eprint.iacr.org/2020/1244). A public key is also checked against
these rules when it is first accepted (§4.3, §9.3), so that no key is accepted that could later fail.

| Context | Signed data | Section |
|---|---|---|
| `device` | the keys of a device, by itself | §4.2 |
| `book-entry` | an entry of the device book | §4.1 |
| `receive-key` | a receive key announcement | §3.2 |
| `item` | an item header and its envelopes | §5.4 |
| `ack` | an acknowledgement | §6 |
| `relay-auth` | the answer to the relay's challenge | §8.3 |
| `relay-order` | an order changing the relay's allow list | §8.4 |
| `relay-setup` | the claim of a new relay | §8.2 |
| `relay-recover-read` | a request to read the stored book with the recovery key | §12.3 |
| `relay-recover` | a recovery reset of the relay | §12.3 |
| `pairing-joiner` | the new device's data during pairing | §9.3 |
| `pairing-inviter` | the inviter's confirmation during pairing | §9.3 |
| `lan-hello` | the first message of a local connection | §10.3 |

A context MUST NOT be reused for anything else, and a new kind of signed data gets a new context.

## 2. Cipher suites

A **suite** names every algorithm used for one item or one receive key. Version 1 defines one suite and reserves one:

| Suite | Signature | HPKE KEM | HPKE KDF | HPKE AEAD | Content AEAD | Hash |
|---|---|---|---|---|---|---|
| `1` | Ed25519 | DHKEM(X25519, HKDF-SHA256), `0x0020` | HKDF-SHA256, `0x0001` | ChaCha20-Poly1305, `0x0003` | XChaCha20-Poly1305 | SHA-256 |
| `2` | *reserved* for a post-quantum hybrid (X25519 + ML-KEM), once HPKE-PQ is published | | | | | |

HPKE is used in **base mode** ([RFC 9180](https://www.rfc-editor.org/rfc/rfc9180) §5.1.1), single-shot.

The suite is carried, **signed**, in every item header and every receive key announcement. The device book holds a
**minimum suite** (§4.2): a device MUST refuse an item or a receive key whose suite is below it, so nobody can force a
return to a weaker suite. Only **defined** suites are valid anywhere.

## 3. Keys and identifiers

### 3.1 Per device

| Key | Type | Use | Lifetime |
|---|---|---|---|
| Identity key `IK` | Ed25519 | signs everything the device does | the device's life in the network |
| Local key `LK` | X25519 | static key of Noise, for pairing (§9) and local connections (§10) only | the device's life in the network |
| Wrap key `WK` | X25519 | receives the group secret (§4.6) only | the device's life in the network |
| Receive keys `RK[e]` | X25519 (suite 1) | others encrypt items to this device | one per **epoch** `e` |

No key is used for two purposes.

```text
device_id = H16(L("device-id") ‖ IK_pub)
```

### 3.2 Receive keys and epochs

`e = floor(now / 86 400 000)`: one epoch per UTC day. Each day, a device creates `RK[e+1]` and announces it before the
epoch starts:

```cddl
receive_key = {
  1: bstr .size 16,          ; network_id
  2: bstr .size 16,          ; device_id
  3: uint,                   ; suite
  4: uint,                   ; epoch
  5: bstr,                   ; public key (32 bytes for suite 1)
  6: uint,                   ; not_after, ms
}
signed_receive_key = [receive_key, bstr .size 64]   ; Sign(IK, "receive-key", enc(receive_key))
```

`not_after` is the end of the epoch plus the retention (§4.2) plus one day. A device accepts an
announcement if: the signature verifies with the `IK` of an **active** device of its book whose `device_id` matches;
the suite is defined and at least the minimum suite; the public key is not one of small order (it would block every
item that includes this device); and `not_after` is at most **8 days** after the end of the epoch.
It keeps, per device, the announcements of the last 9 epochs. An announcement from a device it does not know yet is
kept aside and checked again after each book synchronisation.

Announcements are **not** book entries: they are stored by the relay (§8.5) and exchanged on local connections
(§10.4).

A sender MUST use the recipient's key for the current epoch, or, if there is none, its **most recent unexpired** key. An
item MUST NOT be kept (§8.5) longer than the `not_after` of the keys it is sealed for: nobody could open it. A
receiver destroys `RK[e]` after `not_after`, and MUST store receive keys so that destroying them really erases them
(hardware key store on Android, a per-epoch wrapping key on Windows).

### 3.3 Per network

| Value | Definition |
|---|---|
| Recovery key `RCK` | Only in networks that use a relay (§11). Ed25519, with a **generation** number starting at 0, derived from the recovery words (§12.1). The words are kept offline by the person, never by a device once they have been saved. |
| Recovery wrap key `RWK` | Exists together with `RCK`. X25519, derived from the same words; receives the group secret (§4.6), so that the words can open the book stored by the relay |
| `network_id` | `H16(L("network-id") ‖ genesis_entry_id)` (§4.1) |
| Group secret `GS` | 32 random bytes, replaced after every removal (§4.6) |
| Book key | `HKDF(GS, network_id ‖ gs_entry_id, L("book-key"), 32)` |
| Discovery key | `HKDF(GS, network_id ‖ gs_entry_id, L("discovery-key"), 32)` |

`gs_entry_id` is the id of the book entry that introduced the current group secret (the genesis entry for the first
one). Deriving from it means two different secrets can never share derived keys.

## 4. The device book

The device book says which devices belong to the network, with their public keys, names, rules and settings. It is an
**append-only log of signed entries** that form a directed acyclic graph: each entry names the entries it follows.
Every device computes the same **state** from the same graph (§4.5).

### 4.1 Entry

```cddl
entry = {
  ? 1: bstr .size 16,        ; network_id (absent from the genesis entry only)
  2: [* bstr .size 32],      ; parents: entry ids, sorted, no duplicates; empty for the genesis entry only
  3: author,
  4: uint,                   ; lamport: 1 + the highest lamport of the parents (0 for the genesis entry)
  5: uint,                   ; created_at, ms (shown to people, never used to decide)
  6: uint,                   ; operation code
  7: bstr,                   ; operation body: enc(the body of §4.2)
}
author = bstr .size 16 / "recovery"     ; a device_id, or the recovery key
signed_entry = [entry, bstr .size 64]   ; Sign(author key, "book-entry", enc(entry))
entry_id = H(L("entry") ‖ enc(signed_entry))
```

This envelope **never changes**. New features are new operation codes; the operation body is a separate byte string so
that an entry with an unknown operation can still be checked and kept (§4.4).

### 4.2 Operations

| Code | Operation | Body | Allowed authors (§4.5) |
|---|---|---|---|
| 0 | genesis | `genesis` | the device it adds |
| 1 | add a device | `device` | an active device, or the recovery key |
| 2 | remove a device | `bstr .size 16` (device_id) | an active device, or the recovery key |
| 3 | rename a device | `[bstr .size 16, tstr]` (1 to 64 Unicode scalar values) | an active device, or the recovery key |
| 4 | set the clipboard rules | `rules` | an active device, or the recovery key |
| 5 | set or remove the relay | `relay / null` | an active device, or the recovery key; a relay can only be set in a network that has a recovery key |
| 6 | set the minimum suite | `uint` | an active device (only upwards), or the recovery key (either way) |
| 7 | new group secret | `group_secret` | an active device, or the recovery key |
| 8 | recovery reset | `reset` | the recovery key only (§12) |
| 9 | move to a new network | `move` | an active device, only in a network without a recovery key (§11.1) |
| 10 | merge | `null` | anyone: it changes nothing (§4.3) |

```cddl
genesis = {
  ? 1: bstr .size 32,        ; RCK public key, recovery generation 0; absent in a local-only network
  2: uint,                   ; minimum suite
  3: device,                 ; the first device, which also signs the genesis entry
  ? 4: bstr .size 32,        ; RWK public key, recovery generation 0; present exactly when field 1 is
}

device = {
  1: bstr .size 16,          ; device_id
  2: bstr .size 32,          ; IK public key
  3: bstr .size 32,          ; LK public key
  4: bstr .size 32,          ; WK public key
  5: uint,                   ; kind: 0 phone, 1 tablet, 2 laptop, 3 desktop, 4 other
  6: bstr .size 64,          ; Sign(IK, "device", enc({fields 1 to 5}))
  ? 7: tstr,                 ; name (absent in resets, §12.2)
}

rules = [* [bstr .size 16, bstr .size 16]]   ; (from, to) pairs whose automatic clipboard is off, sorted

relay = {
  1: tstr,                   ; https URL of the relay, normalised (§8.2)
  2: uint,                   ; retention in hours: 1 to 168
}

group_secret = {
  1: [+ wrapped_secret],     ; one per active device after the entry, sorted by device_id, at most 512
  ? 2: wrapped_secret,       ; for the recovery wrap key, required if the network has one; a reset uses its own field 8
}
wrapped_secret = {
  1: author,                 ; a device_id, or "recovery" in field 2 of group_secret
  2: bstr .size 32,          ; HPKE encapsulated key
  3: bstr,                   ; HPKE ciphertext of the 32-byte secret
}
```

A wrapped secret is sealed with HPKE (suite 1) to the device's `WK`, or to `RWK` for `"recovery"`, with
`info = L("group-secret") ‖ enc([network_id, recipient, author, lamport])` (the recipient is field 1 of
`wrapped_secret`; the author and lamport are those of the entry that carries it) and an empty `aad`. Because `WK` lives as long as the device, a device that was offline for a long time can
still open it.

```cddl
move = {
  1: [+ signed_entry],       ; the first entries of the new book (§11.1), at most 36, none of them a move
}
```

The **retention** is the relay's (field 2 of `relay`), or 24 hours in local-only mode.

**Minimum suite.** An active device SHOULD raise it only to a suite for which every active device has announced a
receive key; receivers apply the entry without checking this, since announcements are not part of the graph. The
recovery key can lower it again, so the network cannot be bricked. An entry that asks for a suite the device does not
know is kept without effect, like an unknown operation (§4.4): dropping it would make the books of old and new
versions differ for ever.

### 4.3 Entries that are kept

A device keeps an entry in its graph if all of these hold, and otherwise drops it. These checks depend **only on the
entry and its ancestors**, never on what else has arrived:

1. the encoding is valid (§1.1), the signed entry is at most 64 KiB, and the `network_id` is its own; an entry without `network_id` is accepted only if it
   is the genesis entry from which the device's `network_id` is derived;
2. every `device` record it contains is signed by the device itself (field 6), so that nobody can give it other keys, has `device_id = H16(L("device-id") ‖ IK_pub)` and an `IK` that passes the checks
   of §1.3; X25519 keys (`LK`, `WK`) are 32 bytes and are not one of the small-order points listed in
   [RFC 7748](https://www.rfc-editor.org/rfc/rfc7748) §6.1 (HPKE and Noise also refuse an all-zero shared secret);
3. all parents are known (an entry with unknown parents waits until they arrive; its signature cannot be checked yet, so
   a device keeps a limited number of them and drops the oldest ones);
4. `lamport` is exactly one more than the highest lamport of the parents;
5. the signature verifies with the author's key, looked up among the entry's ancestors: for `"recovery"` (never valid in
   a network without a recovery key), the recovery
   key of the highest recovery generation among the ancestors, which MUST be unique (two different keys for that
   generation among the ancestors: the entry is dropped); a reset MUST carry exactly that generation (signed with that
   key, and carrying the same `RCK` and `RWK`) or that generation plus one (signed with the key of the previous generation, §12.2); for a device, the `IK` given by an `add`,
   `genesis` or `reset` entry among the ancestors (the highest in the order of §4.5 if there are several).

An entry has at most 128 parents. A device that knows more heads first publishes `merge` entries, each naming up to 128
of them, until 128 or fewer are left. Otherwise, whoever makes thousands of entries in parallel would leave no room in
the next one, even for the recovery key.

Whether an entry **takes effect** is decided by the state computation alone.

### 4.4 Unknown operations

An entry with an unknown operation code, but otherwise valid, is kept and synchronised like any other, has **no
effect**, and makes the app tell the person that an update is needed.

### 4.5 Computing the state

Every device computes the state of the book with this procedure. It only depends on the graph. A reference
implementation and test vectors for every rule below come with the core (roadmap step 4).

**Step 1: order.** Sort all kept entries in topological order, breaking ties by `(lamport, entry_id)` ascending. Two
entries are **concurrent** if neither is an ancestor of the other.

**Step 2: checkpoint.** First look for an **equivocation** of the recovery key: two different `reset` entries that
introduce the same generation, whatever keys they carry. A reset **introduces** its generation if none of its ancestors
is a reset of that generation; generation 0 is introduced by the genesis entry. If there is one, the network is **frozen**: the device sends and
accepts nothing more in it, and the app tells the person that the recovery key was misused and that the network must
be started over. Otherwise, among the `reset` entries, take the one with the highest recovery generation, and among
those the last in the order: this is the **checkpoint**. Only the checkpoint and its descendants are considered from
now on, and the checkpoint gives the initial state. Without any reset, the initial state is empty and every entry is
considered.

**Step 3: who added whom.** For every considered entry `E` authored by a device `D`, its **memberships** are the
`add`, `genesis` and `reset` entries that list `D` among `E`'s considered ancestors (the checkpoint included). Entries
authored by the recovery key, the genesis and the checkpoint need no membership.

Once removed, a device only comes back with the recovery key. So the membership given by an `add` that is not authored
by the recovery key is **cancelled** by every attacker (step 4) that removes `D` and precedes the `add`, unless an `add`
of `D` authored by the recovery key descends from this removal and precedes the `add`. The label of a membership is:

- **out** if the entry that gives it is out, or if a removal that cancels it is in;
- **in** if the entry that gives it is in and every removal that cancels it is out.

A removal that is itself cancelled therefore does not prevent anyone from adding the device again.

*Any* membership is enough. If only the latest one counted, a thief could add an honest device again and thereby make
everything it does depend on the thief.

**Step 4: label the entries.** Each considered entry gets one label: **in**, **out** or **undecided**.

A removal `R` of a device `D` is an **attacker** only if its author is the recovery key or has at least one membership
for `R`, and if `D` is listed by an `add`, `genesis` or `reset` entry among `R`'s considered ancestors. An attacker `R`
**challenges** an entry `E` authored by `D` if:

- `E` is concurrent with `R`; or
- `E` descends from `R`, and no `add` of `D` authored by the recovery key descends from `R` and precedes `E`.

An attacker `R` **attacks** an entry `E ≠ R` authored by `D`, other than the genesis and the checkpoint, if:

- `R` challenges `E`; or
- `R` **settles** a conflict about `E`: `R` descends from `E`, and also from another attacker that challenges `E`; and `E`
  is **not in** when this step is applied to the considered ancestors of `R` alone.

Starting with every entry unknown, repeat until nothing changes:

- an entry is **out** if it needs a membership and all of them are out (or it has none), or if a removal attacking it
  is in;
- an entry is **in** if it needs no membership or one of them is in, and every removal attacking it is out.

Entries still unknown at the end are **undecided**. Every step only moves entries from unknown to in or out, so the
procedure ends; this is the "grounded" labelling of the attack relation, which is unique, so the result does not
depend on the order in which the rules are applied.

In plain words: a removal cancels whatever the removed device did in parallel or afterwards, including devices it
added; devices that remove each other are left undecided; and whoever then removes one of them, knowing both sides,
cancels everything it did that was contested, while its older, uncontested entries stay. A removal made **without**
knowing about the contest settles nothing: otherwise a thief who had been removed could come back, once the device that
removed it was itself removed for an ordinary reason (sold, for example), by pretending to have removed it first. For
the same reason, a removal made **after** the contest was settled in favour of the device cancels nothing of what it did
before.

The labels among the ancestors of a removal never change, so they are computed once.

**Step 5: label the devices.** Each device listed by a considered entry gets the label that its next entry would get if
it knew every considered entry: its memberships are all those of step 3, and the attackers are all those that remove it,
except the ones that precede an `add` of the device authored by the recovery key. This is part of the same computation
as step 4, but has no influence on the entries.

- A device that is **in** is **active**.
- A device that is **undecided** is **paused**.
- A device that is **out** is **removed** if one of these attackers is in. Otherwise it is **unrelated**: nobody removed it, but
  the devices that had added it lost their own place. The apps MUST show the unrelated devices, and let the person add
  them again.

So every device that can act is visible, and every visible device can act.

**Step 6: apply.** Go through the entries that are **in**, in order, starting with the settings of the genesis entry or
of the checkpoint. The record of a device is the one given by its first entry that is in, or by the last one authored by
the recovery key; a later `rename` changes its name. An operation that makes no sense has no effect. Every **undecided**
removal by a device whose target is paused is a **conflict**.

A device MUST NOT **publish** an `add` when 32 devices are active, but accepts one: a limit that depended on the state
would let a thief add devices that act without being visible.

**The state** is: the active devices with their keys and names, the paused, unrelated and removed devices, the conflicts, the rules, the relay, the minimum suite, the recovery key and its generation, and
the current group secret (from the last applied `new group secret`, `reset` or genesis).

**Dates cannot be trusted.** Nothing proves when an entry was made: "in parallel" means "without naming the other one
among its ancestors". A thief, or anyone who still has the keys of a device removed long ago, can therefore publish an
entry that pretends to be older than its removal. Against a removal by the person, this only creates a conflict. But a
thief that was in the network **before** the device that added the others can cancel these additions, and so make honest
devices unrelated. For this reason, a device MUST NOT accept entries directly from a device that is removed in its own
state, except on a direct connection during the 7 days that follow the removal (§10.3), the relay refuses them (§8.4),
and the apps advise a reset (§12.2) after a theft: it forgets everything that came before.

**What this means for a thief.** A thief with an unlocked device can at worst make its own removal **undecided**, by
removing your devices "in parallel". The devices involved are then paused and receive nothing. Any device of yours that
is not involved settles it by removing the thief (again), and so does the recovery key. A thief who contests every
device of the network, or a network of two devices, needs the recovery key, or a new network if it is local only; the
apps say so. A device the thief added **before** it was removed, which nobody contested, is an ordinary member until
someone removes it: the apps show the devices added by a removed device.

There is no limit on the number of entries: a thief can make the book grow until it is removed, and a reset lets the
devices forget what came before it.

**Head.** The head of the graph is the set of kept entries that have no child.

```text
book_head = H(L("book-head") ‖ enc(sorted list of head entry_ids))
```

### 4.6 Group secret

Each device computes who **knows** the current group secret: the author of the entry that carries it, whether it says so
or not, and its recipients (the recovery key among them only if it is a recipient). A device added later may have
received it while pairing, but nothing in the book proves it: the secret is renewed after every addition, normally by
the device that made it.

The secret is **stale** if those who know it are not exactly the active devices, and the recovery key if the network has
one. A device MUST NOT seal anything with a stale secret. Every active device that notices a stale secret
SHOULD publish a `new group secret` entry, wrapped for every active device and for the recovery key if there is one
(without it, the entry has no effect in such a network). If several are published, the last applied one wins, and the
rule above says whether another is needed. Devices use only the group secret of the state, never one from an entry that
is not applied. A removed or paused device cannot open later secrets, so it can neither read new book entries nor
find the others on the local network for more than the time given in §10.2.

The secret of the genesis entry is never wrapped for the recovery key. In a network with a recovery key, the first
device therefore MUST publish a `new group secret` right after the genesis entry, before storing anything on the relay.

### 4.7 Synchronising the book

Every item (§5) and every local connection (§10.3) carries the sender's `book_head`; through the relay, devices also
exchange `book_sync` messages (§8.5) when they connect, along with their receive key announcements: a device that was
connected before them would not know their new keys otherwise.

- Through the relay, when a device sees a head it does not have, it MUST synchronise before **sending** anything to that
  peer, waiting at most 10 seconds; on a direct connection it may send at once, since the recipient waits for the book
  (§5.5). It sends anyway after that, and shows a warning if the heads still differ after 10 minutes.
- A device that has been online without hearing from **any** other device of its network for 24 hours warns the
  person: a relay can hide devices from each other, and only the person can notice it.
- To synchronise with another device: `book_sync = {1: [* entry_ids of its heads]}`; the other side answers with every
  entry that is not an ancestor of those heads.
- On a direct connection, a device that is removed (§10.3) only gets the entries that removed it, and those of their
  ancestors that it does not have, **unencrypted**: it learns that it was removed, and nothing of what came after. These
  entries can hold names, so they MUST NOT go through the relay. A device that learns that it was removed withdraws what
  it was sending, closes its direct connections, and neither sends nor uses any item from then on. The removal may be
  undone, by someone who removes its author for example (§4.5). So it still accepts direct connections, which only carry
  packets about the book, and tries to reach the others and the relay from time to time: Navette does it every 30
  minutes. On a direct connection with a device that does not know the removal, it gives the entries that removed it.
- The relay also stores every entry (§8.5), so that a device that was offline can catch up from it. A device MUST
  store entries sealed with the book key of its **current** state, whatever key they were first sealed with: the
  recovery words can always open that one.

Entries travel encrypted with the book key:

```cddl
sealed_entry = {
  1: bstr .size 32,          ; gs_entry_id of the book key used
  2: bstr .size 24,          ; nonce: random(24)
  3: bstr,                   ; XChaCha20-Poly1305(book key, nonce, enc(signed_entry), aad = network_id ‖ field 1)
}
```

`new group secret` and `reset` entries are also sent **unencrypted**, so that a device can learn a new group secret
before it can read the entries encrypted with it. A device keeps the ones it cannot place in its book yet, and uses
their secret at once to open the others: those they follow can be sealed with that very secret. They contain only identifiers, public keys and HPKE ciphertexts:
resets carry no names (§12.2).

## 5. Items: clipboard and files

An **item** is what one device sends to others: a clipboard text, a clipboard image, or a file.

### 5.1 Content and padding

The **content** carries everything about the item that the relay must not see:

```cddl
content = [
  {
    1: uint,                 ; kind: 0 text, 1 image, 2 file, 3 message
    2: uint,                 ; flags: bit 0 one-time, bit 1 sensitive
    ? 3: tstr,               ; MIME type, at most 255 bytes
    ? 4: tstr,               ; file name (files only), 1 to 1 024 bytes
    * uint => any,           ; later versions: a receiver ignores the keys above 4
  },
  bstr,                      ; the bytes
]
```

The file name has no path. A receiver MUST reject a name that contains `/`, `\`, a control character or a character that
changes the direction of the text (U+061C, U+200E, U+200F, U+202A to U+202E, U+2066 to U+2069), or that is `.` or `..`.
It still treats the name as untrusted, and adapts it to its platform.

1. The sender draws a **content key** `K = random(32)` for this item only.
2. It builds the **plaintext**: `enc(content)`, then the byte `0x80`, then zero bytes up to the **padded length**
   `P(n)`, where `n` is the length of `enc(content)` plus one:
   - if `n ≤ 65 536`: `P(n) = max(256, the smallest power of two ≥ n)`;
   - otherwise, Padmé ([Nikitin et al., 2019](https://lbarman.ch/blog/padme/)): `E = floor(log2(n))`,
     `S = floor(log2(E)) + 1`, `z = E − S`; `P(n)` is `n` rounded up to a multiple of `2^z`.

   A receiver removes the padding by finding the last `0x80` and checking that only zeros follow; otherwise it rejects
   the item.
3. The plaintext is cut into chunks of exactly 65 536 bytes, the last one possibly shorter:
   `chunk_count = ceil(padded_length / 65 536)`.

### 5.2 Content encryption

Chunks are encrypted with XChaCha20-Poly1305 in the **STREAM** construction
([Hoang et al., 2015](https://eprint.iacr.org/2015/189)):

```text
nonce_prefix = random(19)
nonce[i]     = nonce_prefix ‖ uint32_be(i) ‖ (0x01 if i = chunk_count − 1, else 0x00)
aad[i]       = L("chunk") ‖ item_id ‖ uint64_be(padded_length) ‖ uint32_be(chunk_count)
chunk_ct[i]  = XChaCha20-Poly1305(K, nonce[i], plaintext chunk i, aad[i])
ciphertext_digest = H(L("ciphertext") ‖ chunk_ct[0] ‖ … ‖ chunk_ct[chunk_count − 1])
```

The last chunk's flag, the total length and the chunk count are bound to every chunk: no chunk can be removed,
reordered, duplicated or appended. Because every chunk has a fixed size except the last, the boundaries are known.

### 5.3 Header

```cddl
item_header = {
  1: uint,                   ; protocol version: 1
  2: uint,                   ; suite
  3: bstr .size 16,          ; item_id: random(16)
  4: bstr .size 16,          ; network_id
  5: bstr .size 16,          ; sender device_id
  6: uint,                   ; created_at, ms
  7: bstr .size 32,          ; sender's book_head
  8: bstr .size 32,          ; key commitment: H(L("key-commitment") ‖ K)
  9: bstr .size 19,          ; nonce_prefix
  10: uint,                  ; padded_length
  11: uint,                  ; chunk_count
  12: bstr .size 32,         ; ciphertext_digest
}
```

### 5.4 Envelopes and signature

For each recipient, the sender seals `K` with HPKE to the recipient's receive key (§3.2):

```cddl
envelope = {
  1: bstr .size 16,          ; recipient device_id
  2: uint,                   ; epoch of the receive key used
  3: bstr,                   ; HPKE encapsulated key (32 bytes for suite 1)
  4: bstr,                   ; HPKE ciphertext of K (48 bytes for suite 1)
}
info = L("envelope") ‖ enc([network_id, sender_id, recipient_id, item_id, epoch, suite])
aad  = H(L("header") ‖ enc(item_header))

sealed_item = {
  1: item_header,
  2: [+ envelope],           ; sorted by recipient device_id, no duplicates
  3: bstr .size 64,          ; Sign(sender IK, "item", enc([item_header, envelopes]))
}
```

### 5.5 Receiving

A receiver MUST do the following, in this order, and reject the item at the first failure:

1. decode the sealed item (§1.1) and check the version, the `network_id`, that the suite is defined, supported and at
   least the minimum suite, that `padded_length` is at least 256 (and at most the limit of §14 if the item came through
   the relay), and that `chunk_count`
   equals `ceil(padded_length / 65 536)`;
2. if the sender's `book_head` is unknown, synchronise the book first (§4.7); then check that the sender is **active**
   (not removed, not paused) in its state;
3. verify the signature with the sender's `IK`;
4. check that the item is not a replay (§7);
5. find its own envelope, check that the receive key of that epoch exists and has not expired, open it, and check the
   key commitment;
6. receive the chunks, check their number, that every chunk but the last is 65 552 bytes (65 536 plus the 16-byte
   tag), that the total matches `padded_length`, and the ciphertext digest; then decrypt each one;
7. remove the padding (§5.1) and decode the content.

A receiver MAY decrypt each chunk as it arrives, but the content stays in a temporary location, and nothing of it is
used or shown, until every check above has passed. The item is recorded as accepted (§7) at that moment.

### 5.6 Recipients

The sender chooses the recipients from its state: for an automatic clipboard item, every active device except itself
and except those turned off by the rules; for a file, the devices the person chose. A recipient sees the whole
envelope list, and therefore who else received the item.

### 5.7 Items that were waiting

A device that was offline must not replay everything that was copied meanwhile. Every item arrives with its **age**
(§8.5, §10.4), from which the receiver computes when it was copied on its own clock: `copied_at = now − age`.

- A text or an image goes on the clipboard only if its `copied_at` is later than that of the last item placed, and
  later than the last time something was copied on the device itself. Otherwise it is discarded, and acknowledged as
  **superseded** (§6).
- An age does not tell how long the item travelled. If two items come from the same sender and their `copied_at` are
  less than 10 seconds apart, the `created_at` that this sender signed gives their order instead.
- These times MUST be read on a clock that never goes backwards and counts sleep (`elapsedRealtime` on Android,
  `QueryInterruptTime` on Windows), not on the time of day. After a restart, nothing is remembered: the first item
  received is placed. If two items have the same time, the last one received wins.
- When it connects, a device waits for the end of the waiting items (frame 23 of §8.5, or the end of the sender's
  queue on the local network) before touching the clipboard, so that only the latest one ever appears there.
- Every file is kept.

On the local network, a sender only keeps its **latest** waiting text or image for each recipient, and every file. The
relay cannot do this sorting, since it does not know what an item is. A malicious relay can lie about ages, and so
choose which genuine item is considered the latest; it can already delay or drop items.

### 5.8 Messages

A message is an item of kind 3 that makes a device do something, once. It has no MIME type and no name. Its bytes are:

```cddl
message = [uint, {* uint => any}]     ; its kind, and what it says; at most 65 536 bytes
```

| Kind | Meaning | Content |
|---|---|---|
| 1 | a call starts or ends on this phone | `1`: 1 while it rings or someone talks, 0 after |
| 2 | asks a phone to ring | `1`: 1 to ring, 0 to stop |
| 3 | answers kind 2, and tells when the phone stops by itself | `1`: 0 stopped, 1 rings, 2 not allowed on the phone |
| 4 | a notification appeared or changed on this phone | `1` key, `2` app identifier, `3` app name, `4` title, `5` text, `6` 1 if a text can answer it |
| 5 | a notification is gone from this phone | `1` key |
| 6 | answers a notification | `1` key, `2` text |
| 7 | the notifications of an app are not wanted anymore | `1` app identifier |
| 8 | the answer to a notification could not be used | `1` key |
| 9 | the person sent this web address on purpose | `1` address, `2` 1 if they shared the link itself, 0 if it was on their clipboard |
| 10 | asks a phone for a photo | nothing |

Texts are at most 8 192 bytes for the text of kinds 4 and 6 and for the address of kind 9, and 512 bytes for the others: a sender cuts them between two
characters. A receiver MUST ignore a message whose kind it does not know, and the keys that it does not know after those
of the table.

- A message is only sent to devices that are connected, and expires after 60 seconds. It never changes the clipboard, and
  is not kept in the history.
- A receiver ignores a message made before the last one that it used from this sender about the same thing, according to
  `created_at`: the same kind for kinds 1, 2 and 3, the same key for kinds 4 and 5. If more than 2 minutes separate them,
  the clock of the sender was changed, and the message is used.
- A phone sends kind 1 again to a computer that connects: it may have missed the end of a call.
- A phone MUST NOT send kinds 1, 4 and 5, nor do what kind 2 asks, unless the person turned on that function **on the
  phone**. They are all turned off at first, and each app is chosen for the notifications. A phone only answers a
  notification that it shared itself, from an app that the person still shares, and only follows computers. It never
  shares the notifications of another profile (work, private space), nor those that their app keeps secret. Computers follow what the phones say.
- Kind 9 goes with the text itself, which is an item of its own (§5): a receiver may open the address
  by itself if key `2` is 1. Otherwise it only offers to open it. It MUST refuse anything that does not start with `http://` or `https://` or that contains a space.
- Kind 10 is only followed when it comes from a computer, and only offers to take a photo: the person takes it and sees
  where it goes. The photo is then sent as a file.
- Texts of notifications come from strangers: a receiver shows them as plain text, never as markup.

## 6. Acknowledgements

When a device has accepted an item, it sends an acknowledgement to the sender:

```cddl
ack = {
  1: bstr .size 16,          ; item_id
  2: bstr .size 32,          ; H(L("sealed-item") ‖ enc(sealed_item))
  3: bstr .size 16,          ; recipient device_id (author of the ack)
  4: uint,                   ; received_at, ms
  5: uint,                   ; 0 kept, 1 superseded by a later copy (§5.7), 2 refused, by the person or for lack of space
}
signed_ack = [ack, bstr .size 64]   ; Sign(recipient IK, "ack", enc(ack))
```

A rejected item is not acknowledged. A person can refuse a file while it is coming: the header and the signature were
verified, not all its content. The device then records the `item_id` as accepted (§7), so that the file does not come
through another path, confirms the packet, and sends an acknowledgement with 2.  The sender shows, per recipient, whether the item was delivered; no
acknowledgement after the relay retention means the item was lost.

## 7. Replay and time

- A receiver MUST keep every accepted `(sender device_id, item_id)` pair, **across restarts**, for 9 days (the maximum
  retention plus 2 days), and reject an item whose pair it has already accepted, whichever path it came through.
- It MUST reject an item whose `created_at` is older than 8 days (the maximum retention plus 1 day), or more than
  10 minutes in the future.
- When a device forgets pairs because of their age, it MUST remember the limit it used, and keep refusing older items
  even if its clock goes back.
- Clocks are only used for these bounds and for epochs. A device that keeps seeing items from the future warns the
  person instead of guessing.

## 8. The relay

The relay is a Cloudflare Worker with one Durable Object: a relay serves one network. It forwards encrypted packets and stores them
until delivery. It never sees a key, a content or a name.

### 8.1 Transport

Devices connect with a **WebSocket**. Every frame is a binary message holding one CBOR value:

```cddl
frame = [uint, any]          ; frame type, body
```

The relay closes the connection on any invalid frame. Unknown frame types are invalid. The code tells why it closes:

| Code | Meaning |
|---|---|
| 1000 | done (setup, recovery) |
| 4000 | invalid frame |
| 4001 | refused: wrong signature, unknown device, wrong setup code |
| 4002 | too slow: 30 seconds to authenticate or set up, 2 minutes to pair, 2 minutes to recover and 15 more once the book is read |
| 4003 | replaced by a newer connection of the same device |
| 4004 | revoked, or the relay was set up or recovered again |
| 4005 | too many frames, or too many connections that are not authenticated: the oldest one makes room |
| 4006 | pairing: the other side is not there, or left |
| 1011 | the relay itself failed, for example because the free plan is used up until midnight UTC |

A device closed with 4005 waits for the next minute, and one closed with 1011 for longer and longer, before it connects
again. The relay treats the frames of one connection in order, each one completely before the next. It checks the times
above when a frame or a new connection arrives, so a connection can stay open a little longer.

A device checks that its connection still works by sending the **text** message `ping`; the relay answers `pong`
without waking up, so this costs nothing. The answer can overtake the answers to earlier frames.

Before the WebSocket opens, the relay answers with an HTTP status: 409 if it was never set up, 429 if there are too many
connections from this address, 503 if it was deployed without a `SETUP_CODE` of 16 to 256 characters.
`GET /v1/health` answers `{"service": "navette-relay", "protocol": 1, "version": 1, "ready": true}`. The version of
the relay grows each time it changes; a relay that does not give one is older than all of them.

### 8.2 Setup

A relay is deployed with a secret `SETUP_CODE`: 128 random bits that the app generates and shows, and that the person
pastes at deployment. Its **URL** is
normalised as: scheme `https`, lowercase host, no port if 443, no path, query or fragment. Then
`relay_id = H(L("relay-id") ‖ normalised URL)`. The relay computes it from the URL it is reached at; a device MUST
always use the URL stored in the book, so that both sides compute the same value.

The first device claims the relay on `wss://<relay>/v1/setup`:

```text
relay  → device : [1, {1: relay_nonce (bstr .size 32)}]
device → relay  : [100, {1: setup code (tstr), 2: network_id, 3: RCK public key, 4: recovery generation,
                         5: device_id, 6: IK public key,
                         7: Sign(IK, "relay-setup", enc([relay_id, relay_nonce, network_id, RCK_pub, generation,
                                                         device_id]))}]
relay  → device : [3, {}]    ; or the connection closes
```

The relay compares the code in constant time, accepts a setup **once** (any later setup fails, except the very same one as long as no order followed: its answer may
have been lost), limits attempts per IP
address, then stores the network id, the recovery public key and the first allowed device, with order sequence 0. To
start over after losing every device and the recovery key, the person changes `SETUP_CODE` in the Cloudflare dashboard:
at the next setup with the new code, the relay forgets everything. The relay stores the recovery key with its generation, and only §12.3 changes them.

### 8.3 Authentication

On `wss://<relay>/v1/connect`:

```text
relay  → device : [1, {1: relay_nonce (bstr .size 32)}]
device → relay  : [2, {1: device_id, 2: client_nonce (bstr .size 32),
                       3: Sign(IK, "relay-auth", enc([relay_id, relay_nonce, client_nonce, device_id]))}]
relay  → device : [3, {1: uint, 2: uint}]    ; welcome: order sequence and recovery generation; or it closes
```

If the recovery generation differs from the one of its book, the device warns the person.

The relay accepts only devices on its allow list (§8.4). One WebSocket per device: a new authenticated connection
closes the previous one.

### 8.4 Allow list

The relay cannot read the device book, so it keeps its own list of allowed devices, changed by **orders**:

```cddl
order = {
  1: bstr .size 16,          ; network_id
  2: uint,                   ; sequence: exactly one more than the relay's current one
  3: uint,                   ; 0 allow, 1 revoke
  4: bstr .size 16,          ; target device_id
  ? 5: bstr .size 32,        ; target IK public key (allow only, required then)
  6: author,                 ; an allowed device_id, or "recovery"
}
signed_order = [order, bstr .size 64]   ; Sign(author key, "relay-order", enc([relay_id, order]))
```

Frame `[10, signed_order]` sends an order; the relay answers `[11, {1: uint}]` with the new sequence, or `[12, {1:
uint, 2: uint}]` with its current sequence and the reason: 0 the sequence of the order was wrong, so the device can
retry; 1 the list is full (64 devices). An order that changes nothing is accepted without adding one to the sequence.
A device sends its orders again when it finds a sequence that it does not expect: another device changed the list, which
may allow a removed device again. A device that applies a
removal or an addition in the book MUST send the matching order. Revoking a device closes its connection and deletes
its pending packets. A device whose own book says a device is removed but the relay still allows it sends the missing
revocation. **Paused** devices are not revoked: they must still be able to reach the relay to settle the conflict.

The relay cannot tell a legitimate order from a thief's: a stolen device that is still allowed can revoke your devices
at the relay. They then keep working on the local network, and the recovery key restores the relay (§12.3).

### 8.5 Packets

A packet travels in **parts** of 1 MiB (the last one may be shorter), at most 128:

```text
device → relay : [20, {? 1: [+ recipient device_ids], 2: packet_id (bstr .size 16), 3: index, 4: number of parts,
                       5: bstr, ? 6: age (uint, ms), ? 7: lifetime (uint, ms)}]   ; 1, 6 and 7 with part 0 only
relay  → device: [24, {1: packet_id, 2: uint,      ; how many parts are stored, from the first one
                       ? 3: [+ device_ids]}]       ; after part 0: the recipients that will not get the packet
relay  → device: [25, {1: packet_id, 2: uint}]     ; refused: 0 no allowed recipient, 1 full, 2 unknown packet
device → relay : [27, {1: packet_id}]              ; withdraw a packet from those who have not received it yet

relay  → device: [21, {1: sender device_id, 2: packet_id, 3: index, 4: number of parts, 5: bstr, 6: age (uint, ms)}]
device → relay : [26, {1: sender device_id, 2: packet_id, 3: index}]   ; send this part
device → relay : [22, {1: sender device_id, 2: packet_id}]   ; delivered: the relay deletes its copy for this device
relay  → device: [23, {}]                   ; every packet that was waiting at connection has been sent once
relay  → device: [28, {1: [* device_id]}]   ; the other devices that are connected now
```

- The sender sends the parts in order. The relay stores a part only if it is the next one, and frame 24 always tells
  where to go on: after a cut, the sender sends part 0 again and continues from there. The packet is safe on the relay
  when frame 24 gives the number of parts.
- The relay sends frame 28 after the welcome, and each time a device connects or leaves. It is only meant to be shown:
  the relay can lie, and it can take minutes to notice that a phone lost its network. A device MUST NOT decide what to
  send, or that something was delivered, from it.
- The relay skips the recipients that are not on its allow list, and those for which too many packets wait already.
- A refused packet is not kept at all: the sender starts again with part 0 (at once if it was unknown, later if the
  relay is full). The relay forgets a packet that stays incomplete for an hour.
- The relay sends part 0 of a complete packet as soon as it can, and the receiver asks for the others one by one, so
  neither side holds a whole file in memory. If the packet has expired or was withdrawn, no answer comes.
- The relay does not answer `withdraw` either. A cut is only noticed after a while, so a sender SHOULD send it again at
  the next connections: Navette does it for an hour.
- At most 8 packets are sent and not confirmed. A device confirms a packet once it has stored or refused it. What it
  did not confirm is sent again at its next connection.
  A device that has no room for a large file leaves it at the relay and asks for its first part again later. It MUST NOT
  do so with more than a few of them, since the relay sends nothing else meanwhile: Navette leaves 4, and refuses the
  next ones (§6).
- `age` is how long ago the packet was created. The sender measures it with its own clock, and the relay adds the time
  the packet waited: no clock is ever compared with another one (§5.7).
- `lifetime` is how long the relay may keep the packet: what is left of the retention, at most 7 days.

`bytes` is `enc(packet)`, padded with the rule of §5.1 (`0x80` then zeros, to `P(n)`):

```cddl
packet = [0, sealed_item, [+ bstr]]   ; an item and its chunk ciphertexts, in order
       / [1, signed_ack]
       / [2, book_sync]                ; §4.7
       / [3, [+ sealed_entry]]         ; book entries
       / [4, [+ signed_entry]]         ; unencrypted group secret and reset entries (§4.7)
       / [5, [+ signed_receive_key]]
```

The relay also keeps, for any device that connects later:

```text
device → relay : [30, {1: [* [entry_id, bstr]]}]   ; store sealed or unencrypted book entries, at most 80 KiB each
relay  → device: [34, {1: uint}]                   ; how many were stored, from the first one: fewer if it is full (§14)
device → relay : [31, {}]                          ; fetch every entry
relay  → device: [35, {1: [* [entry_id, bstr]], 2: uint}]   ; in as many frames as needed; 1 with the last one, otherwise 0
device → relay : [32, {1: [* bstr]}]               ; my receive key announcements, at most 9, instead of the last ones
device → relay : [33, {}]
relay  → device: [36, {1: [* [device_id, bstr]]}]  ; enc([* bstr]) of each device
```

- It keeps the last version of an entry stored by each device, so that a device cannot overwrite what another one
  stored: the same `entry_id` can come several times. The reader keeps a version, sealed or not, only if the entry it
  gives hashes to its `entry_id`.
- The announcements of a device are deleted when it is revoked; the entries it stored are not, since others may need
  them.

### 8.6 What the relay sees, retention and limits

- The relay sees: device identifiers, who sends to whom, the recipient list, packet times and padded sizes, and the
  clear fields of the item header (`created_at`, `book_head`, key epochs). The kind of item, its flags, its name and
  type are inside the encrypted content.
- Packets are kept for the retention set in the book (default **24 hours**, 1 hour to 7 days), and deleted as soon as
  every recipient has confirmed delivery. Cloudflare itself can restore the database of a relay for 30 days, so whoever
  controls the Cloudflare account can get back packets that were deleted, still encrypted.
- The relay rejects oversized frames before reading them, and logs nothing. Its limits (§14) keep it within
  Cloudflare's free plan.
- It checks signatures with the runtime's Ed25519, which does not refuse every key that §1.3 refuses. This is harmless:
  a key only gets on its list through a device that has checked it, and a device that lies only harms its own network,
  which it can already do (§8.4).

## 9. Pairing a new device

### 9.1 The invitation

An active device (the **inviter**) shows an **invitation**, in one of two forms.

**A QR code**, valid for **90 seconds**. While the screen is open, the app shows a new one every 60 seconds, so the
previous one still works for 30 seconds:

```cddl
invitation = {
  1: uint,                   ; protocol version
  2: bstr .size 16,          ; psk: random(16)
  3: bstr .size 16,          ; inviter device_id
  4: rendezvous,
}
rendezvous = [0, tstr]                  ; through the relay at this URL
           / [1, [+ tstr], uint]        ; directly: local addresses and TCP port of the inviter
```

The QR code holds the link `navette://pair/1/` followed by the base64url of `enc(invitation)`, without padding, so
that any app that scans it can open Navette. There are at most 16 addresses of at most 64 characters. An app that is
opened by such a link MUST wait for the person before it joins: any page or app can open a link.

**A short code**, for a device without a camera, valid for **10 minutes**: 8 random letters of the alphabet
`0123456789ABCDEFGHJKMNPQRSTVWXYZ` (40 bits), shown as `XXXX-XXXX`. When it is typed, case, spaces and hyphens do not
matter, `O` is read as `0`, `I` and `L` as `1`. Then `psk = H16(L("pairing-code") ‖ letters)`, in ASCII capitals.

Someone who hears the short code being used on the network can find it by trying all of them, unlike a QR code. This
gives them no more than a photograph of the QR code would: the check icons (§9.4) protect both forms.

The **inviter** enforces the time limits, on its own clock. Several invitations may be open at once (two QR codes):
the first device that sends a handshake message to one of them closes all the others.

### 9.2 Handshake

The two devices run **Noise_XXpsk3_25519_ChaChaPoly_SHA256** ([Noise, revision
34](https://noiseprotocol.org/noise.html)), the new device as initiator and the inviter as responder, with:

- prologue: `L("pairing") ‖ enc(invitation)` with a QR code, `L("pairing-by-code") ‖ psk` with a short code;
- psk: `HKDF(psk, inviter_id, L("pairing-psk"), 32)`, where `inviter_id` is empty with a short code;
- static keys: each device's `LK`.

The handshake MUST finish within **30 seconds** of its first message.

Through the relay, both devices open `wss://<relay>/v1/pair`, which needs no authentication (the new device is not
allowed yet), and the frames travel as `[40, {1: rendezvous_id, 2: bytes}]` with `rendezvous_id = H16(L("rendezvous")
‖ psk)`: the relay forwards them between the two sockets that used the same identifier, accepts **only two** sockets
per identifier, closes them after 120 seconds or 16 MiB, and limits connections per IP address. The inviter connects
first and sends a frame with empty bytes, which opens the meeting point; the relay keeps no message for a side that is
not there. When one side leaves, the relay closes the other. Directly, they travel over TCP, each frame prefixed with
its length as `uint16_be`. The new device first sends the `rendezvous_id` in a frame of its own: the inviter ignores
the connections that do not start with it, and they do not end the invitation.

The relay closes a meeting point after 120 seconds: while it waits, the inviter closes its connection and opens
another one every 45 seconds, so that a device that comes has the time to pair. A new device that finds nobody tries
again for 6 seconds.

With a short code, the inviter waits at the relay, if there is one, and on the local network at the same time. It
announces a DNS-SD service of type `_navette-pair._tcp` with the instance name `hex(H16(L("pairing-name") ‖ psk))`.
This name is not the `rendezvous_id`: a device that hears it must first find the code (§9.1) to use up the invitation.
The new device searches this name first, then goes to the relay whose address the person typed, if any.

Let `h` be the Noise handshake hash at the end of the handshake. The three handshake messages carry no payload.

### 9.3 What is exchanged

Inside the encrypted channel, a message is cut into fragments of 65 518 bytes (the last one may be shorter), each in one
Noise transport message, after one byte: `01` if more follows, `00` for the last one. The inviter accepts at most
4 KiB, the new device at most 15 MiB.

1. The new device draws `nonce_j = random(32)` and sends `[device, Sign(new IK, "pairing-joiner", h ‖ enc(device)),
   H(L("pairing-commit") ‖ h ‖ nonce_j)]`. The inviter MUST check: the signature, that `device_id` matches `IK`, that
   `IK` passes the checks of §1.3, and that `device.LK` equals the Noise remote static key.
2. The inviter sends `nonce_i = random(32)`, then the new device sends `nonce_j`. The inviter MUST check that it
   matches the commitment of step 1, and end the pairing otherwise.
3. Both devices show the **check icons** (§9.4). The person must confirm on **both** screens, within **60 seconds**.
4. The inviter publishes the `add` entry, sends the matching `allow` order to the relay if there is one (§8.4), then
   sends `[[+ signed_entry], GS, gs_entry_id, Sign(inviter IK, "pairing-inviter", h ‖ new device_id)]`: every entry of
   the book, and the current group secret (the channel is encrypted by Noise).
5. The new device MUST check that the inviter's Noise static key is the `LK` of `inviter_id` in the book. With a short
   code, the inviter is the active device of the book that has this `LK`. The new device verifies the inviter's
   signature with the `IK` of this device, computes the state, checks that it is in it, then announces its receive
   keys (§3.2) like any device.
6. Once it has saved the network, the new device sends the byte `01`. If it does not come within 75 seconds, or if the
   connection closes before, the inviter removes the new device from the book (§4.2): the person refused on it, or it
   could not join. A device makes new keys for each attempt, since a removed device cannot be added again.

### 9.4 Check icons

```text
w = H(L("check-icons") ‖ h ‖ nonce_j ‖ nonce_i)
```

The first 24 bits of `w`, read **most significant bit first** as four 6-bit numbers, are positions in the list of 64
icons of [`core/src/icons.rs`](../core/src/icons.rs). Every app has a picture and a name for each, so both screens
show the same four icons, in the same order.

Because `h` covers the invitation, both static keys and both ephemeral keys, an attacker who has the invitation and
connects first, or who stands between the two devices, has a different `h` with each of them. 24 bits alone would not
be enough: the attacker could compute many keys until the icons are the same. The commitment prevents it. The new
device is bound to `nonce_j` before it sees `nonce_i`, and the inviter reveals `nonce_i` before it sees `nonce_j`:
whatever the attacker does, the last nonce of an honest device is still unknown when its own choices are made. There
is **one chance in 16 777 216** for each attempt, and an attempt needs the person.

Each invitation allows **one** handshake: the inviter ends the invitation after the first attempt, successful or not.

## 10. Local network

### 10.1 When

Devices use the local network whenever they can reach each other directly, and the relay otherwise (§11). A device
that was sent something and has not answered for 4 seconds does not count as reachable: what it did not confirm also goes
through the relay.

### 10.2 Discovery

Each device announces a **DNS-SD** service ([RFC 6763](https://www.rfc-editor.org/rfc/rfc6763)) over multicast DNS,
type `_navette._tcp`, with the instance name:

```text
hour = floor(now / 3 600 000)
name = base32(HMAC-SHA256(discovery_key, L("discovery") ‖ uint64_be(hour) ‖ device_id)[0..10])
```

The name changes every hour and only devices of the same network can recognise it. A device also accepts the names of
the previous and the next hour.

A device uses the current group secret, and those that were replaced in the last **60 days**, at most 8 in all: it announces
one name for each and accepts those of each. Two devices that have not both seen the last group secrets, or that made new
ones apart, still find each other. The price is that a device that was removed can still recognise these names during
that time, and call. Where multicast is blocked, an app can also be
given an address by hand.

Only IPv4 addresses are announced and used. A device calls the devices that it finds, unless they are already connected.
So that two devices do not call each other at the same time, the one with the largest `device_id` waits 1.5 seconds before
it calls. If two connections open all the same, both sides keep the one that the device with the smallest `device_id`
opened.

### 10.3 Connection

Devices connect over TCP and run **Noise_XXpsk0_25519_ChaChaPoly_SHA256** with their `LK` keys, the prologue
`L("lan")`, and the psk `HKDF(discovery_key, empty, L("lan-psk"), 32)`, from one of the group secrets of §10.2
(the initiator uses the one matching the name it found). Only devices that hold one of them can complete the
handshake, so a stranger on the Wi-Fi never learns a device's static key.

Each side sends `[network_id, device_id, book_head, Sign(IK, "lan-hello", h ‖ device_id)]`, where `h` is the
handshake hash. If the other side's static key is not yet the `LK` of a device of its book (it was added through
another device, and this one has not seen the entry yet), it first synchronises the book over this channel (§4.7):
only devices that hold a group secret can get this far. The same goes for a device that was removed or
paused: without a relay, this may be the only way to learn that two devices removed each other (§4.5). A device that was removed
more than 7 days ago, according to the entry that removed it, is refused. If the book has the keys of a device that is not
active, its static key and its signature are checked first. Then each side MUST check that the other's static key is
the `LK` of an **active** device of its book, and the signature with that device's `IK`; otherwise it closes the
connection. At most 2 devices that the book does not know, and 2 that are removed or paused, may be connected at the
same time.

### 10.4 Exchange

Every message of the connection, handshake included, is prefixed with its length as `uint16_be`. After the handshake,
each message is one Noise transport message, at most 65 535 bytes long. After the hello, its content is a frame
`[kind, map]`. An unknown kind is ignored, so that later versions can add some; anything malformed closes the connection.

| Kind | Name | Map | Meaning |
|---|---|---|---|
| 1 | `start` | `1: packet_id, 2: age, 3: length` | A packet (§8.5) of `length` bytes follows. `age` is in milliseconds |
| 2 | `piece` | `1: packet_id, 2: bytes` | Its next bytes, at most 60 KiB |
| 3 | `taken` | `1: packet_id` | The packet is stored, or refused for good: it is not sent again |
| 4 | `cancelled` | `1: packet_id` | The rest of the packet will not come |
| 5 | `caught_up` | empty | Every copy that was waiting has been sent; files may follow |
| 6 | `ping` | empty | Asks for a `pong` |
| 7 | `pong` | empty | Answers |
| 8 | `postponed` | `1: packet_id` | There is no room for the packet now. It can be sent again after a minute |
| 9 | `have` | `1: packet_id, 2: position` | The first `position` bytes of this packet are here: they came on an earlier connection, or the packet is complete and being verified |
| 10 | `continue` | `1: packet_id, 2: age, 3: length, 4: position` | Like `start`, but the bytes that follow start at `position` |

`packet_id` is 16 random bytes that the sender chooses. Pieces of several packets may alternate, so that a copy does not
wait behind a file. A packet that was not `taken` before the connection closed is sent again on the next
one, from its beginning unless both sides know better.

**Going on after a cut.** A receiver may keep the start of a packet when the connection closes: Navette does it from
1 MiB, for 24 hours, for 16 packets at most. As soon as the connection is active again, and before `caught_up`, it sends
one `have` for each. The sender answers `cancelled` if it does not send the packet anymore. Otherwise it MAY use
`continue` with that same position instead of `start`; it waits for the `caught_up` of the other side, at most 5 seconds,
before it sends a file. A receiver that does not have exactly that many bytes answers `postponed`. If a packet that
went on is not valid in the end, its start may have been damaged: the receiver erases it and answers `postponed`, not
`taken`.

**Verifying a large file** takes seconds, during which nothing else tells the sender that it arrived. The receiver
sends a `have` with the whole length once the packet is complete, then `taken` when the file is verified and stored.
Meanwhile, the sender does not take this silence for an absence, for 10 minutes at most.

Packets are the same sealed items as through the relay: the same `(sender, item_id)` received through both paths is
accepted once (§7). A file sent directly may be up to 4 GiB long, since no relay has to store it.

A receiver takes at most 64 packets at the same time on a connection, 16 from a device that is not active, and answers
`postponed` to the others, and to what its disk has no room for.

While the other device is not active in the book (§10.3), only packets about the book are opened. The connection is closed if
this lasts more than 15 seconds.

A device that sent something and heard nothing for 2 seconds sends a `ping`, and closes the connection if nothing comes
within 20 seconds. The size and the time of what is exchanged are visible to someone who watches the local network.

Without a relay, a sender keeps each item for the retention (§4.2) and delivers it when it next meets each recipient on
the local network. Devices do not forward items for each other: an item goes from its sender to its recipients.

## 11. Modes and relay changes

- **Local only:** the book has no relay (operation 5 with `null`). Devices only talk over the local network; pairing
  uses a direct rendezvous (§9.1).
- **Local and relay:** the book names a relay; devices use the local network when they can, and the relay otherwise.

**No device is paired again** when a relay is added or removed. Removing the relay is a book entry, and so is setting
one again later: the network keeps its recovery key.

### 11.1 Adding a relay to a local-only network

A local-only network has **no recovery key**, and one cannot be introduced afterwards: a thief could otherwise
introduce their own. The device on which the person adds the relay therefore creates a **new network** and moves the
others to it:

1. It creates a recovery key, shows the words (§12.1), and waits until the person has saved them.
2. It prepares the first entries of the new book: a genesis entry with the recovery key, one `add` per active device
   with its existing keys and name, the rules, a `new group secret`, and the relay.
3. It sets up the relay (§8.2), stores the new book there, and sends an `allow` order for every device.
4. It publishes, in the **old** book, a `move` entry that carries these entries.

**When it takes effect.** A `move` takes effect in the old book like any other operation (§4.5), with these rules:

- its entries must be valid and compute a state that has a recovery key and a relay, and whose active devices are a
  **subset** of the old active devices, with the same keys, including the author; otherwise it has no effect;
- if several moves could take effect, only the first one in the order does.

**Following it.** A device never follows a move by itself. It shows "*Laptop* added a relay. Continue?" and adopts the
new book only when the person accepts. This stops a move made by a thief.

**Following is provisional.** For 31 days, a device that has moved keeps the old book, keeps synchronising it on the
local network with the old group secret (§10), and computes its state again whenever an entry arrives:

- if another move takes effect instead, it offers to follow that one;
- if none does anymore, for example because its author was removed at the same moment, it warns the person and offers to
  go back to the old network, which it still has;
- a device removed in the old book but still active in the new one is reported to the person, with a button to remove it
  there too;
- an active device of the old book that the new one does not list, because it was added at the same moment, is added to
  the new book by the author of the move, with its existing keys.

After 31 days the device erases the old book and its group secret. A device that never followed is reported, and must
be added again. The author of a move that does not take effect sends a frame 110 with an empty allow list to its relay.

## 12. Recovery

### 12.1 The recovery words

A network that uses a relay is created with a recovery key, from `entropy = random(16)`. A local-only network has none:
its book exists only on its devices, so there would be nothing to recover. The key is shown as **12 words**: the
[BIP-39](https://github.com/bitcoin/bips/blob/master/bip-0039.mediawiki) encoding of these 128 bits and their 4-bit
checksum, in the language of the app (English or French). The keys are derived from the entropy, not from the words, so
the language does not matter:

```text
RCK seed    = HKDF(entropy, empty, L("recovery-sign"), 32)
RWK private = HKDF(entropy, empty, L("recovery-wrap"), 32)
```

An app that reads the words normalises them (Unicode NFKD, lowercase, single spaces), and MUST refuse a word that is
not in the list or a wrong checksum. If the 12 words are valid in both lists, it tries both.

Once the person confirms that the words are saved, the device MUST erase the entropy. What is saved is the words **and
the address of the relay**: both are needed (§12.3). Apps ask for the words only when needed, and forget them right after.

The words are all-powerful: with the address of the relay, they open the device book (names, rules) and can replace the
list of devices. They never open an item, since items are encrypted to receive keys. If they leak, the person must
**replace** them at once (§12.2). An attacker who uses them before the replacement can act as the person; once both have
used them, the conflict is detected and the network freezes (§4.5 step 2), so the person starts over with a new network.

### 12.2 Reset

When a thief has removed the person's devices, devices are stuck paused, every device is lost (§12.3), or the recovery
words must be replaced, the person types the words on one of their devices, or on a new one, and the app publishes a
**reset**:

```cddl
reset = {
  1: uint,                   ; recovery generation: the current one, or one more to replace the key
  2: bstr .size 32,          ; recovery public key of that generation
  3: [+ device],             ; the complete list of active devices after the reset, sorted by device_id, without names
  4: group_secret,           ; a new group secret, wrapped for exactly these devices and for the key of field 8
  5: relay / null,
  6: rules,
  7: uint,                   ; minimum suite
  8: bstr .size 32,          ; recovery wrap public key of that generation
}
```

Its parents are all the heads the device knows. Its group secret is wrapped for the recovery wrap key of field 8. A
reset is signed by the recovery key **of the generation it supersedes**: the current one for a reset of the same
generation, the previous one when it introduces a new key (generation + 1); no other jump is valid. It is a
**checkpoint** (§4.5 step 2): everything that is not one of its descendants is ignored for the state, whatever its
author. Names are published right after, as ordinary encrypted `rename` entries.

Once the replacement is applied, entries signed with the old key and descending from it are dropped (§4.3). An
attacker who also holds the old key can still publish, on a branch that ignores the replacement, another reset that
introduces the same generation, even with the same public keys: that is an **equivocation**, and the state freezes (§4.5 step 2). The attacker cannot win; at
worst the person has to start a new network.

### 12.3 The relay

The app uses `wss://<relay>/v1/recover`, which needs no other authentication than the recovery key:

```text
relay  → device : [1, {1: relay_nonce (bstr .size 32), 2: current order sequence, 3: recovery generation,
                       4: network_id}]
device → relay  : [111, {1: Sign(RCK, "relay-recover-read", enc([relay_id, relay_nonce, network_id]))}]
relay  → device : [112, {1: [* [entry_id, bstr]], 2: uint}]   ; every stored entry, in several frames as in §8.5
device → relay  : [110, {1: uint (generation), 2: RCK public key of that generation,
                         3: [* [device_id, IK public key]],
                         4: [* [entry_id, bstr]],       ; the whole book, reset included (§8.5)
                         5: Sign(RCK of the previous or same generation, "relay-recover",
                                 enc([relay_id, relay_nonce, network_id, field 1, field 2, field 3,
                                      H(L("relay-book") ‖ enc(field 4))]))}]
relay  → device : [3, {1: uint}]            ; the new order sequence
```

**Reading the book** (frame 111) is only needed by a device that does not have it, when every device is lost. The relay
answers only if the signature verifies with the key it stores. The device then:

1. opens every group secret it can with `RWK`, decrypts the entries and computes the state (§4.5). Entries it cannot
   open, and those that descend from them, are left out, and the app says so;
2. MUST check that the genesis entry gives the `network_id`, and that the recovery key of the state is the one of the
   words; otherwise it stops;
3. publishes a reset of the same generation that lists **only itself**, and sends frame 110. The app shows the old
   devices, and lets the person keep one that is still in their hands, with a warning: a kept device receives
   everything again. A malicious relay can hide the latest entries, including a removal, so nothing is kept without
   that choice.

**Resetting the relay** (frame 110) replaces, in one step, the recovery key, the allow list and the stored book, sealed
with the book key of the reset. The current words can therefore always open what the relay stores.

The relay accepts the frame only if: the generation is the one it stores, the public key is the one it stores, and
the signature verifies with it; or the generation is the stored one plus one, and the signature verifies with the
stored key. It then stores the key and generation, replaces its allow list and its stored book with the given ones,
adds one to the order sequence (it is **never** reset, so old orders cannot be replayed), closes every other connection, and deletes every pending packet. It works even when a thief has revoked every legitimate
device.

### 12.4 Order of operations

- **Replacing the words** needs the relay. The app shows the new words, waits until they are saved, sends frame 110,
  and publishes the reset to the other devices only once the relay has answered. Until then the old words stay valid,
  and the app says so.
- **Another reset** (same words) may be published first on the local network; the app sends frame 110 as soon as it can,
  and tries again until the relay answers.

## 13. Versions and compatibility

- The protocol version is `1`. Every item, invitation and relay URL path carries it.
- A device MUST reject items and frames of a version it does not support, and SHOULD tell the person to update. The
  book entry envelope never changes; entries with an unknown operation are kept without effect (§4.4).
- The relay protocol (`/v1/…`) changes only when it must. A newer app keeps working with an older relay of the same
  major version.
- Values stored by users (CBOR keys, contexts, labels, operation codes) never change meaning: a new meaning gets a new
  number.

## 14. Limits

| Limit | Value |
|---|---|
| Item content through the relay | 100 MiB (padded size at most 112 MiB) |
| File sent directly | 4 GiB |
| Name of a device | 64 Unicode scalar values |
| Devices in a network | 32 |
| Pending packets on the relay | 4 000 per device, 640 MiB for the network |
| Book entries stored on the relay | 4 096 entries and 4 MiB per device, 12 MiB for the network |
| Announcement of a receive key, stored on the relay | 1 024 bytes |
| Devices on the allow list of the relay | 64 |
| Frames per device | 1 200 per minute |
| New connections per IP address (IPv6: per /64) | 60 per minute |
| Connections that are not authenticated | 64 to connect, 32 to pair, 16 to set up, 16 to recover; from one IP address 16, 4, 4 and 4 |
| Frames | 1 MiB + 4 KiB, with at most 4 096 entries; frame 110: 16 MiB, with at most 8 192 entries |
| Values (numbers, strings, lists…) in one frame | 16 384; frame 110: 32 768 |
| Pairing through the relay | 512 messages and 16 MiB per connection |
| Clock tolerance for items from the future | 10 minutes |
| Invitation lifetime | QR code: 90 seconds; short code: 10 minutes; one handshake |
| Pairing handshake | 30 seconds |

## 15. Open points

These are decided at the step that implements them, and this document is updated then:

- the post-quantum suite `2` (when HPKE-PQ is published);
- test vectors for pairing (roadmap step 6). Those of items, receive keys and acknowledgements are in
  [`navette-v1.json`](../core/tests/vectors/navette-v1.json), those of the device book and the recovery words in
  [`navette-book-v1.json`](../core/tests/vectors/navette-book-v1.json).

The rules of §4.5 are checked in `core/src/book/tests.rs`: against a thief and its accomplice on every graph of up to
four entries after a network of three devices, and against a second implementation, written directly from this
document, on random graphs.
