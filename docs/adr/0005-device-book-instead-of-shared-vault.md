# 0005. A signed device book instead of a shared vault key

Status: accepted (December 2026).

## Context

Similar tools give every device one shared secret (a "vault"). Removing a lost device then means changing the secret
on every device, and any device can impersonate any other.

## Decision

Each device has its **own keys**. The devices of one person share a **device book**: an append-only log of signed
entries (add, remove, rename, rules, keys), merged with fixed rules so that every device computes the same state.
Items are encrypted for their recipients only and signed by their sender. A **recovery key**, held by no device, wins
over every other entry.

## Consequences

- Removing a device is one entry, from any device; a stolen device cannot take over the network if the recovery key is
  kept.
- Per-device rules ("this computer never sends to that one") come for free.
- The merge rules must be tested exhaustively: a removal cancels what the removed device did in parallel (including
  the devices it added); removals that attack each other in a cycle stay undecided and pause the devices involved; a
  recovery reset is a checkpoint that wins over everything before it. The decision uses the unique "grounded"
  solution of the attack relation, so every device computes the same state from the same graph.
