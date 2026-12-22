# `navette-core`

The heart of Navette: protocol, cryptography, device list and synchronisation. It has no user interface and no
platform code, so it builds and tests on any machine.

It follows [`docs/protocol.md`](../docs/protocol.md). What exists so far:

| Module | What it does | Specification |
|---|---|---|
| `cbor` | the only encoding of each structure | §1.1 |
| `sign` | device identities, signatures bound to one use | §1.3, §3.1 |
| `receive_key` | daily receive keys and their announcements | §3.2 |
| `content`, `padding` | what an item carries, and its size seen by the relay | §5.1 |
| `sending`, `item` | encrypting an item for some devices | §5.2 to §5.4 |
| `receiving`, `replay` | opening an item, once | §5.5, §7 |
| `ack` | acknowledgements | §6 |

It has **not been audited**.

```sh
cargo test -p navette-core              # unit, attack and property tests, official test vectors
node core/tests/vectors/check.mjs       # checks our own vectors without any code of this crate
```

Fuzzing is described in [`fuzz/`](fuzz/README.md).

## Test vectors

| File | Origin |
|---|---|
| `ed25519-speccheck.json` | [novifinancial/ed25519-speccheck](https://github.com/novifinancial/ed25519-speccheck), "Taming the many EdDSAs" |
| `hpke-suite-1.json` | [cfrg/draft-irtf-cfrg-hpke](https://github.com/cfrg/draft-irtf-cfrg-hpke), the vector of our suite only |
| `navette-v1.json` | made by `tests/vectors.rs`; never changes within version 1 of the protocol |
