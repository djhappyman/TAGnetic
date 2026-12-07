# SSH remote tagging

**1.5.5 verification.** On Linux, the native TAGnetic workbench connected over loopback OpenSSH to two disposable approved libraries. Both folder tabs fed one Staged review. One Apply changed both original files on the server and one Undo restored both titles. Independent ffprobe and decoded PCM hashes confirmed the writes and the preserved audio. The test used a separate desktop profile and helper.

The helper fixtures also cover sibling artwork import and Undo, staged edits retained through helper replacement, group Apply and Redo, ordering alongside a later single-root write, strict Undo conflicts, and recovery of interrupted or unacknowledged writes. Root-pinning tests rejected destination redirects, external file replacement and unapproved paths before changing the library. Linux also verified shared cover previews, streamed playback reads, split and join exports, and companion CUE creation.

The WebKit fixtures exercised online import with a surplus file across approved folders, original-image export, artwork optimisation, tempo staging, and the Trash confirmation. Native helper fixtures exercised multi-root matching, export and duplicates. The Linux Trash fixture recovered both source WAVs byte for byte from a disposable OS Trash.

The native helper also covers grouped Quick Write for metadata and sibling artwork. Immediate writes preserve later staged edits, check the saved values from the preview, and undo both folders together. Recovery reconciles a completed write against the native journal’s file versions without writing twice. An interrupted write with insufficient native evidence remains available for inspection.

Windows x64 helper and tests compile with the GNU cross-toolchain. Operating-system builds and helper version checks run on GitHub. Interactive desktop verification used Linux. The [integrated scan measurements](#integrated-scan-measurements) record the gains and the results from cold file reads.

[Engineering roadmap](../ROADMAP.md#next--ssh-remote-tagging) · [SSH tagging epic #30](https://github.com/djhappyman/TAGnetic/issues/30) · [Product roadmap #49](https://github.com/djhappyman/TAGnetic/issues/49)

## Product contract

Open a remote folder in the normal TAGnetic workbench. Browse, edit, stage, review, Apply and Undo through the same controls as a local library. The Rust tagging engine runs beside the music on the server. It reads and writes the original files there and keeps its journal there. Browsing and editing transfer metadata and requested artwork. Playback transfers audio when the user asks to listen.

The desktop and connected AI agents share one Staged view per connection, including Local. Folder tabs are views inside a connection. Each tab scans its folder recursively and uses the current grouping, group names and sort rules. Switching tabs preserves each view. Switching connections changes the tab strip and the full-app palette together and preserves the pending edits and history of each connection.

## 1. Prove server-side tagging

- Confirm SSH command execution, the host’s OS and architecture, permission to run a user-owned helper, access to approved music roots, and persistent writable profile storage. Check read and write permissions separately. An SFTP-only account needs a host that can run the helper before it can support in-place tagging.
- Package a headless executable for the first supported Linux host. Reuse the Rust core, commands and service for native tag I/O, validation, shared staging and the journal. Give the helper its own lifecycle. Today’s desktop-owned [MCP connector](../mcp/README.md) is a client path into the service.
- Start with the user’s OpenSSH configuration, keys or agent and explicit host verification. Carry a versioned, bounded protocol over SSH with separate diagnostics. The handshake reports service version, available roots and supported operations. Keep keys and passphrases out of saved profiles and logs. Use configurable host aliases and keep the service reachable through SSH. [OpenSSH configuration](https://man.openbsd.org/ssh_config)
- Identify libraries and requests by server profile, approved root and session or revision. Treat paths as server-side values. Enforce allowed roots at read and write time, including across symlinks and renamed folders. Check versions before enabling remote writes.
- Route the existing desktop commands to the selected backend without adding a second edit workflow. The first slice covers folder browse, tag read, stage, review, Apply and Undo. Use existing conflict checks and revalidate each admitted write against the server’s current file identity and metadata.

**Exit gate.** Connect the desktop to a disposable remote library, read tags, stage a real change, review it, Apply and Undo. Independently read the files on the server before and after both operations. Record a bounded protocol trace proving zero audio payload transfer during the entire tagging workflow. Complete the [first writable milestone checks](#first-writable-milestone-checks) before enabling remote writes on a real library.

## 2. Build connection switching and folder tabs

| Surface | Behaviour |
| --- | --- |
| Logo | Open a keyboard-accessible menu with **Local**, saved servers, recent and favourite folders, and **Add SSH server…**. Show the active connection and its state. |
| Server profile | Save a friendly name, SSH target, approved roots, preferred palette and favourites. **Test connection** shows login, any bundled helper upload, verification and startup before reporting available folders. Server setup offers an available helper update and can uninstall the managed copy. Use OpenSSH keys or agent by default. An optional remembered password is scoped to the resolved host, user and port and kept in the system credential store. Use keys or an agent for jump hosts and proxy connections. |
| Folder tabs | Rename **Files** to the active folder’s name. **+** opens another folder on the active connection. Keep recursive search, existing folder/album grouping and group names, and normal sorting. Support browser-style switching and focus, reorder, close, reopen and overflow. Reuse the view for an already-open canonical folder. Support as many tabs as available resources allow, with lazy restore and bounded caches for idle tabs. |
| Restore your place | Remember open tabs and the active tab per connection, plus each tab’s folder, filters, grouping, selection and scroll position where the files still exist. Restore tabs on demand. |
| Staged | Pin one **Staged** affordance per connection. Aggregate edits across its open or closed folders. Use normal grouping headers and sort settings, and deduplicate overlapping recursive views by server-side file identity. Closing a tab preserves staged edits. |
| Other connections | Show a compact shortcut when another connection has pending work, for example **Appbox · 24 staged**. Open that connection’s Staged view from it. A compact menu can list server names and counts when several have work. Keep other connections’ drafts out of the active grid. |
| Background jobs | Keep progress scoped to the connection that started Apply or Undo. Offer a way to return to that connection’s batch results and Undo from the completion notice. |
| Full-app palette | Generate a dedicated remote light/dark palette from the chosen primary. Offer distinct defaults and a preview. Apply it through the shared theme roles to the workbench, menus, dialogs, player and Audio Studio windows. Preserve semantic colours and contrast. Keep remote theme preferences separate from the local theme picker. |
| Switch animation | Switch folder tabs immediately. Keep the current workbench usable while connecting to a different source, then crossfade the palette, server label and tab strip together once the session is ready. Retain each server’s colour on its entry in the switcher or pending-work menu. If the connection fails, keep the current source and show the failure. Use an immediate switch for reduced motion and for webviews where the crossfade is unavailable. |
| Connection dot | Put a small status indicator beside the logo. Distinguish connecting, online, reconnecting and offline in the switcher and provide an accessible state label. The server’s theme colour remains independent of its connection state. |
| Folder bar | Keep the editable path on the left and the server name as low-emphasis, readable ghost text on the right. Give each its own space. Truncate a long server label with its full name available, and preserve the normal path editing and keyboard behaviour. |
| Remote folder load | Show **Connecting…**, **Scanning folder…** and a live count such as **842 tracks loaded**. Populate rows in bounded pages as they arrive. Show a percentage when the total is known, keep the interface responsive and let the user cancel or switch folders. |
| Offline and remembered folders | Keep the last known list readable as a read-only snapshot marked **Offline**. Preserve existing drafts and require a fresh server check before Apply. Distinguish a missing or inaccessible remembered folder from a failed SSH connection and offer the approved roots. |
| Selection during a scan | Show the exact selected count. Select All captures the rows available at that point. If the user explicitly selects the whole folder, resolve its full membership and display the final count before admitting the batch. |

Views own navigation and presentation. The connection owns drafts, Apply and Undo. Audit the current desktop library-open path, which resets shared staging, before reusing it for connection switches. Bind background reads to connection and view generations so late results cannot populate another tab or connection.

**Exit gate.** Use Local and two test servers with identically named folders. Open a parent and nested folder in separate tabs, verify recursive results and existing group names, stage edits from different tabs and confirm both views of the same file produce one staged entry. Close and reopen tabs, switch to another connection and return through the pending-work shortcut. Verify connection identity, sorting, selection, keyboard operation, overflow, contrast and reduced motion.

## 3. Recover writes and connect MCP

- Give each accepted Apply or Undo a durable server-side operation ID and outcome. Report per-file progress through the existing UI. Keep an admitted job and its recovery state independent of the desktop connection. A reconnect looks up the original operation before a retry is offered. Reusing the same operation key returns that operation’s outcome.
- Give the server a long-lived owner for the connection’s staging and write journal. SSH sessions attach to that owner. The existing Service holds draft and stage state in memory and takes a profile lease, so per-SSH helper processes cannot each own that profile. Prove service lifecycle, durable drafts and root ownership before advertising write capabilities.
- Distinguish completed, partially applied, failed and unknown outcomes. Recover interrupted writes from the server journal after a restart. Show the active server and file count at the Apply boundary. Surface external edits, permissions and disk exhaustion using the existing conflict or per-file result UI.
- Route the existing MCP entry point through the same server session and shared Staged view. The first remote grant supports metadata reads and staging inside its approved roots. Apply and other write capabilities require a separate explicit grant. Enforce grants at the server operation boundary and keep SSH credentials within TAGnetic.
- Bind agent requests, drafts and grants to their original server and library. Switching the visible workbench never retargets an agent. Preserve existing human-field protection, agent pause and revocation. Show the source in the Agents popover, for example **Staging on Appbox**.
- Recheck permissions when approving a request. Test grant revocation and approved-root removal during reads, staging and Apply. Block new submissions and discard late read results from revoked scopes. Keep the status of already staged work and admitted writes visible to users who still have access. Reconcile admitted operations through their receipts.
- Extend remote parity to supported transformations, rename, artwork staging and online matching in tested slices. Keep operations on the normal workbench path and expose what each server version supports.
- Add a conflict review showing the original value, the current server value and the proposed edit. Offer an agent filter in the shared Staged view, for example **From Codex**, so an agent’s batch can be reviewed alongside manual work.

**Exit gate.** Drop SSH before, during and after Apply. Restart the helper and reconnect. Compare the final files, receipts and Undo entries, and prove that retries cannot repeat a mutation. Have an agent stage against one server while the desktop switches to the other. Verify the live diff and the server-side write target.

## 4. Stream playback and load Audio Studio progressively

- Start playback after enough audio has buffered, then continue fetching on demand. Draw a muted fill behind the playhead for the ranges that can actually play. A seek can request the needed range and show **Buffering…** while it arrives. Keep scrub, pause, cancel and track switching responsive even during a folder scan.
- Use a bounded playback buffer or temporary cache and key it by source, file identity and revision. Invalidate both audio and waveform caches when the file changes. Test rapid seeks followed by a track or source switch. Late buffers and waveform chunks must be discarded if their identity, revision or request no longer matches the player. Measure startup and seek latency by format and connection speed. Account for variable bitrate when mapping fetched data to a playable time range.
- Compute waveform peaks beside the remote audio and send them in chunks. Draw the waveform as chunks arrive. Use it as the main loading feedback in Audio Studio, with a short status if effect preparation continues after the waveform is visible.
- Prove waveform generation and audition before opening up remote effect processing and export. Prefer server-side analysis and rendering where the existing audio engine supports it. Keep effect preview, Apply and output ownership scoped to the source and verify them independently.

**Exit gate.** Start and seek before transferring the whole recording. Check the buffer fill agrees with what can play, including a slow link and a reconnect. Test long recordings and multiple formats. Prove waveform generation can populate the desktop without transferring the underlying audio, and that stale chunks cannot paint over a newly selected track.

## First writable milestone checks

| Failure to exercise | Required outcome |
| --- | --- |
| **The library mount disappears** | Unmount the test share while its folder still exists. Keep the last known list, show **Library unavailable** and block writes until the expected storage returns. Verify that a genuinely empty library can still open normally. |
| **Two clients edit the same track** | Exercise overlapping Apply and Undo from two desktops and agent staging, plus an external tag editor. Replace a file at the same path with the same size and timestamp. Validate file identity and revision at the server before writing, show conflicts and preserve unrelated staged edits. |
| **The write lands but its receipt is lost** | Kill the helper after a file mutation and before its outcome is persisted or returned. Also test whether Appbox terminates the helper when SSH closes. After restart, reconcile the actual file and journal against the original operation before offering any retry. Prove the mutation is applied at most once and that the Undo entry matches the actual outcome. [Linux filesystem durability](https://man7.org/linux/man-pages/man2/fsync.2.html#DESCRIPTION) · [NFS rename errors](https://man7.org/linux/man-pages/man2/rename.2.html#BUGS) |
| **A confirmation survives a library switch** | Open Apply on Appbox, switch to Local and activate the original confirmation. The confirmation must either remain visibly bound to Appbox or be invalidated. Verify the files on both sources. Apply the same source binding to tag dialogs, the player and Audio Studio windows. |

## Performance and failure checks

| Case | Evidence to collect |
| --- | --- |
| Large or deep library | Time to first rows, total scan time, transfers, cache hits and peak memory. Reuse revision-aware metadata and thumbnail caches. Fetch artwork on demand, coalesce progress updates and bound in-flight work. |
| High latency and dropped SSH | Keep one session per active connection where practical. Keep playback and write-status traffic responsive while scanning. Check cancellation, replay, late responses and reconnect under throttled and interrupted links. |
| The same path on different servers | Use two different palettes and identical path strings. Test quick switching, drafts on both, a live agent, and an Apply receipt from the prior server. Verify the actual files independently. |
| Host or filesystem changes | Check an unknown or changed host key, incompatible helper, read-only share, symlink outside a root, external tag edit, changed filename and exhausted disk. Verify the user can identify the affected source and see what happened. |
| Hard links and unusual filenames | Exercise two hard links to one recording, names differing only by case or Unicode normalisation, and names the desktop cannot decode cleanly. Use exact server-side identity for operations and keep display labels separate. Verify supported writes preserve the file permissions the library relies on. Report a clear conflict when the server cannot preserve the expected linked-file behaviour. |
| Local workflow and desktop platforms | Check existing local open, stage, review, Apply and Undo, plus editing while scans run. Verify the intended SSH setup and visible behaviour on Linux, macOS and Windows before claiming support on each platform. Use disposable fixtures and the [repository delivery gates](../WORKFLOW.md). |

Keep each checkpoint separate so its evidence shows where the feature stands. The release goal is ordinary remote tagging through the existing workbench, with durable Apply/Undo, clear source identity and safe agent access. Track playback and Audio Studio acceptance separately on the [engineering roadmap](../ROADMAP.md#next--ssh-remote-tagging).

## Implementation and review

Split work among owners for the headless service, desktop SSH integration, folder tabs and scoped staging, and later streaming/playback and verification. Pair each implementation slice with a reviewer who did not write it. Trade reviews across slices and cover failure behaviour and placement of state before integration.

Use targeted tests that would catch a specific failure. Prove recursive grouping and overlapping tabs through the real workbench, independently inspect file contents after Apply and Undo on disposable recordings, and inject disconnects between admission, mutation and acknowledgement. Run the repository delivery gates for the exact candidate before publication.

The initial Local tab slice projects nested folders inside the explicitly opened library. Generalise local and remote multi-root tabs only after scoping metadata reads, MCP access and default output destinations to their approved roots. Verify that overlapping folders still publish a single staged change for the same file.

The read-only `track.inspect` request returns a reviewed revision. It survives SSH reconnect and worker restart within the same boot. It detects file replacement even when the replacement has the same bytes, size and modification time. It requires Linux 6.8 or newer, a unique mount ID and filesystem creation timestamps. Browse and scan continue to work on their existing Linux and filesystem requirements. Test `track.inspect` on the actual Appbox storage before relying on it there.

Prove the first writable path with in-place FLAC text tags through the existing native executor and SQLite journal. Give that executor the reviewed evidence and current root authority inside its descriptor scope. Keep the proof specific to the file and location the executor opens. Persist reviewed stage fields and operation keys in the shared service so recovery can reconcile the exact fields written while preserving unrelated drafts. Undo must validate the live approved roots and record keyed completion in the same journal transaction that removes the batch. Expand format coverage using the same write and recovery checks.

Keep playback reads on a dedicated, host-verified SSH lane. Feed bounded compressed byte ranges into a Rust fetch and decode producer off the audio callback. Derive buffering from playable timestamps, including on variable-bitrate files. Compute progressive waveform peaks from the open server file and send coalesced decoded-prefix snapshots into the current Studio loading view. Keep playback and analysis independent of a folder scan.

## Post-integration optimisation

After the complete workflow and its independent cross-reviews pass, freeze that revision as the baseline. Commission two agents with separate ownership:

1. **SSH performance.** Measure and implement at least a 50% reduction in median elapsed time for the agreed remote library scan on the same host, library and throttled link. Record time to first usable rows and complete scan, separately for cold and warm caches, plus p95 latency, bytes transferred, CPU and peak memory. Use the same result set and access checks for both runs. Playback buffering and Apply/Undo reliability must pass their existing gates.
2. **Rust workflow improvements.** Inspect and implement improvements that reduce round trips and eliminate duplicated state. Look at directory and thumbnail caches, request cancellation, job and entitlement reconciliation, error reporting and work that currently blocks the interface. Keep session, filtering, storage and operation policy in Rust where practical. The frontend should render state and raise user intent.

Have each agent review the other’s changes. Rerun the benchmark and targeted failure cases on the combined result so the gains and the release evidence refer to the same code.

The [SSH library benchmark](../../tools/bench-ssh-library.mjs) records handshake, first rows, scan completion, p95 RPC latency, page count and payload size. Pass an expected track count and compare the result fingerprint across configurations. It measures the first scan on a new SSH connection and a second scan on the same connection. Neither run clears the server filesystem cache. The optional per-request delay is a way to measure sensitivity to RPC round trips. Collect real link, browser, server CPU and memory measurements for the release baseline.

An early loopback probe used 2,048 disposable FLAC tracks in 128 recursively nested album folders, five new SSH connections per configuration and an artificial 35 ms delay per RPC. Timings below are medians after the SSH handshake. Each configuration returned the same metadata fingerprint.

| Rows per page | First rows | Complete scan | RPC pages |
| --- | ---: | ---: | ---: |
| 64 throughout | 45 ms | 1,467 ms | 33 |
| 128 throughout | 56 ms | 894 ms | 17 |
| 64 first, then 128 | 45 ms | 882 ms | 17 |

This probe isolated the reason to request a small first page followed by larger continuations.

A second probe sent real OpenSSH traffic through a disposable loopback TCP relay configured for 50 ms round-trip delay and 50 Mbit/s in each direction. It used the same fixture, five new connections per configuration and one repeat scan on each connection. The metadata fingerprint matched across runs, with 2,048 tracks and zero skips.

| Rows per page | First rows | Complete scan | Complete scan on reused connection | RPC pages | Median p95 RPC |
| --- | ---: | ---: | ---: | ---: | ---: |
| 64 throughout | 67 ms | 2,186 ms | 2,216 ms | 33 | 67 ms |
| 64 first, then 128 | 67 ms | 1,331 ms | 1,328 ms | 17 | 82 ms |
| 64 first, then 256 | 67 ms | 898 ms | 896 ms | 9 | 106 ms |

The 64/256 configuration cut post-handshake scan time by 58.9% from 64 throughout and by 32.5% from 64/128. SSH connection setup took about 490 ms across all three configurations. Use 256 continuation rows when the helper advertises support, with a 128-row fallback. Keep at most 512 rows or four pages unacknowledged in the desktop. The larger page raises the time a control request can wait while a scan RPC is in flight.

In one native WebKit run with the 64/256 configuration over the same link, the source switch opened in 552 ms, the first rendered rows appeared in 613 ms and the scan completed in 1,499 ms, measured from choosing the server. WebKit mounted 42 track rows when all 2,048 were available. The post-integration 50% gate still uses a representative library and the full workflow. A separate Node probe of the current synchronous grouping and sorting path took about 95–98 ms for 50,000 rows and 227–231 ms for 100,000 rows. Measure the actual webview at those sizes before setting a rendering target or changing the sorting rules.

### Integrated scan measurements

The compact continuation kept the first 64 rows in the ordinary format. It
then sent up to 512 rows in a bounded frame and waited for the file view to
acknowledge each batch. Helpers and clients without the capability continue
to use ordinary pages. The server applies the same metadata reads and path
checks for both formats.

Nine alternating baseline and candidate trials used the same 2,048 FLAC
tracks in 128 folders over local OpenSSH with 50 ms round-trip latency and a
50 Mbit/s link. Timing starts after the SSH handshake. Both implementations
returned the same result fingerprint and zero skipped files.

| Metric | Fresh connection, baseline → compact | Reused connection, baseline → compact |
| --- | ---: | ---: |
| Median first rows | 61.05 → 61.35 ms | 59.57 → 59.66 ms |
| Median complete scan | 831.93 → 357.52 ms | 742.02 → 352.93 ms |
| Median of each run's p95 page latency | 136.17 → 71.78 ms | 86.24 → 71.81 ms |
| RPC bytes | 1,213,461 → 106,866 | 1,213,477 → 106,870 |
| Pages | 9 → 5 | 9 → 5 |

Complete scans took 57.0% less time on a fresh connection and 52.4% less on
a reused connection. Across the fresh and reused pair, median helper CPU
time went from 166.60 to 147.80 ms. Median peak helper RSS went from 9,620
to 9,804 KiB.

The 1.5.5 Linux release helper reproduced the result in nine alternating
trials against the same baseline. Median completion was 832.85 → 359.48 ms
on a fresh connection and 741.37 → 352.59 ms on a reused connection, with
the same result fingerprint and zero skipped tracks.

Six further alternating trials advised the kernel to evict only the
fixture's FLAC contents before opening a fresh connection. Directory and
inode caches were uncontrolled. Median completion was 2,203.03 → 2,059.99 ms
on those first reads and 737.53 → 350.50 ms on the immediate warm rescan.
The cold first rows took 102.87 → 117.68 ms. Cold p95 page latency was
314.13 → 588.20 ms, with each compact continuation carrying up to twice as
many rows. All results kept the same track fingerprint.
