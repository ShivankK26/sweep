# Security policy

Sweep is pre-alpha and has no releases. Only the `main` branch is supported.

## Report a problem

Please do not describe a vulnerability in a public issue. Use **Report a vulnerability** on the repository's [Security tab](https://github.com/ShivankK26/sweep/security). If that button is missing, open an issue that only asks for a private contact.

## What we most want to hear about

- A way to get a protected path past the [path guard](core/sweep-core/src/guard.rs), for example with symlinks, odd spelling or mounted volumes
- A scan or audit that changes something on disk, starts a program or uses the network
- A settings file or signature that crashes the audit, or makes it call something signed by Apple or a known developer when it is not
- A way to make a preview run a command that deletes, or to make a cleanup command work outside the folders it was checked for
- A way to make `sweep clean` or `sweep undo` move something else than it showed, replace a file, or lose the record of a move
- A rule that offers credentials or personal data for cleanup
- Later: anything about the privileged helper. It is a [placeholder](helper/README.md) today.

A rule that is merely too eager is a normal bug. Please open an issue.
