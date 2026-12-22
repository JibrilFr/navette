# 0006. A relay each person deploys, and a local-only mode

Status: accepted (December 2026).

## Context

Local-only tools (KDE Connect, LocalSend) stop working as soon as the devices are on different networks. Hosted
services ask people to trust a third party and to create an account.

## Decision

- **Local and relay** mode: each person deploys their own relay, a Cloudflare Worker on the free plan, in two clicks.
  The relay is blind: it only forwards and stores encrypted packets. Devices still talk directly when they are on the
  same network.
- **Local only** mode: no relay at all; devices talk when they are on the same network.
- The relay is an entry of the signed device book: adding or removing it never requires pairing devices again.

## Consequences

- No account with us, nothing to trust but your own Cloudflare account, and even that cannot read anything.
- A relay must be updated by its owner: the apps announce updates, and stay compatible with older relays of the same
  major version.
- A hosted relay run by the project remains possible later, without changing the protocol.
