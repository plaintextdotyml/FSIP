# FSIP in five sentences

1. A server describes itself with `/.well-known/fsip.json`.
2. The root file defines which keys may sign what.
3. Timestamp and snapshot tell the client which files are current.
4. Release manifests list files and their chunks with SHA-256.
5. The client verifies everything before it installs anything.

```sh
fsip verify https://store.example
```
