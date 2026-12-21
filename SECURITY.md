# Security policy

Navette moves clipboard contents and files between devices, so we treat every security report as a priority.

## Supported versions

Navette has no release yet. Once it has, only the latest release receives security fixes.

## Reporting a vulnerability

**Please do not open a public issue for a security problem.**

Report it privately through GitHub: open the **Security** tab of this repository and choose **Report a vulnerability** ([direct link](https://github.com/JibrilFr/navette/security/advisories/new)).

Please include what you found, how to reproduce it, and the impact you expect. A proof of concept helps, but is not required.

## What happens next

- We acknowledge your report within **7 days**.
- We confirm or dismiss the issue within **30 days**, and keep you informed along the way.
- For a confirmed vulnerability, we aim to publish a fix within **90 days**, and sooner for severe issues.
- Once a fix is released, we publish an advisory describing the issue, and credit you if you wish.

## Scope

In scope: the protocol, the encryption and key handling in `core/`, the apps, and the relay in `server/`.

Out of scope: vulnerabilities in a Cloudflare account or a device that is already compromised, and attacks that require the victim to install a modified build.

## Current status

Navette is in early development and **has not been audited**. Until it has been, do not rely on it to protect data against a determined attacker.
