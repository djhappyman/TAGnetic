# Headless TAGnetic service

The desktop app detects the SSH server OS and CPU, then uploads its bundled helper
when needed. Official desktop installers include compressed x64 and ARM64 helpers
for Linux, macOS and Windows. The desktop verifies the server SSH host key and
the remote launcher verifies the upload before starting it. The server needs no
separate package install or access to GitHub.

The server dialog offers a newer compatible bundled version when available.
The helper is installed in the SSH account's home directory and can be removed
from the same dialog. Independently installed helpers and configuration are
preserved. First-time managed setup lets the user browse from the SSH account's
home and choose a folder without automatically scanning it.

For an administrator-managed setup, build `cargo build -p tagnetic-remote` on
the target platform and put the binary on the SSH account's PATH. To limit
browsing to approved folders, set `$XDG_CONFIG_HOME/tagnetic/remote.json` or
`$HOME/.config/tagnetic/remote.json` (on Windows use `%USERPROFILE%\.config\tagnetic\remote.json`):

    {"roots":["/srv/music"]}

The config and its directory must be controlled by the SSH account. The Linux
helper uses `openat2` and `/proc/self/fd`. Run `tagnetic-remote serve` in an SSH
exec channel, or pass `--root /srv/music` for a disposable server.

## Persistent Linux worker

Set `workerDirectory` to an absolute directory owned by the SSH user and
accessible only to that user. Use an absolute path without symlinks on a
filesystem that supports Unix sockets and file locks.

    {"roots":["/srv/music"],"workerDirectory":"/home/me/.local/state/tagnetic-remote"}

Create the directory with mode `0700` and run `tagnetic-remote daemon` as the
SSH user. The command stays in the foreground for a host supervisor to manage.
Start it using the same `XDG_CONFIG_HOME` or home directory as the SSH account.
The directory contains `remote.sock` and a private ownership lock. Both ends
check Unix peer credentials. A second worker cannot take ownership while the
first holds the lock.

With `workerDirectory` configured, the normal `tagnetic-remote serve` command
relays to the worker. If the worker is unavailable, the relay reports the
connection failure. Omit `workerDirectory` to continue using direct stdio.

The worker pins approved roots for its lifetime, retains those identities
across reconnects, and keeps browse and scan cursors isolated per connection.
It serves at most sixteen concurrent clients and closes idle channels after
fifteen minutes. Restart the worker to load a changed root configuration.
This builds the ownership and reconnect boundary needed for staging. The
worker currently exposes only the read operations below.

## Protocol v1

The service accepts one JSON-RPC 2.0 object per LF-terminated line, each up to
1 MiB. Send `hello` with `{"protocol":1}` before browsing. The response names
the available capabilities. Diagnostics outside protocol requests go to stderr.

- `browse` accepts `path`, an optional `offset` and a `limit` of 1–128. It
  returns immediate child folders and `nextOffset` if more entries remain to
  inspect. Start at offset zero and echo the returned continuation number.
- `scan` accepts `path`, a `limit` from 1 to the `maxScanRows` announced in
  `hello`, and `cursor` on continuation. The current maximum is 256. For
  earlier protocol 1 helpers without `maxScanRows`, use a maximum of 128.
  It returns native track rows, cumulative progress, and `nextCursor`.
  A page may contain no rows while the recursive walk is still in progress.
  Each SSH session holds one scan. A new scan replaces the previous one.
- `scan.cancel` accepts the current `cursor` and releases the open scan.
- `track.inspect` accepts an absolute track `path` and returns its `root`,
  current `track` metadata and opaque `revision`. Pass that value back as
  `expectedRevision` to verify it before using the previous metadata. A
  mismatch returns `-32003`. An unavailable approved root or filesystem
  returns `-32002`. This is a read-only precondition. The helper still owns
  all path checks.

Track revisions require Linux 6.8 or later with unique mount IDs, a readable
host boot identity, and creation times reported by the filesystem for the
root, the parent and the track. NAS and NFS support depends on what the host
reports. An unsupported identity check fails explicitly. Browse and scan keep
their existing requirements. A revision survives reconnecting and restarting
the helper with the same file and mount during one host boot. Refresh it after
a reboot or remount.

This checkpoint supports read-only browsing and metadata. It returns no audio
payloads. Write methods depend on the durable operation and recovery checks in
the [implementation plan](../../docs/plans/ssh-remote-tagging.md).

For shared staging, the service needs to persist the accepted edits and their
reviewed revisions together. Its current stage is in-memory and builds from a
loaded App. Apply also needs to supply the same approved root and file identity
to the core's held-path authority inside the write and recovery operation.
Checking `track.inspect` before invoking a separate path-based writer would
leave a gap between the check and the write.
