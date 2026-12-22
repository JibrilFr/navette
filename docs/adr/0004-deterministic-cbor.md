# 0004. Deterministic CBOR for every signed structure

Status: accepted (December 2026).

## Context

Signatures are made over encoded bytes. If a structure can be encoded in more than one way, two implementations can
disagree on what was signed, and an attacker can exploit the difference. The encoding must also be compact, typed,
and easy to evolve between protocol versions.

## Decision

Every structure is encoded in **CBOR** (RFC 8949) with the **core deterministic encoding**, maps with small integer
keys, described in CDDL. Decoders reject anything that is not deterministic, and any unknown key or value. A fixed-size
binary layout was considered: simpler to parse, but every new field would need a new layout and custom tooling.

## Consequences

- One encoding for the core and the relay, with existing tools to inspect it.
- The decoder must be strict and fuzzed: the chosen Rust crate must allow rejecting non-deterministic input.
- New fields come with a new protocol version, never silently.
