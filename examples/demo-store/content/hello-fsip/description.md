# hello-fsip

A tiny script that shows how content is distributed, **verified** and *updated*
through a purely static FSIP store.

![Chunks travel verified from the store to the computer](images/chunks.png)

- For Linux, Windows and macOS
- Signed with the `targets` role, chunks verified with **SHA-256**
- Updates download *only* changed chunks

How to try it:

1. Click **Launch** in the library
2. Publish version 1.2.0 with `scripts/demo-update.sh`
3. Watch the client download only the new chunk

More about the protocol is in the [FSIP specification](https://example.org/fsip).

> Demo content – not for production use.
